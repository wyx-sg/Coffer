//! Read-only detection of a v1 Coffer home so the v2 daemon never mutates it.

use std::fs;

use rusqlite::{Connection, OpenFlags};

use crate::paths::CofferPaths;

/// Return a human-readable marker when `paths` still holds a v1 layout.
#[must_use]
pub fn detect_v1_layout(paths: &CofferPaths) -> Option<String> {
    let manifest_path = paths.vault_dir().join("manifest.json");
    if let Ok(raw) = fs::read_to_string(&manifest_path) {
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw) {
            let schema = parsed
                .get("schema_version")
                .and_then(serde_json::Value::as_u64);
            if schema.is_some_and(|version| version <= 3) {
                return Some(format!(
                    "vault manifest {} has schema_version {}",
                    manifest_path.display(),
                    schema.unwrap_or_default()
                ));
            }
        } else if raw.contains("schema_version") {
            return Some(format!(
                "vault manifest {} is not v2 format",
                manifest_path.display()
            ));
        }
    }
    let db_path = paths.runs_db();
    if db_path.is_file() {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = match Connection::open_with_flags(&db_path, flags) {
            Ok(conn) => conn,
            Err(err) => {
                eprintln!(
                    "v1_layout: could not inspect existing runs.db {}: {err}",
                    db_path.display()
                );
                return Some(format!(
                    "runs.db {} exists but could not be inspected for a v1 alembic_version table: {err}",
                    db_path.display()
                ));
            }
        };
        match conn.prepare(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'alembic_version' LIMIT 1",
        ) {
            Ok(mut stmt) => match stmt.exists([]) {
                Ok(true) => {
                    return Some(format!(
                        "runs.db {} contains a v1 alembic_version table",
                        db_path.display()
                    ));
                }
                Ok(false) => {}
                Err(err) => {
                    eprintln!(
                        "v1_layout: could not query sqlite_master in {}: {err}",
                        db_path.display()
                    );
                    return Some(format!(
                        "runs.db {} could not be inspected for a v1 alembic_version table: {err}",
                        db_path.display()
                    ));
                }
            },
            Err(err) => {
                eprintln!(
                    "v1_layout: could not prepare sqlite_master query on {}: {err}",
                    db_path.display()
                );
                return Some(format!(
                    "runs.db {} could not be inspected for a v1 alembic_version table: {err}",
                    db_path.display()
                ));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_paths(label: &str) -> CofferPaths {
        let base = std::env::temp_dir().join(format!(
            "coffer-v1-layout-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        CofferPaths::new(base)
    }

    #[test]
    fn detects_manifest_and_alembic_markers() {
        let paths = temp_paths("manifest");
        fs::create_dir_all(paths.vault_dir()).unwrap();
        fs::write(
            paths.vault_dir().join("manifest.json"),
            r#"{"schema_version": 3}"#,
        )
        .unwrap();
        assert!(detect_v1_layout(&paths).is_some());
        let _ = fs::remove_dir_all(paths.home());

        let db_paths = temp_paths("db");
        fs::create_dir_all(db_paths.home()).unwrap();
        let conn = Connection::open(db_paths.runs_db()).unwrap();
        conn.execute_batch("CREATE TABLE alembic_version (version_num TEXT);")
            .unwrap();
        drop(conn);
        assert!(detect_v1_layout(&db_paths).is_some());
        let _ = fs::remove_dir_all(db_paths.home());

        let fresh = temp_paths("fresh");
        assert!(detect_v1_layout(&fresh).is_none());
    }
}
