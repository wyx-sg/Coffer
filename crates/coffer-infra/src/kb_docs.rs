//! Knowledge document metadata listing and single-document detail.
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use coffer_domain::kb_frontmatter::{
    stale_threshold_days, verification_age_days, verification_state,
};
use coffer_domain::mini_yaml::{YamlValue, parse_yaml, split_frontmatter};
use coffer_ipc::{KbDocItem, KbDocsResponse, KbLintFinding};

use crate::kb_index::KbIndex;
use crate::kb_lint::lint_knowledge;
use crate::kb_store::list_collections;
use crate::kb_summary::today_epoch_days;
use crate::paths::CofferPaths;

struct RawRow {
    path: String,
    collection: String,
    title: String,
    summary: String,
    aliases_json: String,
    verified_at: Option<String>,
    description: Option<String>,
    doc_type: Option<String>,
    malformed: bool,
    mtime_secs: i64,
    size: i64,
    is_source: bool,
    out_links_json: String,
}

pub(crate) fn parse_json_list(raw: &str) -> Vec<String> {
    serde_json::from_str(raw).unwrap_or_default()
}

fn source_meta(knowledge_dir: &Path, rel: &str) -> (Option<String>, Option<String>) {
    let Ok(content) = fs::read_to_string(knowledge_dir.join(rel)) else {
        return (None, None);
    };
    let Ok(Some((front, _))) = split_frontmatter(&content) else {
        return (None, None);
    };
    let Ok(YamlValue::Map(map)) = parse_yaml(front) else {
        return (None, None);
    };
    let origin = map
        .get("origin")
        .and_then(|v| match v {
            YamlValue::String(s) => Some(s.clone()),
            YamlValue::Number(n) => Some(n.to_string()),
            YamlValue::Bool(b) => Some(b.to_string()),
            _ => None,
        })
        .filter(|s| !s.trim().is_empty());
    let retrieved_at = map
        .get("retrieved_at")
        .and_then(YamlValue::as_str)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    (origin, retrieved_at)
}

fn folder_of(collection: &str, path: &str) -> String {
    let rest = path.strip_prefix(&format!("{collection}/")).unwrap_or(path);
    match rest.rsplit_once('/') {
        Some((folder, _name)) => folder.to_owned(),
        None => String::new(),
    }
}

fn role_of(
    entry: Option<&str>,
    rules: Option<&str>,
    collection: &str,
    path: &str,
) -> Option<String> {
    let rest = path.strip_prefix(&format!("{collection}/")).unwrap_or(path);
    if rest == "log.md" {
        return Some("log".to_owned());
    }
    if let Some(entry) = entry {
        let normalized = entry.trim().trim_start_matches('/');
        if !normalized.is_empty()
            && (rest == normalized || rest.trim_end_matches(".md") == normalized)
        {
            return Some("entry".to_owned());
        }
    }
    if let Some(rules) = rules {
        let normalized = rules.trim().trim_start_matches('/');
        if !normalized.is_empty()
            && (rest == normalized || rest.trim_end_matches(".md") == normalized)
        {
            return Some("rules".to_owned());
        }
    }
    None
}

fn count_attachments(knowledge_dir: &Path, rel_path: &str) -> usize {
    let Some(parent) = Path::new(rel_path).parent() else {
        return 0;
    };
    let Ok(entries) = fs::read_dir(knowledge_dir.join(parent)) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| {
            let path = entry.path();
            path.is_file() && path.extension().and_then(|e| e.to_str()) != Some("md")
        })
        .count()
}

/// List document/source metadata with verification and lint counts.
pub fn list_docs(
    index: &KbIndex,
    paths: &CofferPaths,
    collection_filter: Option<&str>,
    kind_filter: Option<&str>,
) -> Result<KbDocsResponse, String> {
    let knowledge_dir = paths.knowledge_dir();
    index.sync(&knowledge_dir)?;
    let today = today_epoch_days();
    let lint = lint_knowledge(paths, None, today);
    let collections: HashMap<String, crate::kb_store::KbCollection> =
        list_collections(&knowledge_dir)
            .into_iter()
            .map(|c| (c.name.clone(), c))
            .collect();
    let findings_by_path: HashMap<String, Vec<&KbLintFinding>> = {
        let mut map: HashMap<String, Vec<&KbLintFinding>> = HashMap::new();
        for finding in &lint.findings {
            if let Some(path) = &finding.path {
                map.entry(path.clone()).or_default().push(finding);
            }
        }
        map
    };
    let rows: Vec<RawRow> = {
        let conn = index.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT path, collection, title, summary, aliases_json, verified_at,
                        description, doc_type, malformed, mtime_ns, size_bytes, is_source,
                        out_links_json FROM kb_docs ORDER BY collection, path",
            )
            .map_err(|e| e.to_string())?;
        let mapped = stmt
            .query_map([], |row| {
                Ok(RawRow {
                    path: row.get(0)?,
                    collection: row.get(1)?,
                    title: row.get(2)?,
                    summary: row.get(3)?,
                    aliases_json: row.get(4)?,
                    verified_at: row.get(5)?,
                    description: row.get(6)?,
                    doc_type: row.get(7)?,
                    malformed: row.get::<_, i64>(8)? != 0,
                    mtime_secs: row.get::<_, i64>(9)? / 1_000_000_000,
                    size: row.get(10)?,
                    is_source: row.get::<_, i64>(11)? != 0,
                    out_links_json: row.get(12)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in mapped {
            out.push(row.map_err(|e| e.to_string())?);
        }
        out
    };
    let mut incoming: HashMap<String, Vec<String>> = HashMap::new();
    if let Ok(conn) = index.lock_conn() {
        if let Ok(mut stmt) =
            conn.prepare("SELECT from_path, to_path FROM kb_links ORDER BY from_path")
        {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            }) {
                for row in rows.flatten() {
                    incoming.entry(row.1).or_default().push(row.0);
                }
            }
        }
    }
    let kind = kind_filter.unwrap_or("all");
    let mut docs = Vec::new();
    for row in rows {
        if row.is_source && kind == "docs" {
            continue;
        }
        if !row.is_source && kind == "sources" {
            continue;
        }
        if let Some(filter) = collection_filter {
            if filter != row.collection {
                continue;
            }
        }
        let col = collections.get(&row.collection);
        let threshold = col.map_or(180, |c| stale_threshold_days(&row.path, &c.config));
        let verification = if row.is_source {
            "fresh".to_owned()
        } else {
            verification_state(row.verified_at.as_deref(), threshold, today)
                .as_str()
                .to_owned()
        };
        let age_days = if row.is_source {
            None
        } else {
            verification_age_days(row.verified_at.as_deref(), today)
        };
        let (origin, retrieved_at) = if row.is_source {
            source_meta(&knowledge_dir, &row.path)
        } else {
            (None, None)
        };
        let path_findings = findings_by_path.get(&row.path).cloned().unwrap_or_default();
        let errors = path_findings
            .iter()
            .filter(|f| f.severity == "error")
            .count();
        let warnings = path_findings
            .iter()
            .filter(|f| f.severity == "warning")
            .count();
        let folder = folder_of(&row.collection, &row.path);
        let role = if row.is_source {
            None
        } else {
            role_of(
                col.and_then(|c| c.config.entry.as_deref()),
                col.and_then(|c| c.config.rules.as_deref()),
                &row.collection,
                &row.path,
            )
        };
        docs.push(KbDocItem {
            path: row.path.clone(),
            collection: row.collection,
            folder,
            title: row.title,
            description: row.description.or_else(|| {
                let trimmed = row.summary.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            }),
            doc_type: row.doc_type,
            aliases: parse_json_list(&row.aliases_json),
            role,
            verified_at: row.verified_at,
            verification,
            stale_after_days: threshold,
            age_days,
            mtime: row.mtime_secs,
            size: row.size,
            is_source: row.is_source,
            out_links: parse_json_list(&row.out_links_json),
            in_links: incoming.get(&row.path).cloned().unwrap_or_default(),
            errors,
            warnings,
            malformed: row.malformed,
            origin,
            retrieved_at,
            attachments: if row.is_source {
                count_attachments(&knowledge_dir, &row.path)
            } else {
                0
            },
        });
    }
    let total = docs.len();
    Ok(KbDocsResponse { docs, total })
}

pub use crate::kb_doc_detail::doc_detail;
