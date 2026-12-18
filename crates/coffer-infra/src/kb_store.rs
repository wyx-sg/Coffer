//! Knowledge collection discovery, Markdown page parsing and `kb lint` executor.

use std::fs;
use std::path::{Path, PathBuf};

use coffer_domain::kb_frontmatter::{KbCollectionConfig, parse_collection_config, parse_kb_page};
use coffer_domain::kb_search::{derive_summary, extract_headings};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone)]
pub struct KbCollection {
    pub name: String,
    pub dir: PathBuf,
    pub config: KbCollectionConfig,
    pub readme_exists: bool,
}

#[derive(Debug, Clone)]
pub struct KbPageInfo {
    pub rel_path: String,
    pub collection: String,
    pub title: String,
    pub description: Option<String>,
    pub summary: String,
    pub doc_type: Option<String>,
    pub aliases: Vec<String>,
    pub headings: Vec<String>,
    pub body: String,
    pub body_line_offset: usize,
    pub verified_at: Option<String>,
    pub malformed: bool,
    pub parse_error: Option<String>,
    pub is_source: bool,
    pub mtime: i64,
    pub size: i64,
}

pub fn list_collections(knowledge_dir: &Path) -> Vec<KbCollection> {
    let mut collections = Vec::new();
    let Ok(entries) = fs::read_dir(knowledge_dir) else {
        return collections;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let dir = entry.path();
        let readme = dir.join("README.md");
        let readme_exists = readme.is_file();
        let config = fs::read_to_string(&readme)
            .map(|content| parse_collection_config(&content))
            .unwrap_or_default();
        collections.push(KbCollection {
            name,
            dir,
            config,
            readme_exists,
        });
    }
    collections.sort_by(|a, b| a.name.cmp(&b.name));
    collections
}

/// Collect Markdown page files excluding `README.md` and the collection's uploads dir.
pub fn collect_collection_pages(col: &KbCollection) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let uploads = col.config.uploads.trim_matches('/').to_owned();
    collect_pages_recursive(&col.dir, &uploads, true, &mut files);
    files.sort();
    files
}

fn collect_pages_recursive(dir: &Path, uploads: &str, is_root: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            if is_root && !uploads.is_empty() && name == uploads {
                continue;
            }
            collect_pages_recursive(&path, uploads, false, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            if is_root && name == "README.md" {
                continue;
            }
            out.push(path);
        }
    }
}

/// Collect Markdown files under the collection's uploads/sources directory.
pub fn collect_source_pages(col: &KbCollection) -> Vec<PathBuf> {
    let uploads = col.config.uploads.trim_matches('/').to_owned();
    if uploads.is_empty() {
        return Vec::new();
    }
    let root = col.dir.join(&uploads);
    let mut files = Vec::new();
    collect_md_recursive(&root, &mut files);
    files.sort();
    files
}

fn collect_md_recursive(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            collect_md_recursive(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            out.push(path);
        }
    }
}

pub fn parse_page(knowledge_dir: &Path, collection: &str, file: &Path) -> Option<KbPageInfo> {
    let content = fs::read_to_string(file).ok()?;
    let meta = parse_kb_page(&content);
    let rel = file
        .strip_prefix(knowledge_dir)
        .ok()?
        .to_string_lossy()
        .replace('\\', "/");
    let (front, body) = match coffer_domain::mini_yaml::split_frontmatter(&content) {
        Ok(Some(pair)) => pair,
        _ => ("", content.as_str()),
    };
    let _ = front;
    let body_start = content.len().saturating_sub(body.len());
    let body_line_offset = content
        .get(..body_start)
        .map(|prefix| prefix.bytes().filter(|b| *b == b'\n').count())
        .unwrap_or(0);
    let title = meta
        .title
        .clone()
        .or_else(|| {
            body.lines().map(str::trim).find_map(|l| {
                l.strip_prefix("# ")
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned)
            })
        })
        .unwrap_or_else(|| {
            file.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_owned()
        });
    let summary = derive_summary(meta.description.as_deref(), body);
    let headings = extract_headings(body);
    let (mtime, size) = std::fs::metadata(file)
        .map(|m| {
            let modified = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
                .unwrap_or(0);
            (modified, i64::try_from(m.len()).unwrap_or(i64::MAX))
        })
        .unwrap_or((0, 0));
    let is_source = rel
        .strip_prefix(&format!("{collection}/"))
        .is_some_and(|rest| rest.starts_with("sources/"));
    Some(KbPageInfo {
        rel_path: rel,
        collection: collection.to_owned(),
        title,
        description: meta.description,
        summary,
        doc_type: meta.doc_type,
        aliases: meta.aliases,
        headings,
        body: body.to_owned(),
        body_line_offset,
        verified_at: meta.verified_at,
        malformed: meta.malformed,
        parse_error: meta.parse_error,
        is_source,
        mtime,
        size,
    })
}

pub use crate::kb_lint::lint_knowledge;
