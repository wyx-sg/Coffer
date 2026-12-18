//! Idempotent rewrite of legacy `verified:` frontmatter keys to `verified_at:`.

use std::fs;
use std::path::Path;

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

fn rewrite_file(path: &Path) -> Result<bool, String> {
    let Ok(content) = fs::read_to_string(path) else {
        return Ok(false);
    };
    let Some(updated) = rewrite_legacy_verified_content(&content) else {
        return Ok(false);
    };
    fs::write(path, updated).map_err(|e| e.to_string())?;
    Ok(true)
}

fn visit(dir: &Path, changed: &mut usize) -> Result<(), String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            visit(&path, changed)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") && rewrite_file(&path)? {
            *changed += 1;
        }
    }
    Ok(())
}

/// Rewrite all legacy `verified:` fields under a knowledge directory.
pub fn rewrite_legacy_verified_dir(knowledge_dir: &Path) -> Result<usize, String> {
    let mut changed = 0usize;
    visit(knowledge_dir, &mut changed)?;
    Ok(changed)
}
