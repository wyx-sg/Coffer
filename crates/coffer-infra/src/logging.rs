//! NDJSON daemon log rotation (non-blocking background writer) and upstream MCP stderr
//! isolation with secret masking. Backwards tail reading lives in `logging_read`.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{SystemTime, UNIX_EPOCH};

use coffer_domain::StreamMasker;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;

pub use crate::logging_read::{parse_rfc3339_to_epoch, parse_since, read_daemon_log};
use crate::paths::CofferPaths;
use crate::sqlite_backup::format_rfc3339;

pub const MAX_DAEMON_LOG_BYTES: u64 = 10 * 1024 * 1024;
pub const MAX_UPSTREAM_LOG_BYTES: u64 = 5 * 1024 * 1024;
const MAX_ROTATIONS: usize = 3;
const LOG_QUEUE_CAPACITY: usize = 4096;

static UPSTREAM_ROTATE_LOCK: Mutex<()> = Mutex::new(());

enum LogWriteMsg {
    Append { path: PathBuf, line: String },
    Flush(mpsc::Sender<()>),
}

fn log_writer_tx() -> &'static mpsc::SyncSender<LogWriteMsg> {
    static TX: OnceLock<mpsc::SyncSender<LogWriteMsg>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<LogWriteMsg>(LOG_QUEUE_CAPACITY);
        let _ = std::thread::Builder::new()
            .name("coffer-log-writer".to_owned())
            .spawn(move || {
                while let Ok(msg) = rx.recv() {
                    match msg {
                        LogWriteMsg::Append { path, line } => {
                            write_daemon_line_sync(&path, &line);
                        }
                        LogWriteMsg::Flush(ack) => {
                            let _ = ack.send(());
                        }
                    }
                }
            });
        tx
    })
}

fn write_daemon_line_sync(log_path: &Path, line: &str) {
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    rotate_unlocked(log_path, MAX_DAEMON_LOG_BYTES, MAX_ROTATIONS);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(file, "{line}");
        set_0600(log_path);
    }
}

/// Wait until all previously queued daemon log writes have hit disk.
pub fn flush_daemon_logs() {
    let (tx, rx) = mpsc::channel();
    if log_writer_tx().send(LogWriteMsg::Flush(tx)).is_ok() {
        let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn sanitize_component(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "server".to_owned()
    } else {
        clean
    }
}

#[must_use]
pub fn daemon_log_path(paths: &CofferPaths) -> PathBuf {
    paths.home().join("logs").join("daemon.log")
}

#[must_use]
pub fn upstream_log_path(paths: &CofferPaths, server: &str) -> PathBuf {
    paths
        .home()
        .join("logs")
        .join("upstream")
        .join(format!("{}.log", sanitize_component(server)))
}

fn rotate_if_needed(base: &Path, max_bytes: u64, rotations: usize) {
    let _guard = UPSTREAM_ROTATE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    rotate_unlocked(base, max_bytes, rotations);
}

fn rotate_unlocked(base: &Path, max_bytes: u64, rotations: usize) {
    let Ok(meta) = fs::metadata(base) else {
        return;
    };
    if meta.len() < max_bytes {
        return;
    }
    for i in (1..=rotations).rev() {
        let from = if i == 1 {
            base.to_path_buf()
        } else {
            PathBuf::from(format!("{}.{}", base.display(), i - 1))
        };
        let to = PathBuf::from(format!("{}.{}", base.display(), i));
        if from.exists() {
            let _ = fs::rename(from, to);
        }
    }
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

/// Queue one NDJSON record for `logs/daemon.log` without blocking hot request paths.
pub fn append_daemon_log(
    paths: &CofferPaths,
    level: &str,
    target: &str,
    msg: &str,
    fields: Value,
    trace_id: &str,
) {
    let log_path = daemon_log_path(paths);
    let now = now_secs();
    let line = json!({
        "ts": format_rfc3339(now),
        "level": level,
        "trace_id": trace_id,
        "target": target,
        "msg": msg,
        "fields": fields,
    })
    .to_string();
    let _ = log_writer_tx().try_send(LogWriteMsg::Append {
        path: log_path,
        line,
    });
}

pub fn append_debug_line(paths: &CofferPaths, target: &str, msg: &str, trace_id: &str) {
    append_daemon_log(paths, "INFO", target, msg, json!({}), trace_id);
}

/// Pump upstream MCP stderr into an isolated, secret-masked, size-rotated log file.
pub async fn pump_upstream_stderr<R: AsyncReadExt + Unpin>(
    mut reader: R,
    log_path: PathBuf,
    patterns: Vec<Vec<u8>>,
) {
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    rotate_if_needed(&log_path, MAX_UPSTREAM_LOG_BYTES, 1);
    let mut masker = StreamMasker::new(&patterns);
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let chunk = buf.get(..n).unwrap_or_default();
                let masked = masker.feed(chunk);
                if !masked.is_empty() && write_append_checked(&log_path, &masked).is_err() {
                    return;
                }
            }
        }
    }
    let tail = masker.flush();
    if !tail.is_empty() {
        let _ = write_append_checked(&log_path, &tail);
    }
}

fn write_append(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(data)?;
    set_0600(path);
    Ok(())
}

fn write_append_checked(path: &Path, data: &[u8]) -> std::io::Result<()> {
    rotate_if_needed(path, MAX_UPSTREAM_LOG_BYTES, 1);
    write_append(path, data)
}

/// Synchronous variant used by stdio MCP processes (blocking reader).
pub fn pump_upstream_stderr_blocking<R: Read>(
    mut reader: R,
    log_path: &Path,
    patterns: Vec<Vec<u8>>,
) {
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    rotate_if_needed(log_path, MAX_UPSTREAM_LOG_BYTES, 1);
    let mut masker = StreamMasker::new(&patterns);
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let chunk = buf.get(..n).unwrap_or_default();
                let masked = masker.feed(chunk);
                if !masked.is_empty() && write_append_checked(log_path, &masked).is_err() {
                    return;
                }
            }
        }
    }
    let tail = masker.flush();
    if !tail.is_empty() {
        let _ = write_append_checked(log_path, &tail);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_relative_and_rfc3339_since_and_filters_logs() {
        let now = 1_800_000_000;
        assert_eq!(parse_since("15m", now).unwrap(), now - 900);
        assert_eq!(parse_since("2h", now).unwrap(), now - 7200);
        assert!(parse_since("2026-12-17T10:00:00Z", now).is_ok());
        assert!(parse_since("bogus", now).is_err());
        let base = std::env::temp_dir().join(format!("coffer-log-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let paths = CofferPaths::new(base.clone());
        append_daemon_log(&paths, "INFO", "http", "hello", json!({"a":1}), "trace-1");
        append_daemon_log(&paths, "ERROR", "http", "boom", json!({}), "trace-2");
        let all = read_daemon_log(&paths, None, None, 10, None);
        assert_eq!(all.lines.len(), 2);
        assert_eq!(all.lines[0].msg, "boom");
        let filtered = read_daemon_log(&paths, Some("error"), Some("trace-2"), 10, None);
        assert_eq!(filtered.lines.len(), 1);
        assert_eq!(filtered.lines[0].msg, "boom");
        let _ = fs::remove_dir_all(&base);
    }
}
