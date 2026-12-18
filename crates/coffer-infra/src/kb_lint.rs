//! Knowledge lint executor: collection README declarations, page frontmatter and links.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use coffer_domain::kb_links::normalize_kb_key;
use coffer_ipc::{KbLintFinding, KbLintGroup, KbLintResponse};

use crate::global_delivery::global_md_status;
use crate::kb_lint_page::{finding, lint_page, validate_declaration};
use crate::kb_store::{
    KbCollection, KbPageInfo, collect_collection_pages, list_collections, parse_page,
};
use crate::paths::CofferPaths;

pub(super) struct WikiCandidate {
    pub(super) rel_path: String,
    pub(super) collection: String,
    pub(super) stem_key: String,
    pub(super) aliases: BTreeSet<String>,
}

fn build_page_index(pages: &[KbPageInfo]) -> Vec<WikiCandidate> {
    pages
        .iter()
        .map(|page| {
            let stem = Path::new(&page.rel_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            WikiCandidate {
                rel_path: page.rel_path.clone(),
                collection: page.collection.clone(),
                stem_key: normalize_kb_key(stem),
                aliases: page.aliases.iter().map(|a| normalize_kb_key(a)).collect(),
            }
        })
        .collect()
}

pub(super) fn resolve_wiki(
    index: &[WikiCandidate],
    current: &KbPageInfo,
    target: &str,
) -> Result<String, (String, Vec<String>)> {
    let normalized = normalize_kb_key(target);
    if normalized.is_empty() {
        return Err(("dead_link".to_owned(), Vec::new()));
    }
    let (collection_filter, key) = if let Some((col, rest)) = normalized.split_once('/') {
        (Some(col.to_owned()), rest.to_owned())
    } else {
        (Some(current.collection.clone()), normalized.clone())
    };
    let mut candidates: Vec<&WikiCandidate> = index
        .iter()
        .filter(|cand| {
            collection_filter
                .as_deref()
                .is_none_or(|col| cand.collection == col)
                && (cand.stem_key == key || cand.aliases.contains(&key))
        })
        .collect();
    if candidates.is_empty() && normalized.contains('/') {
        candidates = index
            .iter()
            .filter(|cand| cand.aliases.contains(&normalized) || cand.stem_key == normalized)
            .collect();
    }
    if candidates.is_empty() {
        return Err(("dead_link".to_owned(), Vec::new()));
    }
    if candidates.len() > 1 {
        let current_dir = Path::new(&current.rel_path).parent().map(Path::to_path_buf);
        let same_dir: Vec<&WikiCandidate> = candidates
            .iter()
            .copied()
            .filter(|c| Path::new(&c.rel_path).parent().map(Path::to_path_buf) == current_dir)
            .collect();
        if same_dir.len() == 1 {
            return Ok(same_dir
                .first()
                .map(|c| c.rel_path.clone())
                .unwrap_or_default());
        }
        let mut paths: Vec<String> = candidates.iter().map(|c| c.rel_path.clone()).collect();
        paths.sort();
        return Err(("ambiguous_link".to_owned(), paths));
    }
    Ok(candidates.remove(0).rel_path.clone())
}

pub(super) fn normalize_existing_path(knowledge_root: &Path, rel: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in Path::new(rel).components() {
        match comp {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    let _ = knowledge_root;
    out
}

/// Validate all (or one) knowledge collections for frontmatter, links and staleness.
#[must_use]
pub fn lint_knowledge(
    paths: &CofferPaths,
    filter_collection: Option<&str>,
    today_epoch_days: i64,
) -> KbLintResponse {
    lint_knowledge_filtered(paths, filter_collection, None, today_epoch_days)
}

/// Lint with optional document path filter (recomputes counts and groups).
#[must_use]
pub fn lint_knowledge_filtered(
    paths: &CofferPaths,
    filter_collection: Option<&str>,
    path_filter: Option<&str>,
    today_epoch_days: i64,
) -> KbLintResponse {
    let knowledge_root = paths.knowledge_dir();
    let collections = list_collections(&knowledge_root);
    let mut findings: Vec<KbLintFinding> = Vec::new();
    let mut pages: Vec<KbPageInfo> = Vec::new();
    let mut in_scope_collections: Vec<KbCollection> = Vec::new();
    for col in collections {
        let pages_files = collect_collection_pages(&col);
        for file in &pages_files {
            if let Some(page) = parse_page(&knowledge_root, &col.name, file) {
                pages.push(page);
            }
        }
        if filter_collection.is_none_or(|f| f == col.name) {
            in_scope_collections.push(col);
        }
    }
    let wiki_index = build_page_index(&pages);
    let mut docs_checked = 0usize;

    for col in &in_scope_collections {
        let col_pages: Vec<&KbPageInfo> =
            pages.iter().filter(|p| p.collection == col.name).collect();
        docs_checked += col_pages.len();
        if !col.readme_exists {
            findings.push(finding(
                "error",
                "missing_readme",
                &col.name,
                Some(format!("{}/README.md", col.name)),
                None,
                "collection README.md is missing",
            ));
        } else {
            if col.config.malformed {
                findings.push(finding(
                    "error",
                    "malformed_frontmatter",
                    &col.name,
                    Some(format!("{}/README.md", col.name)),
                    None,
                    &format!(
                        "collection README frontmatter parse error: {}",
                        col.config.parse_error.clone().unwrap_or_default()
                    ),
                ));
            }
            for (field, value) in [("rules", &col.config.rules), ("entry", &col.config.entry)] {
                if let Some(decl) = value {
                    if let Err(reason) = validate_declaration(&col.dir, &knowledge_root, decl) {
                        findings.push(finding(
                            "warning",
                            "invalid_readme_declaration",
                            &col.name,
                            Some(format!("{}/README.md", col.name)),
                            Some(decl.clone()),
                            &format!("{field}: {reason}"),
                        ));
                    }
                }
            }
        }
        // Duplicate alias detection within a collection.
        let mut alias_owner: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for page in &col_pages {
            for alias in &page.aliases {
                let key = normalize_kb_key(alias);
                if !key.is_empty() {
                    alias_owner
                        .entry(key)
                        .or_default()
                        .push(page.rel_path.clone());
                }
            }
        }
        for (alias, owners) in alias_owner {
            let mut unique: Vec<String> = owners;
            unique.sort();
            unique.dedup();
            if unique.len() > 1 {
                findings.push(finding(
                    "warning",
                    "duplicate_alias",
                    &col.name,
                    unique.first().cloned(),
                    Some(alias.clone()),
                    &format!("duplicate alias '{alias}' in {}", unique.join(", ")),
                ));
            }
        }
        for page in &col_pages {
            lint_page(
                col,
                page,
                &knowledge_root,
                &wiki_index,
                today_epoch_days,
                &mut findings,
            );
        }
    }
    let global_status = global_md_status(paths);
    if global_status.too_long {
        findings.push(finding(
            "warning",
            "global_md_too_long",
            "",
            Some("instructions/global.md".to_owned()),
            None,
            &global_status
                .warning
                .clone()
                .unwrap_or_else(|| "global.md exceeds 80 lines".to_owned()),
        ));
    }
    if let Some(path) = path_filter {
        findings.retain(|f| f.path.as_deref() == Some(path));
    }
    let error_count = findings.iter().filter(|f| f.severity == "error").count();
    let warning_count = findings.iter().filter(|f| f.severity == "warning").count();
    let groups = build_groups(&findings);
    KbLintResponse {
        collections_checked: in_scope_collections.len(),
        docs_checked,
        error_count,
        warning_count,
        findings,
        groups,
    }
}

fn group_kind_message(kind: &str) -> &'static str {
    match kind {
        "missing_readme" => "Collection README.md is missing",
        "malformed_frontmatter" => "Malformed YAML frontmatter",
        "invalid_readme_declaration" => "README rules/entry declaration is invalid",
        "duplicate_alias" => "Alias is used by more than one document",
        "missing_title" => "Document has no frontmatter title or # Heading",
        "invalid_verified_at" => "verified_at is not a valid YYYY-MM-DD date",
        "stale_document" => "Documents older than their staleness threshold",
        "missing_sources" => "Frontmatter is missing `sources`",
        "missing_applies_to" => "Frontmatter is missing `applies_to`",
        "dead_link" => "Links point to missing or invalid targets",
        "ambiguous_link" => "Wiki links match multiple documents",
        "outside_link" => "Links escape the knowledge root",
        "global_md_too_long" => "global.md exceeds the recommended 80 lines",
        _ => "Knowledge lint findings",
    }
}

fn build_groups(findings: &[KbLintFinding]) -> Vec<KbLintGroup> {
    let mut grouped: BTreeMap<(String, String), Vec<&KbLintFinding>> = BTreeMap::new();
    for finding in findings {
        grouped
            .entry((finding.kind.clone(), finding.severity.clone()))
            .or_default()
            .push(finding);
    }
    let mut groups: Vec<KbLintGroup> = grouped
        .into_iter()
        .map(|((kind, severity), items)| {
            let mut files: Vec<String> = Vec::new();
            for item in &items {
                let label = match item.path.clone() {
                    Some(path) => match item.line {
                        Some(line) => format!("- {path}:{line} — {}", item.message),
                        None => format!("- {path} — {}", item.message),
                    },
                    None => format!("- {} — {}", item.collection.clone().unwrap_or_default(), item.message),
                };
                if files.len() < 200 {
                    files.push(label);
                }
            }
            let collection = items
                .first()
                .and_then(|f| f.collection.clone())
                .unwrap_or_default();
            let command = if collection.is_empty() {
                "coffer kb lint --json".to_owned()
            } else {
                format!("coffer kb lint {collection} --json")
            };
            let rules_line = if collection.is_empty() {
                String::new()
            } else {
                format!(
                    "Collection rules: vault/knowledge/{collection}/README.md.\n"
                )
            };
            let agent_prompt = format!(
                "Fix Coffer knowledge lint findings of kind `{kind}` ({severity}) — {}.\n{rules_line}Affected files:\n{}\nConstraints: only change the frontmatter or links needed for these findings; do not delete document content; do not change collection privacy settings; finish by running `{command}` and confirm this kind has no remaining findings.",
                group_kind_message(&kind),
                files.join("\n")
            );
            let message = group_kind_message(&kind).to_owned();
            KbLintGroup {
                kind,
                severity,
                count: items.len(),
                message,
                agent_prompt,
            }
        })
        .collect();
    groups.sort_by(|a, b| {
        let rank = |s: &str| if s == "error" { 0 } else { 1 };
        rank(&a.severity)
            .cmp(&rank(&b.severity))
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| a.kind.cmp(&b.kind))
    });
    groups
}

fn _keep_import(_: KbLintFinding) {}
