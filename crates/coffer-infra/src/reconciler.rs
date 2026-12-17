//! Vault skill/knowledge listing helpers (agent orchestration lives in `agent_sync`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use coffer_ipc::KnowledgeDocItem;

use crate::paths::CofferPaths;

/// List skill directory names under `vault/skills/`.
pub fn list_skills(skills_dir: &Path) -> io::Result<Vec<String>> {
    if !skills_dir.exists() {
        return Ok(Vec::new());
    }
    let mut skills = Vec::new();
    for entry in fs::read_dir(skills_dir)? {
        let entry = entry?;
        if entry.path().is_dir()
            && let Some(name) = entry.file_name().to_str()
            && !name.starts_with('.')
        {
            skills.push(name.to_owned());
        }
    }
    skills.sort();
    Ok(skills)
}

/// List pure Markdown docs under `vault/knowledge/` (extracting the first `# Heading` or filename).
pub fn list_knowledge_docs(knowledge_dir: &Path) -> io::Result<Vec<KnowledgeDocItem>> {
    if !knowledge_dir.exists() {
        return Ok(Vec::new());
    }
    let mut docs = Vec::new();
    collect_markdown_recursive(knowledge_dir, knowledge_dir, &mut docs)?;
    docs.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(docs)
}

fn collect_markdown_recursive(
    root: &Path,
    dir: &Path,
    out: &mut Vec<KnowledgeDocItem>,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_markdown_recursive(root, &path, out)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("md") {
            if name == "README.md" {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            let title = extract_title(&path).unwrap_or_else(|| rel.clone());
            out.push(KnowledgeDocItem { path: rel, title });
        }
    }
    Ok(())
}

fn extract_title(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("# ") {
            let clean = heading.trim();
            if !clean.is_empty() {
                return Some(clean.to_owned());
            }
        }
    }
    None
}

/// Generate `vault/skills/coffer-guide/SKILL.md` (deterministic; bytes only).
pub fn write_coffer_guide(
    skills_dir: &Path,
    knowledge_dir: &Path,
    vault_display: &str,
) -> io::Result<(usize, bool)> {
    crate::coffer_guide::write_coffer_guide(skills_dir, knowledge_dir, vault_display)
}

/// Resolve the OS user home directory for agent skill discovery.
#[must_use]
pub fn user_home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Display path for the vault root (used in generated guide guidance).
#[must_use]
pub fn vault_display(paths: &CofferPaths) -> String {
    paths.vault_dir().display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_skills_and_knowledge_docs() {
        let base = std::env::temp_dir().join(format!("coffer-rec-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let skills = base.join("vault/skills");
        let kb = base.join("vault/knowledge");
        fs::create_dir_all(skills.join("demo")).unwrap();
        fs::create_dir_all(kb.join("col")).unwrap();
        fs::write(kb.join("col/deploy.md"), "# Production Deploy Checklist\n").unwrap();
        assert_eq!(list_skills(&skills).unwrap(), vec!["demo"]);
        let docs = list_knowledge_docs(&kb).unwrap();
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].title, "Production Deploy Checklist");
        let _ = fs::remove_dir_all(&base);
    }
}
