//! Safe read-only access to image assets under `vault/knowledge`.

use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// Upper bound for a single knowledge image response.
pub const MAX_ASSET_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnowledgeAsset {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetError {
    pub code: &'static str,
    pub message: String,
}

impl AssetError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// Map an allowed image extension (case-insensitive) to its MIME type.
#[must_use]
pub fn image_mime_for_path(path: &Path) -> Option<&'static str> {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())?
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "svg" => Some("image/svg+xml"),
        _ => None,
    }
}

fn normalized_relative(raw: &str) -> Option<PathBuf> {
    if raw.is_empty()
        || raw.starts_with('/')
        || raw.contains('\\')
        || raw.contains('\0')
        || raw.chars().any(char::is_control)
    {
        return None;
    }
    let mut normalized = PathBuf::new();
    for component in Path::new(raw).components() {
        match component {
            Component::Normal(part) => {
                let text = part.to_str()?;
                if text.is_empty() || text.starts_with('.') {
                    return None;
                }
                normalized.push(part);
            }
            _ => return None,
        }
    }
    (!normalized.as_os_str().is_empty()).then_some(normalized)
}

fn is_executable(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

fn canonical_has_hidden_component(relative: &Path) -> bool {
    relative.components().any(|component| match component {
        Component::Normal(part) => part.to_str().is_some_and(|value| value.starts_with('.')),
        _ => true,
    })
}

fn canonicalize_error(err: &std::io::Error, rel: &str) -> AssetError {
    match err.kind() {
        std::io::ErrorKind::NotFound => AssetError::new(
            "knowledge_asset_not_found",
            format!("Knowledge asset not found: {rel}"),
        ),
        std::io::ErrorKind::PermissionDenied => AssetError::new(
            "knowledge_asset_forbidden",
            format!("Knowledge asset is not readable: {rel}"),
        ),
        _ => AssetError::new(
            "knowledge_asset_read_failed",
            format!("Failed to resolve knowledge asset: {rel}"),
        ),
    }
}

fn open_or_read_error(err: &std::io::Error, rel: &str) -> AssetError {
    #[cfg(unix)]
    if err.raw_os_error() == Some(libc::ELOOP) {
        return AssetError::new(
            "knowledge_asset_forbidden",
            "Symlinks are not served as knowledge assets",
        );
    }
    match err.kind() {
        std::io::ErrorKind::NotFound => canonicalize_error(err, rel),
        std::io::ErrorKind::PermissionDenied => AssetError::new(
            "knowledge_asset_forbidden",
            format!("Knowledge asset is not readable: {rel}"),
        ),
        _ => AssetError::new(
            "knowledge_asset_read_failed",
            format!("Failed to read knowledge asset: {rel}"),
        ),
    }
}

fn too_large() -> AssetError {
    AssetError::new(
        "knowledge_asset_too_large",
        format!(
            "Knowledge asset exceeds the {} MB limit",
            MAX_ASSET_BYTES / (1024 * 1024)
        ),
    )
}

/// Read an image asset confined to `knowledge_root`, rejecting traversal,
/// symlink escapes, non-image files, executables and oversized files.
pub fn read_knowledge_asset(
    knowledge_root: &Path,
    raw_path: &str,
) -> Result<KnowledgeAsset, AssetError> {
    let Some(relative) = normalized_relative(raw_path.trim()) else {
        return Err(AssetError::new(
            "invalid_knowledge_path",
            "Asset path must be a relative path inside vault/knowledge",
        ));
    };
    if image_mime_for_path(&relative).is_none() {
        return Err(AssetError::new(
            "knowledge_asset_unsupported_type",
            "Only image assets (png, jpg, jpeg, gif, webp, svg) can be served",
        ));
    }
    let root = fs::canonicalize(knowledge_root).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            AssetError::new(
                "knowledge_asset_not_found",
                "Knowledge directory does not exist",
            )
        } else {
            AssetError::new(
                "knowledge_asset_read_failed",
                "Failed to resolve knowledge directory",
            )
        }
    })?;
    let candidate = root.join(&relative);
    let (Some(parent), Some(file_name)) = (candidate.parent(), candidate.file_name()) else {
        return Err(AssetError::new(
            "invalid_knowledge_path",
            "Asset path must name a file",
        ));
    };
    let canonical_parent =
        fs::canonicalize(parent).map_err(|err| canonicalize_error(&err, raw_path))?;
    let Ok(parent_relative) = canonical_parent.strip_prefix(&root) else {
        return Err(AssetError::new(
            "knowledge_asset_forbidden",
            "Asset resolves outside vault/knowledge",
        ));
    };
    if canonical_has_hidden_component(parent_relative) {
        return Err(AssetError::new(
            "knowledge_asset_forbidden",
            "Hidden knowledge paths are not served",
        ));
    }
    let leaf = canonical_parent.join(file_name);
    let Some(mime) = image_mime_for_path(&leaf) else {
        return Err(AssetError::new(
            "knowledge_asset_unsupported_type",
            "Only image assets can be served",
        ));
    };
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(not(unix))]
    if fs::symlink_metadata(&leaf)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(AssetError::new(
            "knowledge_asset_forbidden",
            "Symlinks are not served as knowledge assets",
        ));
    }
    let file = options
        .open(&leaf)
        .map_err(|err| open_or_read_error(&err, raw_path))?;
    let meta = file
        .metadata()
        .map_err(|err| open_or_read_error(&err, raw_path))?;
    if !meta.is_file() {
        return Err(AssetError::new(
            "knowledge_asset_not_found",
            format!("Knowledge asset is not a regular file: {raw_path}"),
        ));
    }
    if is_executable(&meta) {
        return Err(AssetError::new(
            "knowledge_asset_forbidden",
            "Executable files are not served as knowledge assets",
        ));
    }
    if meta.len() > MAX_ASSET_BYTES {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    file.take(MAX_ASSET_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|err| open_or_read_error(&err, raw_path))?;
    if bytes.len() as u64 > MAX_ASSET_BYTES {
        return Err(too_large());
    }
    let size = bytes.len() as u64;
    Ok(KnowledgeAsset { bytes, mime, size })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("axrel-kb-asset-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("team/assets")).unwrap();
        root
    }

    #[test]
    fn serves_relative_image_and_rejects_traversal_and_non_images() {
        let root = temp_root("serve");
        fs::write(root.join("team/assets/pic.png"), b"\x89PNG\r\n").unwrap();
        fs::write(root.join("team/doc.md"), b"# Doc").unwrap();
        let asset = read_knowledge_asset(&root, "team/assets/pic.png").unwrap();
        assert_eq!(asset.mime, "image/png");
        assert_eq!(asset.bytes, b"\x89PNG\r\n");
        assert_eq!(
            read_knowledge_asset(&root, "../secrets/a.enc")
                .unwrap_err()
                .code,
            "invalid_knowledge_path"
        );
        assert_eq!(
            read_knowledge_asset(&root, "/etc/passwd").unwrap_err().code,
            "invalid_knowledge_path"
        );
        assert_eq!(
            read_knowledge_asset(&root, "team/doc.md").unwrap_err().code,
            "knowledge_asset_unsupported_type"
        );
        assert_eq!(
            read_knowledge_asset(&root, "team/assets/missing.png")
                .unwrap_err()
                .code,
            "knowledge_asset_not_found"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_symlink_escape_and_oversize() {
        let root = temp_root("symlink");
        fs::write(root.join("team/assets/pic.png"), b"\x89PNG\r\n").unwrap();
        let outside = root
            .parent()
            .unwrap()
            .join(format!("axrel-kb-asset-outside-{}.png", std::process::id()));
        fs::write(&outside, b"secret").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, root.join("team/assets/escape.png")).unwrap();
        assert_eq!(
            read_knowledge_asset(&root, "team/assets/escape.png")
                .unwrap_err()
                .code,
            "knowledge_asset_forbidden"
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                root.join("team/assets/pic.png"),
                root.join("team/assets/inside.png"),
            )
            .unwrap();
            assert_eq!(
                read_knowledge_asset(&root, "team/assets/inside.png")
                    .unwrap_err()
                    .code,
                "knowledge_asset_forbidden"
            );
        }
        let big = root.join("team/assets/big.png");
        fs::write(
            &big,
            vec![0u8; usize::try_from(MAX_ASSET_BYTES + 1).unwrap()],
        )
        .unwrap();
        assert_eq!(
            read_knowledge_asset(&root, "team/assets/big.png")
                .unwrap_err()
                .code,
            "knowledge_asset_too_large"
        );
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_file(&outside);
    }
}
