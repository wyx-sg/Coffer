//! Read-only query helpers for `RunsDb`.

use coffer_ipc::{AuditLogEntry, RemoteSessionItem, UsageSummary};
use rusqlite::{Connection, params};

use crate::sqlite::DbError;

pub(crate) fn query_audit(conn: &Connection, limit: i64) -> Result<Vec<AuditLogEntry>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, ts, actor, action, target, outcome, detail
         FROM audit_log ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit], |row| {
        Ok(AuditLogEntry {
            id: row.get(0)?,
            ts: row.get(1)?,
            actor: row.get(2)?,
            action: row.get(3)?,
            target: row.get(4)?,
            outcome: row.get(5)?,
            detail: row.get(6)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

pub(crate) fn query_usage(conn: &Connection) -> Result<UsageSummary, DbError> {
    conn.query_row(
        "SELECT COUNT(*),
                COALESCE(SUM(input_tokens), 0),
                COALESCE(SUM(output_tokens), 0),
                COALESCE(SUM(cache_read_tokens), 0),
                COALESCE(SUM(cache_write_tokens), 0),
                COALESCE(AVG(latency_ms), 0.0)
         FROM proxy_usage",
        [],
        |row| {
            let requests: i64 = row.get(0)?;
            let input_tokens: i64 = row.get(1)?;
            let output_tokens: i64 = row.get(2)?;
            let cache_read_tokens: i64 = row.get(3)?;
            let cache_write_tokens: i64 = row.get(4)?;
            let avg_latency_ms: f64 = row.get(5)?;
            let total_in = (input_tokens + cache_read_tokens) as f64;
            let cache_hit_ratio_pct = if total_in > 0.0 {
                (cache_read_tokens as f64 / total_in) * 100.0
            } else {
                0.0
            };
            Ok(UsageSummary {
                requests,
                input_tokens,
                output_tokens,
                cache_read_tokens,
                cache_write_tokens,
                cache_hit_ratio_pct,
                avg_latency_ms,
            })
        },
    )
    .map_err(DbError::from)
}

pub(crate) fn query_sessions(
    conn: &Connection,
    limit: i64,
) -> Result<Vec<RemoteSessionItem>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, source, agent, native_session_id, cwd, title, updated_at
         FROM remote_sessions ORDER BY updated_at DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit], |row| {
        Ok(RemoteSessionItem {
            id: row.get(0)?,
            source: row.get(1)?,
            agent: row.get(2)?,
            native_session_id: row.get(3)?,
            cwd: row.get(4)?,
            title: row.get(5)?,
            updated_at: row.get(6)?,
            place: None,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}
