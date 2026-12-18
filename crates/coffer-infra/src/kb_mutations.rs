//! Create-only knowledge document/collection writers (filesystem adapter).

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;

pub use coffer_app::knowledge_governance::{
    KbOpError, sanitize_vault_relative, validate_relative_md_path,
};
use coffer_app::knowledge_governance::{
    clean_title, default_title_for_file, normalize_file_name, render_collection_readme,
    render_document_skeleton, validate_collection_name, validate_folder,
};
use coffer_domain::kb_frontmatter::epoch_days_to_ymd;
use coffer_ipc::{KbNewCollectionRequest, KbNewDocRequest};

use crate::kb_summary::today_epoch_days;
use crate::paths::CofferPaths;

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
    let title = clean_title(
        req.title.as_deref().unwrap_or_default(),
        &default_title_for_file(&file_name),
    );
    let verified_at = epoch_days_to_ymd(today_epoch_days());
    let content = render_document_skeleton(&title, req.doc_type.as_deref(), &verified_at);
    write_create_new(&full, &content)?;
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
    let content = render_collection_readme(&title, req.allow_group_chat);
    let readme = dir.join("README.md");
    if let Err(err) = write_create_new(&readme, &content) {
        let _ = fs::remove_dir_all(&dir);
        return Err(err);
    }
    Ok(name)
}
