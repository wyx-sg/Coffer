//! Pure knowledge-governance rules: path validation, skeletons and legacy
//! frontmatter rewriting.

use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KbOpError {
    pub code: &'static str,
    pub message: String,
    pub next_action: String,
}

impl KbOpError {
    #[must_use]
    pub fn new(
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

pub fn validate_collection_name(raw: &str) -> Result<String, KbOpError> {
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

pub fn validate_relative_md_path(raw: &str) -> Result<String, KbOpError> {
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

pub fn normalize_file_name(raw: &str) -> Result<String, KbOpError> {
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

#[must_use]
pub fn clean_title(raw: &str, fallback: &str) -> String {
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

pub fn validate_folder(folder: Option<&str>) -> Result<Option<String>, KbOpError> {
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

#[must_use]
pub fn default_title_for_file(file_name: &str) -> String {
    file_name.trim_end_matches(".md").replace('-', " ")
}

fn yaml_quoted(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| format!("\"{}\"", value.replace('"', "'")))
}

#[must_use]
pub fn render_document_skeleton(title: &str, doc_type: Option<&str>, verified_at: &str) -> String {
    let mut front = format!(
        "---\ntitle: {}\nverified_at: {verified_at}\n",
        yaml_quoted(title)
    );
    if let Some(doc_type) = doc_type.map(str::trim).filter(|value| !value.is_empty()) {
        front.push_str(&format!("type: {}\n", yaml_quoted(doc_type)));
    }
    front.push_str("---\n\n");
    front.push_str(&format!("# {title}\n\n"));
    front
}

#[must_use]
pub fn render_collection_readme(title: &str, allow_group_chat: bool) -> String {
    let visibility = if allow_group_chat {
        String::new()
    } else {
        "visibility: private\n".to_owned()
    };
    format!(
        "---\ntitle: {}\nuploads: sources\nallow_group_chat: {}\n{visibility}---\n\n# {title}\n\n",
        yaml_quoted(title),
        allow_group_chat
    )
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

fn rewrite_frontmatter_line(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    let prefix_len = line.len().saturating_sub(trimmed.len());
    if !trimmed.starts_with("verified:") {
        return None;
    }
    let rest = trimmed.strip_prefix("verified:")?;
    let indent = line.get(..prefix_len)?;
    Some(format!("{indent}verified_at:{rest}"))
}

/// Rewrite `verified:` keys inside leading YAML frontmatter of one Markdown document.
#[must_use]
pub fn rewrite_legacy_verified_content(content: &str) -> Option<String> {
    let mut lines = content.split_inclusive('\n');
    let first = lines.next()?;
    if first.trim_end_matches(['\r', '\n']).trim() != "---" {
        return None;
    }
    let mut out = String::with_capacity(content.len() + 8);
    out.push_str(first);
    let mut in_front = true;
    let mut changed = false;
    for line in lines {
        if in_front {
            let clean = line.trim_end_matches(['\r', '\n']);
            if clean.trim() == "---" {
                in_front = false;
                out.push_str(line);
                continue;
            }
            if let Some(rewritten) = rewrite_frontmatter_line(clean) {
                let newline =
                    line.get(clean.len()..)
                        .unwrap_or(if line.ends_with('\n') { "\n" } else { "" });
                out.push_str(&rewritten);
                out.push_str(newline);
                changed = true;
                continue;
            }
        }
        out.push_str(line);
    }
    changed.then_some(out)
}

#[cfg(test)]
#[path = "knowledge_governance_tests.rs"]
mod tests;
