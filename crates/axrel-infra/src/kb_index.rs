//! SQLite-backed incremental knowledge index (`local/kb-index.db`) + four-signal search.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use axrel_domain::kb_links::{extract_links, normalize_kb_key, resolve_markdown_target};
use rusqlite::{Connection, params};

use crate::kb_store::{list_collections, parse_page};

const SCHEMA: &str = "
PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS kb_docs(
  path TEXT PRIMARY KEY,
  collection TEXT NOT NULL,
  title TEXT NOT NULL,
  summary TEXT NOT NULL,
  aliases_json TEXT NOT NULL DEFAULT '[]',
  headings_json TEXT NOT NULL DEFAULT '[]',
  body TEXT NOT NULL,
  verified_at TEXT,
  description TEXT,
  doc_type TEXT,
  malformed INTEGER NOT NULL DEFAULT 0,
  mtime_ns INTEGER NOT NULL,
  size_bytes INTEGER NOT NULL,
  is_source INTEGER NOT NULL DEFAULT 0,
  out_links_json TEXT NOT NULL DEFAULT '[]'
);
CREATE TABLE IF NOT EXISTS kb_links(
  from_path TEXT NOT NULL,
  to_path TEXT NOT NULL,
  kind TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_kb_links_from ON kb_links(from_path);
CREATE INDEX IF NOT EXISTS idx_kb_links_to ON kb_links(to_path);
";

pub struct KbIndex {
    pub(crate) db_path: PathBuf,
    pub(crate) conn: Mutex<Connection>,
}

struct DiskFile {
    abs: PathBuf,
    rel: String,
    mtime_ns: i64,
    size_bytes: i64,
}

fn collect_md_files(root: &Path, dir: &Path, out: &mut Vec<DiskFile>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| e.to_string())?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        if file_type.is_dir() {
            collect_md_files(root, &path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            let mut parts = rel.split('/');
            let _collection = parts.next().unwrap_or("");
            let rest = parts.collect::<Vec<_>>().join("/");
            if rest == "README.md" {
                continue;
            }
            let meta = entry.metadata().map_err(|e| e.to_string())?;
            let modified = meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                .map(|d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
                .unwrap_or(0);
            out.push(DiskFile {
                abs: path,
                rel,
                mtime_ns: modified,
                size_bytes: i64::try_from(meta.len()).unwrap_or(i64::MAX),
            });
        }
    }
    Ok(())
}

impl KbIndex {
    pub fn open(local_dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(local_dir).map_err(|e| e.to_string())?;
        let path = local_dir.join("kb-index.db");
        let conn = Self::open_conn(&path)?;
        Ok(Self {
            db_path: path,
            conn: Mutex::new(conn),
        })
    }

    fn open_conn(path: &Path) -> Result<Connection, String> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| e.to_string())?;
        conn.execute_batch("PRAGMA synchronous=NORMAL;")
            .map_err(|e| e.to_string())?;
        conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
        Self::ensure_columns(&conn)?;
        Ok(conn)
    }

    fn ensure_columns(conn: &Connection) -> Result<(), String> {
        let mut stmt = conn
            .prepare("PRAGMA table_info(kb_docs)")
            .map_err(|e| e.to_string())?;
        let columns: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect();
        for (name, ddl) in [
            (
                "description",
                "ALTER TABLE kb_docs ADD COLUMN description TEXT",
            ),
            ("doc_type", "ALTER TABLE kb_docs ADD COLUMN doc_type TEXT"),
            (
                "malformed",
                "ALTER TABLE kb_docs ADD COLUMN malformed INTEGER NOT NULL DEFAULT 0",
            ),
        ] {
            if !columns.iter().any(|c| c == name) {
                conn.execute(ddl, []).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    pub(crate) fn lock_conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>, String> {
        let mut guard = self
            .conn
            .lock()
            .map_err(|_| "kb index lock poisoned".to_owned())?;
        if !self.db_path.exists() {
            let wal = self.db_path.with_extension("db-wal");
            let shm = self.db_path.with_extension("db-shm");
            let _ = fs::remove_file(wal);
            let _ = fs::remove_file(shm);
            *guard = Self::open_conn(&self.db_path)?;
        }
        Ok(guard)
    }

    pub fn sync(&self, knowledge_dir: &Path) -> Result<usize, String> {
        let collections = list_collections(knowledge_dir);
        let uploads_map: HashMap<String, String> = collections
            .iter()
            .map(|c| (c.name.clone(), c.config.uploads.clone()))
            .collect();
        let mut files = Vec::new();
        if knowledge_dir.exists() {
            collect_md_files(knowledge_dir, knowledge_dir, &mut files)?;
        }
        let mut file_map: BTreeMap<String, DiskFile> = BTreeMap::new();
        for file in files {
            file_map.insert(file.rel.clone(), file);
        }
        let conn = self.lock_conn()?;
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let existing: HashMap<String, (i64, i64)> = {
            let mut stmt = tx
                .prepare("SELECT path, mtime_ns, size_bytes FROM kb_docs")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        (row.get::<_, i64>(1)?, row.get::<_, i64>(2)?),
                    ))
                })
                .map_err(|e| e.to_string())?;
            let mut map = HashMap::new();
            for row in rows {
                let (path, meta) = row.map_err(|e| e.to_string())?;
                map.insert(path, meta);
            }
            map
        };
        let mut updated = 0usize;
        for path in existing.keys() {
            if !file_map.contains_key(path) {
                tx.execute("DELETE FROM kb_docs WHERE path = ?1", params![path])
                    .map_err(|e| e.to_string())?;
                updated += 1;
            }
        }
        for (rel, file) in &file_map {
            if existing
                .get(rel)
                .is_some_and(|(m, s)| *m == file.mtime_ns && *s == file.size_bytes)
            {
                continue;
            }
            let Some(first) = rel.split('/').next() else {
                continue;
            };
            let collection = first.to_owned();
            let Some(mut page) = parse_page(knowledge_dir, &collection, &file.abs) else {
                continue;
            };
            let uploads = uploads_map.get(&collection).cloned().unwrap_or_default();
            if let Some(rest) = rel.strip_prefix(&format!("{collection}/")) {
                let upload_prefix = if uploads.is_empty() {
                    String::new()
                } else {
                    format!("{uploads}/")
                };
                page.is_source = !upload_prefix.is_empty() && rest.starts_with(&upload_prefix);
            }
            let aliases_json =
                serde_json::to_string(&page.aliases).unwrap_or_else(|_| "[]".to_owned());
            let headings_json =
                serde_json::to_string(&page.headings).unwrap_or_else(|_| "[]".to_owned());
            tx.execute(
                "INSERT INTO kb_docs
                 (path, collection, title, summary, aliases_json, headings_json, body, verified_at,
                  description, doc_type, malformed, mtime_ns, size_bytes, is_source, out_links_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, '[]')
                 ON CONFLICT(path) DO UPDATE SET
                   collection=excluded.collection, title=excluded.title, summary=excluded.summary,
                   aliases_json=excluded.aliases_json, headings_json=excluded.headings_json,
                   body=excluded.body, verified_at=excluded.verified_at,
                   description=excluded.description, doc_type=excluded.doc_type,
                   malformed=excluded.malformed,
                   mtime_ns=excluded.mtime_ns, size_bytes=excluded.size_bytes, is_source=excluded.is_source",
                params![
                    rel,
                    collection,
                    page.title,
                    page.summary,
                    aliases_json,
                    headings_json,
                    page.body,
                    page.verified_at,
                    page.description,
                    page.doc_type,
                    i64::from(page.malformed),
                    file.mtime_ns,
                    file.size_bytes,
                    i64::from(page.is_source),
                ],
            )
            .map_err(|e| e.to_string())?;
            updated += 1;
        }
        if updated > 0 {
            Self::rebuild_links(&tx)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(updated)
    }

    fn rebuild_links(conn: &Connection) -> Result<(), String> {
        let mut docs = Vec::new();
        {
            let mut stmt = conn
                .prepare("SELECT path, collection, aliases_json, body FROM kb_docs ORDER BY path")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            for row in rows {
                docs.push(row.map_err(|e| e.to_string())?);
            }
        }
        let mut entries: HashMap<(String, String), Vec<String>> = HashMap::new();
        for (path, collection, aliases_json, _) in &docs {
            let stem = Path::new(path)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(normalize_kb_key)
                .unwrap_or_default();
            entries
                .entry((collection.clone(), stem))
                .or_default()
                .push(path.clone());
            let aliases: Vec<String> = serde_json::from_str(aliases_json).unwrap_or_default();
            for alias in aliases {
                let key = normalize_kb_key(&alias);
                let key = (collection.clone(), key);
                let bucket = entries.entry(key).or_default();
                if !bucket.iter().any(|existing| existing == path) {
                    bucket.push(path.clone());
                }
            }
        }
        conn.execute("DELETE FROM kb_links", [])
            .map_err(|e| e.to_string())?;
        for (path, collection, _, body) in &docs {
            let links = extract_links(body);
            let mut resolved: BTreeSet<String> = BTreeSet::new();
            for wiki in links.wiki {
                let key = normalize_kb_key(&wiki.target);
                let (col_filter, key) = match key.split_once('/') {
                    Some((col, rest)) => (Some(col.to_owned()), rest.to_owned()),
                    None => (Some(collection.clone()), key),
                };
                if let Some(targets) = entries.get(&(col_filter.unwrap_or_default(), key))
                    && targets.len() == 1
                    && let Some(target) = targets.first()
                {
                    resolved.insert(target.clone());
                }
            }
            for link in links.markdown {
                if let Ok(target) = resolve_markdown_target(path, collection, &link.target) {
                    resolved.insert(target);
                }
            }
            let out: Vec<String> = resolved.iter().filter(|t| *t != path).cloned().collect();
            let out_json = serde_json::to_string(&out).unwrap_or_else(|_| "[]".to_owned());
            conn.execute(
                "UPDATE kb_docs SET out_links_json = ?1 WHERE path = ?2",
                params![out_json, path],
            )
            .map_err(|e| e.to_string())?;
            for target in out {
                conn.execute(
                    "INSERT INTO kb_links(from_path, to_path, kind) VALUES (?1, ?2, 'link')",
                    params![path, target],
                )
                .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "kb_index_tests.rs"]
mod tests;
