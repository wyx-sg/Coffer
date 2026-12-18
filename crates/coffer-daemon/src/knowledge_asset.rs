//! Restricted read-only knowledge image asset endpoint (G10).

use std::fs;
use std::path::{Component, Path as StdPath, PathBuf};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use coffer_infra::kb_asset::{AssetError, read_knowledge_asset};
use serde::Deserialize;

use crate::{DaemonState, api_error};

#[derive(Debug, Deserialize)]
pub struct AssetQuery {
    pub path: String,
}

fn error_response(err: AssetError) -> Response {
    let status = match err.code {
        "invalid_knowledge_path" => StatusCode::BAD_REQUEST,
        "knowledge_asset_forbidden" => StatusCode::FORBIDDEN,
        "knowledge_asset_not_found" => StatusCode::NOT_FOUND,
        "knowledge_asset_too_large" => StatusCode::PAYLOAD_TOO_LARGE,
        "knowledge_asset_unsupported_type" => StatusCode::UNSUPPORTED_MEDIA_TYPE,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let next_action = match err.code {
        "invalid_knowledge_path" => "Use a relative image path inside vault/knowledge",
        "knowledge_asset_forbidden" => {
            "Only regular non-executable images inside vault/knowledge are served"
        }
        "knowledge_asset_not_found" => "Refresh the knowledge list",
        "knowledge_asset_too_large" => "Open the image directly from the vault",
        "knowledge_asset_unsupported_type" => {
            "Only png, jpg, jpeg, gif, webp and svg assets are supported"
        }
        _ => "Check vault/knowledge permissions",
    };
    api_error(status, err.code, err.message, next_action)
}

pub async fn handle_knowledge_asset(
    State(state): State<Arc<DaemonState>>,
    Query(query): Query<AssetQuery>,
) -> Response {
    let root = state.paths.knowledge_dir();
    let raw_path = query.path;
    let result = tokio::task::spawn_blocking(move || read_knowledge_asset(&root, &raw_path)).await;
    match result {
        Ok(Ok(asset)) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, asset.mime)
            .header(header::CONTENT_LENGTH, asset.size.to_string())
            .header("x-content-type-options", "nosniff")
            .header("cache-control", "no-store")
            .header(
                "content-security-policy",
                "default-src 'none'; style-src 'unsafe-inline'; sandbox",
            )
            .body(axum::body::Body::from(asset.bytes))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        Ok(Err(err)) => error_response(err),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_asset_read_failed",
            err.to_string(),
            "Retry opening the asset",
        ),
    }
}

fn has_hidden_component(relative: &StdPath) -> bool {
    relative.components().any(|comp| match comp {
        Component::Normal(part) => part
            .to_str()
            .is_none_or(|v| v.is_empty() || v.starts_with('.')),
        _ => true,
    })
}

/// Normalize a knowledge document path and verify its canonical parent and leaf
/// stay strictly inside the canonical `knowledge` directory with no hidden parts or symlinks.
pub(crate) fn safe_knowledge_path(root: &StdPath, raw: &str) -> Option<(String, PathBuf)> {
    let trimmed = raw.trim();
    let invalid = trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
        || trimmed.chars().any(char::is_control);
    if invalid {
        return None;
    }
    let mut normalized_raw = trimmed.to_owned();
    if !normalized_raw.ends_with(".md") {
        normalized_raw.push_str(".md");
    }
    let mut normalized = PathBuf::new();
    for comp in StdPath::new(&normalized_raw).components() {
        let Component::Normal(part) = comp else {
            return None;
        };
        let text = part.to_str()?;
        if text.is_empty() || text.starts_with('.') {
            return None;
        }
        normalized.push(part);
    }
    if normalized.as_os_str().is_empty() {
        return None;
    }
    let canonical_root = fs::canonicalize(root).ok()?;
    let joined = canonical_root.join(&normalized);
    let leaf_name = joined.file_name()?.to_owned();
    let parent = joined.parent()?;
    let mut ancestor = parent.to_path_buf();
    let mut suffix = Vec::new();
    let canonical_parent = loop {
        if let Ok(canonical) = fs::canonicalize(&ancestor) {
            break canonical;
        }
        if ancestor == canonical_root || !ancestor.starts_with(&canonical_root) {
            return None;
        }
        let name = ancestor.file_name()?.to_owned();
        if !ancestor.pop() {
            return None;
        }
        suffix.push(name);
    };
    if !canonical_parent.starts_with(&canonical_root) {
        return None;
    }
    let parent_relative = canonical_parent.strip_prefix(&canonical_root).ok()?;
    if has_hidden_component(parent_relative) {
        return None;
    }
    let mut resolved_parent = canonical_parent;
    for part in suffix.into_iter().rev() {
        resolved_parent.push(part);
    }
    let leaf = resolved_parent.join(leaf_name);
    if !leaf.starts_with(&canonical_root) {
        return None;
    }
    match fs::symlink_metadata(&leaf) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => return None,
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    Some((normalized.to_string_lossy().into_owned(), leaf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_path_rejects_hidden_traversal_symlinks_and_outside() {
        let base = std::env::temp_dir().join(format!(
            "coffer-kb-admin-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let root = base.join("knowledge");
        std::fs::create_dir_all(root.join("team")).unwrap();
        std::fs::write(root.join("team/doc.md"), "ok").unwrap();
        let outside = base.join("outside.md");
        std::fs::write(&outside, "secret").unwrap();
        let (rel, full) = safe_knowledge_path(&root, "team/doc").unwrap();
        assert_eq!(rel, "team/doc.md");
        assert_eq!(full, root.canonicalize().unwrap().join("team/doc.md"));
        assert!(safe_knowledge_path(&root, "../escape.md").is_none());
        assert!(safe_knowledge_path(&root, ".hidden/doc.md").is_none());
        assert!(safe_knowledge_path(&root, "team/.secret.md").is_none());
        assert!(safe_knowledge_path(&root, "a\\..\\b.md").is_none());
        let nested = safe_knowledge_path(&root, "team/new/nested.md").unwrap();
        assert_eq!(nested.0, "team/new/nested.md");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("team/link.md")).unwrap();
            assert!(safe_knowledge_path(&root, "team/link.md").is_none());
            let outside_dir = base.join("outside-dir");
            std::fs::create_dir_all(&outside_dir).unwrap();
            std::fs::write(outside_dir.join("x.md"), "x").unwrap();
            std::os::unix::fs::symlink(&outside_dir, root.join("team/escape-dir")).unwrap();
            assert!(safe_knowledge_path(&root, "team/escape-dir/x.md").is_none());
            std::os::unix::fs::symlink(&outside_dir, root.join("linked")).unwrap();
            assert!(safe_knowledge_path(&root, "linked/new.md").is_none());
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
