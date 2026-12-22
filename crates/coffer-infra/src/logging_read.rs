//! Backwards chunked daemon log reader and `--since` timestamp parser.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use coffer_domain::trace::sanitize_trace_id;
use coffer_ipc::{DaemonLogLine, DaemonLogResponse};

use crate::logging::{daemon_log_path, flush_daemon_logs};
use crate::paths::CofferPaths;

const TAIL_READ_CHUNK_BYTES: usize = 64 * 1024;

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

fn parse_matching_line(
    raw: &[u8],
    level: Option<&str>,
    clean_trace: Option<&str>,
    since: Option<i64>,
) -> Option<DaemonLogLine> {
    let text = std::str::from_utf8(raw).ok()?.trim();
    if text.is_empty() {
        return None;
    }
    let parsed: DaemonLogLine = serde_json::from_str(text).ok()?;
    if let Some(wanted) = level
        && !parsed.level.eq_ignore_ascii_case(wanted)
    {
        return None;
    }
    if let Some(trace_id) = clean_trace
        && parsed.trace_id != trace_id
    {
        return None;
    }
    if let Some(since_ts) = since
        && parse_rfc3339_to_epoch(&parsed.ts).is_some_and(|ts| ts < since_ts)
    {
        return None;
    }
    Some(parsed)
}

/// Read, filter and limit daemon NDJSON log lines by scanning backwards from EOF in chunks.
#[must_use]
pub fn read_daemon_log(
    paths: &CofferPaths,
    level: Option<&str>,
    trace: Option<&str>,
    limit: usize,
    since: Option<i64>,
) -> DaemonLogResponse {
    flush_daemon_logs();
    let max_lines = limit.max(1);
    let clean_trace = trace
        .map(|t| sanitize_trace_id(Some(t), 0))
        .filter(|clean| clean != "0000000000000000");
    let path = daemon_log_path(paths);
    let Ok(mut file) = File::open(&path) else {
        return DaemonLogResponse { lines: Vec::new() };
    };
    let Ok(mut pos) = file.seek(SeekFrom::End(0)) else {
        return DaemonLogResponse { lines: Vec::new() };
    };
    let mut lines: Vec<DaemonLogLine> = Vec::new();
    let mut carry: Vec<u8> = Vec::new();
    while pos > 0 && lines.len() < max_lines {
        let read_len = usize::try_from(pos.min(TAIL_READ_CHUNK_BYTES as u64)).unwrap_or(0);
        pos = pos.saturating_sub(read_len as u64);
        if file.seek(SeekFrom::Start(pos)).is_err() {
            break;
        }
        let mut chunk = vec![0u8; read_len];
        if file.read_exact(&mut chunk).is_err() {
            break;
        }
        chunk.extend_from_slice(&carry);
        carry.clear();
        let mut slices: Vec<&[u8]> = chunk.split(|&b| b == b'\n').collect();
        if pos > 0
            && let Some(first) = slices.first()
        {
            carry = (*first).to_vec();
            slices.remove(0);
        }
        for raw_line in slices.into_iter().rev() {
            if let Some(parsed) =
                parse_matching_line(raw_line, level, clean_trace.as_deref(), since)
            {
                lines.push(parsed);
                if lines.len() >= max_lines {
                    break;
                }
            }
        }
    }
    if lines.len() < max_lines
        && !carry.is_empty()
        && let Some(parsed) = parse_matching_line(&carry, level, clean_trace.as_deref(), since)
    {
        lines.push(parsed);
    }
    DaemonLogResponse { lines }
}
