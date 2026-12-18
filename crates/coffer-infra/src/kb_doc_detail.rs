//! Single-document detail: properties, links, findings and attachments.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use coffer_domain::kb_search::KbHitLinks;
use coffer_domain::mini_yaml::{YamlValue, parse_yaml, split_frontmatter};
use coffer_ipc::{KbDocDetailResponse, KbDocProperty, KbLintFinding};
use rusqlite::params;

use crate::kb_docs::parse_json_list;
use crate::kb_index::KbIndex;
use crate::kb_lint::lint_knowledge;
use crate::kb_summary::today_epoch_days;
use crate::paths::CofferPaths;

fn render_property(value: &YamlValue) -> String {
    match value {
        YamlValue::Null => String::new(),
        YamlValue::Bool(b) => b.to_string(),
        YamlValue::Number(n) => n.to_string(),
        YamlValue::String(s) => s.clone(),
        YamlValue::List(items) => items
            .iter()
            .map(render_property)
            .collect::<Vec<_>>()
            .join(", "),
        YamlValue::Map(map) => map
            .iter()
            .map(|(k, v)| format!("{k}: {}", render_property(v)))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

fn parse_properties(content: &str) -> Vec<KbDocProperty> {
    let Ok(Some((front, _))) = split_frontmatter(content) else {
        return Vec::new();
    };
    let Ok(YamlValue::Map(map)) = parse_yaml(front) else {
        return Vec::new();
    };
    map.iter()
        .map(|(key, value)| KbDocProperty {
            key: key.clone(),
            value: render_property(value),
        })
        .collect()
}

fn hex_sha256(content: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(content.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Detail for one knowledge document, with frontmatter properties, links and findings.
pub fn doc_detail(
    index: &KbIndex,
    paths: &CofferPaths,
    rel_path: &str,
) -> Result<KbDocDetailResponse, String> {
    let knowledge_dir = paths.knowledge_dir();
    let full = knowledge_dir.join(rel_path);
    let content =
        fs::read_to_string(&full).map_err(|_| format!("knowledge_not_found: {rel_path}"))?;
    let meta = fs::metadata(&full).map_err(|e| e.to_string())?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let today = today_epoch_days();
    let lint = lint_knowledge(paths, None, today);
    let findings: Vec<KbLintFinding> = lint
        .findings
        .into_iter()
        .filter(|f| f.path.as_deref() == Some(rel_path))
        .collect();
    let collection = rel_path.split('/').next().unwrap_or("");
    let _ = index.sync(&knowledge_dir);
    let mut out = Vec::new();
    let mut incoming = Vec::new();
    if let Ok(conn) = index.lock_conn() {
        if let Ok(raw) = conn.query_row(
            "SELECT out_links_json FROM kb_docs WHERE path = ?1",
            params![rel_path],
            |row| row.get::<_, String>(0),
        ) {
            out = parse_json_list(&raw);
        }
        if let Ok(mut stmt) =
            conn.prepare("SELECT from_path FROM kb_links WHERE to_path = ?1 ORDER BY from_path")
        {
            if let Ok(rows) = stmt.query_map(params![rel_path], |row| row.get::<_, String>(0)) {
                for row in rows.flatten() {
                    incoming.push(row);
                }
            }
        }
    }
    let _ = collection;
    let attachments: Vec<String> = match Path::new(rel_path).parent() {
        Some(parent) => fs::read_dir(knowledge_dir.join(parent))
            .map(|entries| {
                let mut names: Vec<String> = entries
                    .flatten()
                    .filter_map(|entry| {
                        let path = entry.path();
                        (path.is_file() && path.extension().and_then(|e| e.to_str()) != Some("md"))
                            .then(|| entry.file_name().to_string_lossy().into_owned())
                    })
                    .collect();
                names.sort();
                names
            })
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let mut properties_map: BTreeMap<String, String> = BTreeMap::new();
    for prop in parse_properties(&content) {
        properties_map.insert(prop.key, prop.value);
    }
    let properties: Vec<KbDocProperty> = properties_map
        .into_iter()
        .map(|(key, value)| KbDocProperty { key, value })
        .collect();
    Ok(KbDocDetailResponse {
        path: rel_path.to_owned(),
        content: content.clone(),
        properties,
        mtime,
        etag: hex_sha256(&content),
        links: KbHitLinks { out, incoming },
        findings,
        attachments,
    })
}
