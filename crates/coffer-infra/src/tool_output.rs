//! Tool output size protection, atomic `0600` spill-to-disk, and TTL cleanup.
//!
//! Callers MUST run `StreamMasker` secret redaction BEFORE invoking `guard_tool_output`
//! so neither the inline preview nor the spilled JSON file ever contains secret plaintext.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

pub const DEFAULT_MAX_TOOL_OUTPUT_BYTES: usize = 64 * 1024;
pub const DEFAULT_TOOL_OUTPUT_TTL_SECS: u64 = 3600;
const MIN_TOOL_OUTPUT_BYTES: usize = 256;
const MAX_PREVIEW_BYTES: usize = 4096;

static FALLBACK_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq)]
pub struct GuardedOutput {
    pub output: Value,
    pub truncated: bool,
    pub full_output_path: Option<String>,
    pub next_action: Option<String>,
}

/// Read the active output cap in bytes (`COFFER_TOOL_MAX_OUTPUT_BYTES`, default 64 KiB).
#[must_use]
pub fn configured_max_output_bytes() -> usize {
    std::env::var("COFFER_TOOL_MAX_OUTPUT_BYTES")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .map(|n| n.max(MIN_TOOL_OUTPUT_BYTES))
        .unwrap_or(DEFAULT_MAX_TOOL_OUTPUT_BYTES)
}

/// Read the TTL for spilled tool output files (`COFFER_TOOL_OUTPUT_TTL_SECS`, default 1h).
#[must_use]
pub fn configured_output_ttl() -> Duration {
    let secs = std::env::var("COFFER_TOOL_OUTPUT_TTL_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_TOOL_OUTPUT_TTL_SECS);
    Duration::from_secs(secs.max(1))
}

/// Sanitize an arbitrary trace ID into a safe single filename stem (no path separators).
#[must_use]
pub fn sanitize_trace_filename(trace_id: &str) -> String {
    let clean: String = trace_id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(64)
        .collect();
    if !clean.is_empty() {
        return clean;
    }
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = FALLBACK_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("out-{ms}-{seq}")
}

fn utf8_prefix(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or("")
}

fn ensure_dir_0700(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Some(parent) = dir.parent() {
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Enforce the output byte cap on an already-masked JSON value.
///
/// When the serialized payload exceeds `max_bytes`, writes the full redacted payload
/// atomically (`0600`) to `outputs_dir/<trace_id>.json` and returns a safe UTF-8 preview
/// alongside `truncated: true`, `full_output_path`, and `next_action`.
#[must_use]
pub fn guard_tool_output(
    value: Value,
    outputs_dir: &Path,
    trace_id: &str,
    max_bytes: usize,
) -> GuardedOutput {
    let serialized = serde_json::to_string(&value).unwrap_or_else(|_| "null".to_owned());
    let limit = max_bytes.max(MIN_TOOL_OUTPUT_BYTES);
    if serialized.len() <= limit {
        return GuardedOutput {
            output: value,
            truncated: false,
            full_output_path: None,
            next_action: None,
        };
    }

    let safe_id = sanitize_trace_filename(trace_id);
    let target = outputs_dir.join(format!("{safe_id}.json"));
    let written_path = ensure_dir_0700(outputs_dir)
        .and_then(|()| crate::fs_atomic::write_0600_atomic(&target, serialized.as_bytes()))
        .ok()
        .map(|()| target.display().to_string());

    let preview_cap = (limit / 2).clamp(MIN_TOOL_OUTPUT_BYTES, MAX_PREVIEW_BYTES);
    let preview_source = match &value {
        Value::String(s) => s.as_str(),
        _ => serialized.as_str(),
    };
    let preview_text = utf8_prefix(preview_source, preview_cap);
    let preview = json!({
        "preview": preview_text,
        "preview_bytes": preview_text.len(),
        "total_bytes": serialized.len(),
        "truncated": true,
    });
    let next_action = match &written_path {
        Some(path) => format!(
            "Tool output ({} bytes) exceeded the {limit} byte context limit; full redacted output saved to {path}. Inspect bounded slices (e.g. `head -c 4096` or `jq`).",
            serialized.len()
        ),
        None => format!(
            "Tool output ({} bytes) exceeded the {limit} byte context limit and could not be spilled to disk; narrow the tool query or filter.",
            serialized.len()
        ),
    };

    GuardedOutput {
        output: preview,
        truncated: true,
        full_output_path: written_path,
        next_action: Some(next_action),
    }
}

/// Remove spilled tool-output `.json` files older than `ttl`.
pub fn cleanup_expired_tool_outputs(outputs_dir: &Path, ttl: Duration) -> usize {
    let Ok(entries) = fs::read_dir(outputs_dir) else {
        return 0;
    };
    let now = SystemTime::now();
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let expired = meta
            .modified()
            .ok()
            .and_then(|mtime| now.duration_since(mtime).ok())
            .is_some_and(|age| age >= ttl);
        if expired && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_output_passes_through_unmodified() {
        let tmp = std::env::temp_dir().join(format!("coffer-out-small-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let payload = json!({"ok": true, "items": [1, 2, 3]});
        let guarded = guard_tool_output(payload.clone(), &tmp, "trace-1", 1024);
        assert!(!guarded.truncated);
        assert_eq!(guarded.output, payload);
        assert!(guarded.full_output_path.is_none());
        assert!(guarded.next_action.is_none());
        assert!(!tmp.exists());
    }

    #[test]
    fn oversized_multibyte_output_spills_0600_and_never_splits_utf8() {
        let tmp = std::env::temp_dir().join(format!("coffer-out-big-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let big = Value::String("中文测试数据".repeat(200));
        let guarded = guard_tool_output(big, &tmp, "../../evil/trace_42", 512);
        assert!(guarded.truncated);
        let path_str = guarded.full_output_path.expect("spilled path");
        let path = std::path::PathBuf::from(&path_str);
        assert_eq!(path.parent(), Some(tmp.as_path()));
        assert_eq!(
            path.file_name().and_then(|s| s.to_str()),
            Some("eviltrace_42.json")
        );
        let disk = fs::read_to_string(&path).unwrap();
        assert!(disk.contains("中文测试数据"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert!(guarded.next_action.unwrap().contains(&path_str));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn cleanup_removes_expired_files() {
        let tmp = std::env::temp_dir().join(format!("coffer-out-ttl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let file = tmp.join("old.json");
        fs::write(&file, b"{}").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let removed = cleanup_expired_tool_outputs(&tmp, Duration::from_millis(5));
        assert_eq!(removed, 1);
        assert!(!file.exists());
        let _ = fs::remove_dir_all(&tmp);
    }
}
