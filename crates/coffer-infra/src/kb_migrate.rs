//! Idempotent rewrite of legacy `verified:` frontmatter keys to `verified_at:`.

use std::fs;
use std::path::Path;

use coffer_app::knowledge_governance::rewrite_legacy_verified_content;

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
