//! Non-blocking `VACUUM INTO ?1` backups of `runs.db` with rotation/pruning.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags, params};

pub const KEEP_BACKUPS: usize = 7;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BackupInfo {
    pub path: String,
    pub size_bytes: u64,
    pub created_at: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DbStatus {
    pub path: String,
    pub exists: bool,
    pub schema_version: i64,
    pub supported_version: i64,
    pub size_bytes: u64,
    pub wal_present: bool,
    pub backups: Vec<BackupInfo>,
}

fn epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn format_utc_compact(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    let secs = epoch.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs / 3600;
    let minute = (secs % 3600) / 60;
    let second = secs % 60;
    format!("{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}")
}

/// Convert days since Unix epoch to civil (year, month, day).
#[must_use]
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    (
        y,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

/// Format epoch seconds as RFC3339 UTC (`YYYY-MM-DDTHH:MM:SSZ`).
#[must_use]
pub fn format_rfc3339(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    let secs = epoch.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

fn set_0600(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn set_0700(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

fn list_backups_with_time(backup_dir: &Path) -> Vec<(SystemTime, BackupInfo)> {
    let mut backups = Vec::new();
    let Ok(entries) = fs::read_dir(backup_dir) else {
        return backups;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("runs-") || !name.ends_with(".db") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        let created = modified
            .duration_since(UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_secs()).unwrap_or(0))
            .unwrap_or(0);
        backups.push((
            modified,
            BackupInfo {
                path: entry.path().display().to_string(),
                size_bytes: meta.len(),
                created_at: created,
            },
        ));
    }
    backups.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.path.cmp(&b.1.path)));
    backups
}

pub fn list_backups(backup_dir: &Path) -> Vec<BackupInfo> {
    let mut with_time = list_backups_with_time(backup_dir);
    with_time.reverse();
    with_time.into_iter().map(|(_, info)| info).collect()
}

/// Create a `VACUUM INTO` snapshot using an independent read-only connection.
pub fn backup_runs_db(db_path: &Path, backup_dir: &Path) -> Result<PathBuf, String> {
    if !db_path.exists() {
        return Err("runs.db does not exist".to_owned());
    }
    fs::create_dir_all(backup_dir).map_err(|e| e.to_string())?;
    set_0700(backup_dir);
    let stamp = format_utc_compact(epoch_secs());
    let mut target = backup_dir.join(format!("runs-{stamp}.db"));
    for seq in 1..1000 {
        if !target.exists() {
            break;
        }
        target = backup_dir.join(format!("runs-{stamp}-{seq}.db"));
    }
    static BACKUP_TEMP_SEQUENCE: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(1);
    let sequence = BACKUP_TEMP_SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = backup_dir.join(format!(
        ".runs-{stamp}-{}-{sequence}.tmp",
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp);
    let tmp_str = tmp.to_string_lossy().into_owned();
    let conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| e.to_string())?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    if let Err(err) = conn.execute("VACUUM INTO ?1", params![tmp_str]) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("backup failed: {err}"));
    }
    drop(conn);
    set_0600(&tmp);
    if target.exists() {
        let _ = fs::remove_file(&target);
    }
    fs::rename(&tmp, &target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })?;
    let mut backups = list_backups_with_time(backup_dir);
    backups.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.path.cmp(&b.1.path)));
    let excess = backups.len().saturating_sub(KEEP_BACKUPS);
    for (_, old) in backups.into_iter().take(excess) {
        let _ = fs::remove_file(&old.path);
    }
    Ok(target)
}

#[must_use]
pub fn db_status(db_path: &Path, backup_dir: &Path) -> DbStatus {
    let exists = db_path.exists();
    let size_bytes = fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
    let wal_present = db_path.with_extension("db-wal").exists();
    let mut schema_version = 0i64;
    if exists
        && let Ok(conn) = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        && let Ok(v) = conn.query_row("PRAGMA user_version", [], |row| row.get(0))
    {
        schema_version = v;
    }
    DbStatus {
        path: db_path.display().to_string(),
        exists,
        schema_version,
        supported_version: crate::sqlite_migrate::CURRENT_SCHEMA_VERSION,
        size_bytes,
        wal_present,
        backups: list_backups(backup_dir),
    }
}

/// Prune rotated/old log files older than 14 days.
pub fn prune_log_dir(logs_dir: &Path) {
    let cutoff = SystemTime::now()
        .checked_sub(std::time::Duration::from_secs(14 * 86_400))
        .unwrap_or(UNIX_EPOCH);
    let Ok(entries) = fs::read_dir(logs_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file()
            && meta.modified().ok().is_some_and(|m| m < cutoff)
            && !path.ends_with("daemon.log")
        {
            let _ = fs::remove_file(path);
        }
    }
    let upstream = logs_dir.join("upstream");
    if let Ok(entries) = fs::read_dir(&upstream) {
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.modified().ok().is_some_and(|m| m < cutoff) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_rotates_and_reports_status() {
        let dir = std::env::temp_dir().join(format!("coffer-bak-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("runs.db");
        crate::sqlite::RunsDb::open(&db_path).unwrap().shutdown();
        let backup_dir = dir.join("backups");
        for _ in 0..9 {
            let _ = backup_runs_db(&db_path, &backup_dir).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let backups = list_backups(&backup_dir);
        assert!(backups.len() <= KEEP_BACKUPS);
        assert_eq!(backups.len(), KEEP_BACKUPS);
        let status = db_status(&db_path, &backup_dir);
        assert_eq!(
            status.schema_version,
            crate::sqlite_migrate::CURRENT_SCHEMA_VERSION
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
