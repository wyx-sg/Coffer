//! Extended knowledge collection summaries (counts, health, README metadata).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use coffer_domain::kb_frontmatter::{VerificationState, stale_threshold_days, verification_state};
use coffer_domain::mini_yaml::{YamlValue, parse_yaml, split_frontmatter};
use coffer_ipc::KbCollectionSummary;

use crate::kb_lint::lint_knowledge;
use crate::kb_store::{
    KbCollection, collect_collection_pages, collect_source_pages, list_collections, parse_page,
};
use crate::paths::CofferPaths;

pub fn today_epoch_days() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs() / 86_400).unwrap_or(0))
        .unwrap_or(0)
}

fn truncate_chars(raw: &str, max: usize) -> String {
    if raw.chars().count() <= max {
        return raw.to_owned();
    }
    let mut out: String = raw.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn readme_title_description(content: &str) -> (Option<String>, Option<String>) {
    let mut title = None;
    let mut description = None;
    let body = match split_frontmatter(content) {
        Ok(Some((front, body))) => {
            if let Ok(YamlValue::Map(map)) = parse_yaml(front) {
                title = map
                    .get("title")
                    .and_then(YamlValue::as_str)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty());
                description = map
                    .get("description")
                    .and_then(YamlValue::as_str)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty());
            }
            body
        }
        Ok(None) => content,
        Err(_) => content,
    };
    let mut paragraph_lines: Vec<&str> = Vec::new();
    let mut started = false;
    for line in body.lines() {
        let trimmed = line.trim();
        if title.is_none() && !started {
            if let Some(heading) = trimmed.strip_prefix("# ") {
                let clean = heading.trim();
                if !clean.is_empty() {
                    title = Some(clean.to_owned());
                    continue;
                }
            }
        }
        if trimmed.is_empty() {
            if started {
                break;
            }
            continue;
        }
        if trimmed.starts_with('#') && !started {
            continue;
        }
        if description.is_none() {
            started = true;
            paragraph_lines.push(trimmed);
        }
    }
    if description.is_none() && !paragraph_lines.is_empty() {
        description = Some(truncate_chars(&paragraph_lines.join(" "), 320));
    }
    (title, description)
}

fn declaration_exists(collection_dir: &Path, decl: Option<&str>) -> bool {
    let Some(raw) = decl else {
        return false;
    };
    let trimmed = raw.trim().trim_start_matches('/');
    if trimmed.is_empty() || trimmed.split('/').any(|seg| seg.starts_with('.')) {
        return false;
    }
    let mut normalized = std::path::PathBuf::new();
    for comp in collection_dir.join(trimmed).components() {
        match comp {
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            std::path::Component::CurDir => {}
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized.starts_with(collection_dir) && normalized.is_file()
}

fn max_mtime_secs(files: &[std::path::PathBuf]) -> Option<i64> {
    files
        .iter()
        .filter_map(|path| fs::metadata(path).ok()?.modified().ok())
        .filter_map(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .max()
}

fn source_files_for(col: &KbCollection) -> Vec<std::path::PathBuf> {
    collect_source_pages(col)
}

/// Extended summary for every knowledge collection (sorted by name).
#[must_use]
pub fn list_collection_summaries(paths: &CofferPaths) -> Vec<KbCollectionSummary> {
    let today = today_epoch_days();
    let lint = lint_knowledge(paths, None, today);
    let mut findings_by_collection: BTreeMap<String, Vec<&coffer_ipc::KbLintFinding>> =
        BTreeMap::new();
    for finding in &lint.findings {
        if let Some(collection) = &finding.collection {
            findings_by_collection
                .entry(collection.clone())
                .or_default()
                .push(finding);
        }
    }
    list_collections(&paths.knowledge_dir())
        .into_iter()
        .map(|col| {
            let readme_path = col.dir.join("README.md");
            let readme_content = fs::read_to_string(&readme_path).unwrap_or_default();
            let (readme_title, readme_description) = if col.readme_exists {
                readme_title_description(&readme_content)
            } else {
                (None, None)
            };
            let pages = collect_collection_pages(&col);
            let sources = source_files_for(&col);
            let updated_at = max_mtime_secs(&pages).or_else(|| max_mtime_secs(&sources));
            let mut stale_count = 0usize;
            let mut unverified_count = 0usize;
            for file in &pages {
                let Some(page) = parse_page(&paths.knowledge_dir(), &col.name, file) else {
                    continue;
                };
                match verification_state(
                    page.verified_at.as_deref(),
                    stale_threshold_days(&page.rel_path, &col.config),
                    today,
                ) {
                    VerificationState::Stale => stale_count += 1,
                    VerificationState::Unverified => unverified_count += 1,
                    _ => {}
                }
            }
            let col_findings = findings_by_collection
                .get(&col.name)
                .cloned()
                .unwrap_or_default();
            let error_count = col_findings
                .iter()
                .filter(|f| f.severity == "error")
                .count();
            let warning_count = col_findings
                .iter()
                .filter(|f| f.severity == "warning")
                .count();
            let broken_link_count = col_findings
                .iter()
                .filter(|f| {
                    matches!(
                        f.kind.as_str(),
                        "dead_link" | "ambiguous_link" | "outside_link"
                    )
                })
                .count();
            let config_error = if col.config.malformed {
                Some(
                    col.config
                        .parse_error
                        .clone()
                        .unwrap_or_else(|| "malformed README frontmatter".to_owned()),
                )
            } else {
                None
            };
            KbCollectionSummary {
                name: col.name.clone(),
                title: Some(readme_title.unwrap_or_else(|| col.name.clone())),
                description: readme_description,
                rules: col.config.rules.clone(),
                entry: col.config.entry.clone(),
                uploads: col.config.uploads.clone(),
                stale_days: col.config.stale_days,
                visibility: col.config.visibility.clone(),
                allow_group_chat: col.config.allow_group_chat,
                chat_scope: col.config.chat_scope.clone(),
                private_for_group: col.config.is_private_for_group(),
                readme_exists: col.readme_exists,
                config_error,
                entry_exists: declaration_exists(&col.dir, col.config.entry.as_deref()),
                rules_exists: declaration_exists(&col.dir, col.config.rules.as_deref()),
                doc_count: pages.len(),
                source_count: sources.len(),
                stale_count,
                unverified_count,
                error_count,
                warning_count,
                broken_link_count,
                updated_at,
            }
        })
        .collect()
}
