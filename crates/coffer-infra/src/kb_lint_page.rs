//! Per-page knowledge lint checks (frontmatter, staleness, wiki and Markdown links).

use std::fs;
use std::path::{Path, PathBuf};

use coffer_domain::kb_frontmatter::{
    is_valid_ymd, lint_stale_days, parse_kb_page, stale_threshold_days,
};
use coffer_domain::kb_links::{LinkResolveError, extract_links, resolve_markdown_target};
use coffer_ipc::KbLintFinding;

use crate::kb_lint::{WikiCandidate, normalize_existing_path, resolve_wiki};
use crate::kb_store::{KbCollection, KbPageInfo};

pub(super) fn validate_declaration(
    collection_dir: &Path,
    knowledge_root: &Path,
    decl: &str,
) -> Result<(), String> {
    if decl.starts_with('/') {
        return Err("declaration must be relative".to_owned());
    }
    if decl
        .split('/')
        .any(|seg| seg.starts_with('.') && seg != "." && seg != "..")
    {
        return Err("declaration contains hidden segment".to_owned());
    }
    let mut normalized = PathBuf::new();
    for comp in collection_dir.join(decl).components() {
        match comp {
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            std::path::Component::CurDir => {}
            other => normalized.push(other.as_os_str()),
        }
    }
    let root_norm = normalize_existing_path(Path::new(""), &knowledge_root.to_string_lossy());
    let _ = root_norm;
    if !normalized.starts_with(knowledge_root) {
        return Err("declaration escapes knowledge root".to_owned());
    }
    if !normalized.is_file() {
        return Err("declaration target does not exist".to_owned());
    }
    Ok(())
}

pub(super) fn lint_page(
    col: &KbCollection,
    page: &KbPageInfo,
    knowledge_root: &Path,
    wiki_index: &[WikiCandidate],
    today: i64,
    findings: &mut Vec<KbLintFinding>,
) {
    if page.malformed {
        findings.push(finding(
            "error",
            "malformed_frontmatter",
            &page.collection,
            Some(page.rel_path.clone()),
            None,
            &format!(
                "malformed YAML frontmatter: {}",
                page.parse_error.clone().unwrap_or_default()
            ),
        ));
        return;
    }
    let has_heading = page.body.lines().any(|l| l.trim().starts_with("# "));
    let meta_title =
        parse_kb_page(&fs::read_to_string(knowledge_root.join(&page.rel_path)).unwrap_or_default())
            .title;
    if meta_title.is_none() && !has_heading {
        findings.push(finding(
            "warning",
            "missing_title",
            &page.collection,
            Some(page.rel_path.clone()),
            None,
            "frontmatter title and body # Heading are both missing",
        ));
    }
    if let Some(verified) = &page.verified_at {
        if !is_valid_ymd(verified) {
            findings.push(finding(
                "error",
                "invalid_verified_at",
                &page.collection,
                Some(page.rel_path.clone()),
                Some(verified.clone()),
                "verified_at must be a valid YYYY-MM-DD date",
            ));
        } else {
            if page.used_legacy_verified {
                findings.push(finding(
                    "warning",
                    "legacy_verified_field",
                    &page.collection,
                    Some(page.rel_path.clone()),
                    Some(verified.clone()),
                    "legacy `verified` field used; prefer `verified_at`",
                ));
            }
            let threshold = stale_threshold_days(&page.rel_path, &col.config);
            if let Some(age) = lint_stale_days(verified, threshold, today) {
                findings.push(finding(
                    "warning",
                    "stale_document",
                    &page.collection,
                    Some(page.rel_path.clone()),
                    None,
                    &format!("verified {age} days ago (threshold {threshold} days)"),
                ));
            }
        }
    }
    let meta =
        parse_kb_page(&fs::read_to_string(knowledge_root.join(&page.rel_path)).unwrap_or_default());
    if !meta.has_sources {
        findings.push(finding(
            "warning",
            "missing_sources",
            &page.collection,
            Some(page.rel_path.clone()),
            None,
            "frontmatter is missing `sources`",
        ));
    }
    if !meta.has_applies_to {
        findings.push(finding(
            "warning",
            "missing_applies_to",
            &page.collection,
            Some(page.rel_path.clone()),
            None,
            "frontmatter is missing `applies_to`",
        ));
    }
    let links = extract_links(&page.body);
    for wiki in links.wiki {
        match resolve_wiki(wiki_index, page, &wiki.target) {
            Ok(_) => {}
            Err((kind, candidates)) => {
                let message = if kind == "ambiguous_link" {
                    format!("wiki link '{}' is ambiguous", wiki.target)
                } else {
                    format!("wiki link '{}' has no target", wiki.target)
                };
                findings.push(KbLintFinding {
                    severity: "error".to_owned(),
                    kind,
                    collection: Some(page.collection.clone()),
                    path: Some(page.rel_path.clone()),
                    target: Some(wiki.target),
                    candidates,
                    message,
                });
            }
        }
    }
    for link in links.markdown {
        match resolve_markdown_target(&page.rel_path, &page.collection, &link.target) {
            Err(LinkResolveError::OutsideKnowledgeRoot) => findings.push(finding(
                "error",
                "outside_link",
                &page.collection,
                Some(page.rel_path.clone()),
                Some(link.target.clone()),
                "link escapes the knowledge root",
            )),
            Err(LinkResolveError::HiddenPath) | Err(LinkResolveError::Invalid) => {
                findings.push(finding(
                    "error",
                    "dead_link",
                    &page.collection,
                    Some(page.rel_path.clone()),
                    Some(link.target.clone()),
                    "link target is invalid or hidden",
                ));
            }
            Ok(resolved) => {
                let target_path = knowledge_root.join(&resolved);
                if !target_path.exists() {
                    findings.push(finding(
                        "error",
                        "dead_link",
                        &page.collection,
                        Some(page.rel_path.clone()),
                        Some(link.target.clone()),
                        &format!("link target does not exist: {resolved}"),
                    ));
                }
            }
        }
    }
}

pub(super) fn finding(
    severity: &str,
    kind: &str,
    collection: &str,
    path: Option<String>,
    target: Option<String>,
    message: &str,
) -> KbLintFinding {
    KbLintFinding {
        severity: severity.to_owned(),
        kind: kind.to_owned(),
        collection: (!collection.is_empty()).then(|| collection.to_owned()),
        path,
        target,
        candidates: Vec::new(),
        message: message.to_owned(),
    }
}
