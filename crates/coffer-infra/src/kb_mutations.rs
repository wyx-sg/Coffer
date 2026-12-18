//! Create-only knowledge document/collection writers, trash deletes and restores.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

use coffer_domain::kb_frontmatter::epoch_days_to_ymd;
use coffer_ipc::{KbNewCollectionRequest, KbNewDocRequest};

use crate::kb_summary::today_epoch_days;
use crate::paths::CofferPaths;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KbOpError {
    pub code: &'static str,
    pub message: String,
    pub next_action: String,
}

impl KbOpError {
    pub(crate) fn new(
        code: &'static str,
        message: impl Into<String>,
        next_action: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            next_action: next_action.into(),
        }
    }
}

fn safe_component(raw: &str) -> bool {
    !raw.is_empty()
        && raw != "."
        && raw != ".."
        && !raw.starts_with('.')
        && !raw.contains(['/', '\\'])
        && !raw.chars().any(char::is_control)
}

fn validate_collection_name(raw: &str) -> Result<String, KbOpError> {
    let trimmed = raw.trim();
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 100
        && !trimmed.starts_with('.')
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if !valid {
        return Err(KbOpError::new(
            "invalid_collection_name",
            "Collection name must use ASCII letters, digits, '-' or '_'".to_owned(),
            "Try a name like `runbooks` or `team-notes`",
        ));
    }
    Ok(trimmed.to_owned())
}

pub(crate) fn validate_relative_md_path(raw: &str) -> Result<String, KbOpError> {
    let trimmed = raw.trim().trim_start_matches('/');
    if trimmed.is_empty() || !trimmed.ends_with(".md") {
        return Err(KbOpError::new(
            "invalid_knowledge_path",
            "Path must be a relative `.md` path".to_owned(),
            "Use a path like `runbooks/deploy.md`",
        ));
    }
    let mut parts = Vec::new();
    for part in trimmed.split('/') {
        if !safe_component(part) {
            return Err(KbOpError::new(
                "invalid_knowledge_path",
                "Path contains an unsafe or hidden segment".to_owned(),
                "Use plain relative path segments without leading dots",
            ));
        }
        parts.push(part);
    }
    Ok(parts.join("/"))
}

fn normalize_file_name(raw: &str) -> Result<String, KbOpError> {
    let mut name = raw.trim().to_owned();
    if name.to_ascii_lowercase().ends_with(".md") {
        name.truncate(name.len().saturating_sub(3));
    }
    let name = name.trim().replace(char::is_whitespace, "-");
    let valid = !name.is_empty()
        && name.len() <= 160
        && !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control);
    if !valid {
        return Err(KbOpError::new(
            "invalid_file_name",
            "File name must be a single safe filename".to_owned(),
            "Use letters, digits and dashes like `deploy-checklist`",
        ));
    }
    Ok(format!("{name}.md"))
}

fn clean_title(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn yaml_quoted(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| format!("\"{}\"", value.replace('"', "'")))
}

fn validate_folder(folder: Option<&str>) -> Result<Option<String>, KbOpError> {
    let Some(raw) = folder else {
        return Ok(None);
    };
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Ok(Some(String::new()));
    }
    let mut parts = Vec::new();
    for part in trimmed.split('/') {
        if !safe_component(part) {
            return Err(KbOpError::new(
                "invalid_knowledge_folder",
                "Folder contains an unsafe or hidden segment".to_owned(),
                "Choose an existing folder such as `pages`",
            ));
        }
        parts.push(part);
    }
    Ok(Some(parts.join("/")))
}

fn write_create_new(path: &Path, content: &str) -> Result<(), KbOpError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|err| {
            if err.kind() == ErrorKind::AlreadyExists {
                KbOpError::new(
                    "knowledge_exists",
                    format!(
                        "{} already exists",
                        path.file_name().and_then(|n| n.to_str()).unwrap_or("file")
                    ),
                    "Open the existing document instead",
                )
            } else {
                KbOpError::new(
                    "io_error",
                    err.to_string(),
                    "Check ~/.coffer/vault/knowledge permissions",
                )
            }
        })?;
    file.write_all(content.as_bytes()).map_err(|err| {
        KbOpError::new(
            "io_error",
            err.to_string(),
            "Check ~/.coffer/vault/knowledge permissions",
        )
    })
}

/// Create a new Markdown document, refusing to overwrite an existing file.
pub fn create_document(paths: &CofferPaths, req: &KbNewDocRequest) -> Result<String, KbOpError> {
    let collection = validate_collection_name(&req.collection).map_err(|err| {
        KbOpError::new(
            "knowledge_collection_not_found",
            format!(
                "{collection_msg}: {}",
                req.collection.trim(),
                collection_msg = err.message
            ),
            "Choose an existing collection or create one first",
        )
    })?;
    let col_dir = paths.knowledge_dir().join(&collection);
    if !col_dir.is_dir() {
        return Err(KbOpError::new(
            "knowledge_collection_not_found",
            format!("collection `{collection}` does not exist"),
            "Create the collection first with New collection",
        ));
    }
    let file_name = normalize_file_name(&req.file_name)?;
    let folder = match validate_folder(req.folder.as_deref())? {
        Some(folder) => folder,
        None if col_dir.join("pages").is_dir() => "pages".to_owned(),
        None => String::new(),
    };
    let rel = if folder.is_empty() {
        format!("{collection}/{file_name}")
    } else {
        format!("{collection}/{folder}/{file_name}")
    };
    let full = paths.knowledge_dir().join(&rel);
    if full.exists() {
        return Err(KbOpError::new(
            "knowledge_exists",
            format!("{rel} already exists"),
            "Open the existing document instead",
        ));
    }
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            KbOpError::new(
                "io_error",
                err.to_string(),
                "Check ~/.coffer/vault/knowledge permissions",
            )
        })?;
    }
    let fallback_title = file_name.trim_end_matches(".md").replace('-', " ");
    let title = clean_title(req.title.as_deref().unwrap_or_default(), &fallback_title);
    let verified_at = epoch_days_to_ymd(today_epoch_days());
    let mut front = format!(
        "---\ntitle: {}\nverified_at: {verified_at}\n",
        yaml_quoted(&title)
    );
    if let Some(doc_type) = req
        .doc_type
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        front.push_str(&format!("type: {}\n", yaml_quoted(doc_type)));
    }
    front.push_str("---\n\n");
    front.push_str(&format!("# {title}\n\n"));
    write_create_new(&full, &front)?;
    Ok(rel)
}

/// Create a collection directory + README skeleton (fail-closed group chat default).
pub fn create_collection(
    paths: &CofferPaths,
    req: &KbNewCollectionRequest,
) -> Result<String, KbOpError> {
    let name = validate_collection_name(&req.name)?;
    let knowledge = paths.knowledge_dir();
    let dir = knowledge.join(&name);
    if dir.exists() {
        return Err(KbOpError::new(
            "knowledge_collection_exists",
            format!("collection `{name}` already exists"),
            "Open the existing collection instead",
        ));
    }
    fs::create_dir_all(&dir).map_err(|err| {
        KbOpError::new(
            "io_error",
            err.to_string(),
            "Check ~/.coffer/vault/knowledge permissions",
        )
    })?;
    let title = clean_title(req.title.as_deref().unwrap_or_default(), &name);
    let visibility = if req.allow_group_chat {
        String::new()
    } else {
        "visibility: private\n".to_owned()
    };
    let content = format!(
        "---\ntitle: {}\nuploads: sources\nallow_group_chat: {}\n{visibility}---\n\n# {title}\n\n",
        yaml_quoted(&title),
        req.allow_group_chat
    );
    let readme = dir.join("README.md");
    if let Err(err) = write_create_new(&readme, &content) {
        let _ = fs::remove_dir_all(&dir);
        return Err(err);
    }
    Ok(name)
}

/// Normalize a vault-relative path for safe resolution (no `..`, no hidden segments).
#[must_use]
pub fn sanitize_vault_relative(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_start_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let mut out = PathBuf::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(part) => {
                let text = part.to_string_lossy();
                if text.starts_with('.') {
                    return None;
                }
                out.push(part);
            }
            _ => return None,
        }
    }
    Some(out)
}
