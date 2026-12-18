//! NDJSON daemon log rotation, upstream MCP stderr isolation with secret masking,
//! `--since` parsing and read helpers.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use coffer_domain::{StreamMasker, trace::sanitize_trace_id};
use coffer_ipc::{DaemonLogLine, DaemonLogResponse};
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;

use crate::paths::CofferPaths;
use crate::sqlite_backup::format_rfc3339;

pub const MAX_DAEMON_LOG_BYTES: u64 = 10 * 1024 * 1024;
pub const MAX_UPSTREAM_LOG_BYTES: u64 = 5 * 1024 * 1024;
const MAX_ROTATIONS: usize = 3;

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

/// Append one NDJSON record to `logs/daemon.log` with 10MB rotation.
pub fn append_daemon_log(
    paths: &CofferPaths,
    level: &str,
    target: &str,
    msg: &str,
    fields: Value,
    trace_id: &str,
) {
    let log_path = daemon_log_path(paths);
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    rotate_if_needed(&log_path, MAX_DAEMON_LOG_BYTES, MAX_ROTATIONS);
    let now = now_secs();
    let line = json!({
        "ts": format_rfc3339(now),
        "level": level,
        "trace_id": trace_id,
        "target": target,
        "msg": msg,
        "fields": fields,
    });
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&log_path) {
        let _ = writeln!(file, "{line}");
        set_0600(&log_path);
    }
}

pub fn append_debug_line(paths: &CofferPaths, target: &str, msg: &str, trace_id: &str) {
    append_daemon_log(paths, "INFO", target, msg, json!({}), trace_id);
}

/// Parse relative (`15m`, `2h`, `7d`) or RFC3339 timestamps into Unix seconds.
pub fn parse_since(raw: &str, now: i64) -> Result<i64, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty since value".to_owned());
    }
    let bytes = trimmed.as_bytes();
    if let Some(unit) = trimmed.chars().last()
        && matches!(unit, 's' | 'm' | 'h' | 'd')
        && bytes.len() > 1
    {
        let number: i64 = trimmed
            .get(..trimmed.len() - 1)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| format!("invalid relative since: {raw}"))?;
        let factor: i64 = match unit {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            'd' => 86_400,
            _ => 1,
        };
        let seconds = number.saturating_mul(factor);
        return Ok(now.saturating_sub(seconds.max(0)));
    }
    parse_rfc3339_to_epoch(trimmed).ok_or_else(|| format!("invalid since timestamp: {raw}"))
}

#[must_use]
pub fn parse_rfc3339_to_epoch(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    let (body, offset_secs) = if let Some(stripped) = trimmed.strip_suffix('Z') {
        (stripped, 0_i64)
    } else if let Some(stripped) = trimmed.strip_suffix('z') {
        (stripped, 0_i64)
    } else {
        let mut split_at = None;
        for (idx, ch) in trimmed.char_indices().rev() {
            if ch == '+' || ch == '-' {
                split_at = Some(idx);
                break;
            }
        }
        let Some(idx) = split_at else {
            return parse_rfc3339_parts(trimmed);
        };
        let zone = trimmed.get(idx..)?;
        let sign = if zone.starts_with('-') { -1_i64 } else { 1_i64 };
        let zone = zone.get(1..)?;
        let (hours, minutes) = zone.split_once(':')?;
        let hours: i64 = hours.parse().ok()?;
        let minutes: i64 = minutes.parse().ok()?;
        if hours > 23 || minutes > 59 {
            return None;
        }
        (trimmed.get(..idx)?, sign * (hours * 3600 + minutes * 60))
    };
    let local = parse_rfc3339_parts(body)?;
    Some(local.saturating_sub(offset_secs))
}

fn parse_rfc3339_parts(trimmed: &str) -> Option<i64> {
    let (date, time) = trimmed
        .split_once('T')
        .or_else(|| trimmed.split_once(' '))?;
    let date_parts: Vec<&str> = date.split('-').collect();
    let time_parts: Vec<&str> = time.split(':').collect();
    let year: i64 = date_parts.first()?.parse().ok()?;
    let month: i64 = date_parts.get(1)?.parse().ok()?;
    let day: i64 = date_parts.get(2)?.parse().ok()?;
    let hour: i64 = time_parts.first()?.parse().ok()?;
    let minute: i64 = time_parts.get(1)?.parse().ok()?;
    let second: i64 = time_parts.get(2)?.split('.').next()?.parse().ok()?;
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

/// Read, filter and limit daemon NDJSON log lines.
#[must_use]
pub fn read_daemon_log(
    paths: &CofferPaths,
    level: Option<&str>,
    trace: Option<&str>,
    limit: usize,
    since: Option<i64>,
) -> DaemonLogResponse {
    let path = daemon_log_path(paths);
    let Ok(content) = fs::read_to_string(&path) else {
        return DaemonLogResponse { lines: Vec::new() };
    };
    let mut lines: Vec<DaemonLogLine> = Vec::new();
    for raw in content.lines() {
        let Ok(value) = serde_json::from_str::<Value>(raw) else {
            continue;
        };
        let parsed: DaemonLogLine = match serde_json::from_value(value) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if let Some(wanted) = level
            && !parsed.level.eq_ignore_ascii_case(wanted)
        {
            continue;
        }
        if let Some(trace_id) = trace {
            let clean = sanitize_trace_id(Some(trace_id), 0);
            if clean != "0000000000000000" && parsed.trace_id != clean {
                continue;
            }
        }
        if let Some(since_ts) = since
            && parse_rfc3339_to_epoch(&parsed.ts).is_some_and(|ts| ts < since_ts)
        {
            continue;
        }
        lines.push(parsed);
    }
    lines.reverse();
    lines.truncate(limit.max(1));
    DaemonLogResponse { lines }
}

fn mask_complete_line(patterns: &[Vec<u8>], line: &[u8]) -> Vec<u8> {
    let mut masker = StreamMasker::new(patterns);
    let mut out = masker.feed(line);
    out.extend(masker.flush());
    out
}

fn drain_complete_lines(
    pending: &mut Vec<u8>,
    patterns: &[Vec<u8>],
    log_path: &Path,
    force: bool,
) -> bool {
    loop {
        let newline = pending.iter().position(|b| *b == b'\n');
        let take = match newline {
            Some(idx) => idx + 1,
            None if force && !pending.is_empty() => pending.len(),
            None if pending.len() >= 64 * 1024 => pending.len(),
            None => return true,
        };
        let line: Vec<u8> = pending.drain(..take).collect();
        let masked = mask_complete_line(patterns, &line);
        if !masked.is_empty() && write_append_checked(log_path, &masked).is_err() {
            return false;
        }
        if newline.is_none() {
            return true;
        }
    }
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
    let mut pending: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if let Some(chunk) = buf.get(..n) {
                    pending.extend_from_slice(chunk);
                }
                if !drain_complete_lines(&mut pending, &patterns, &log_path, false) {
                    return;
                }
            }
        }
    }
    let _ = drain_complete_lines(&mut pending, &patterns, &log_path, true);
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
    let mut pending: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if let Some(chunk) = buf.get(..n) {
                    pending.extend_from_slice(chunk);
                }
                if !drain_complete_lines(&mut pending, &patterns, log_path, false) {
                    return;
                }
            }
        }
    }
    let _ = drain_complete_lines(&mut pending, &patterns, log_path, true);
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
        let filtered = read_daemon_log(&paths, Some("error"), Some("trace-2"), 10, None);
        assert_eq!(filtered.lines.len(), 1);
        assert_eq!(filtered.lines[0].msg, "boom");
        let _ = fs::remove_dir_all(&base);
    }
}
