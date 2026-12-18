//! Read-only query helpers for `RunsDb`.

use coffer_ipc::{
    AuditLogEntry, McpInvocationEntry, RemoteSessionItem, TaskUsageSummary, UsageSummary,
};
use rusqlite::{Connection, params};

use crate::sqlite::DbError;

pub(crate) fn query_audit(
    conn: &Connection,
    limit: i64,
    trace_id: Option<&str>,
    since: Option<i64>,
) -> Result<Vec<AuditLogEntry>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, ts, actor, action, target, outcome, detail, trace_id
         FROM audit_log
         WHERE (?2 IS NULL OR trace_id = ?2)
           AND (?3 IS NULL OR ts >= ?3)
         ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit, trace_id, since], |row| {
        Ok(AuditLogEntry {
            id: row.get(0)?,
            ts: row.get(1)?,
            actor: row.get(2)?,
            action: row.get(3)?,
            target: row.get(4)?,
            outcome: row.get(5)?,
            detail: row.get(6)?,
            trace_id: row.get(7)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

pub(crate) fn query_usage(conn: &Connection, since: Option<i64>) -> Result<UsageSummary, DbError> {
    conn.query_row(
        "SELECT COUNT(*),
                COALESCE(SUM(input_tokens), 0),
                COALESCE(SUM(output_tokens), 0),
                COALESCE(SUM(cache_read_tokens), 0),
                COALESCE(SUM(cache_write_tokens), 0),
                COALESCE(AVG(latency_ms), 0.0)
         FROM proxy_usage
         WHERE (?1 IS NULL OR ts >= ?1)",
        [since],
        |row| {
            let requests: i64 = row.get(0)?;
            let input_tokens: i64 = row.get(1)?;
            let output_tokens: i64 = row.get(2)?;
            let cache_read_tokens: i64 = row.get(3)?;
            let cache_write_tokens: i64 = row.get(4)?;
            let avg_latency_ms: f64 = row.get(5)?;
            Ok(usage_summary(
                requests,
                input_tokens,
                output_tokens,
                cache_read_tokens,
                cache_write_tokens,
                avg_latency_ms,
            ))
        },
    )
    .map_err(DbError::from)
}

fn usage_summary(
    requests: i64,
    input_tokens: i64,
    output_tokens: i64,
    cache_read_tokens: i64,
    cache_write_tokens: i64,
    avg_latency_ms: f64,
) -> UsageSummary {
    let total_in = (input_tokens + cache_read_tokens) as f64;
    let cache_hit_ratio_pct = if total_in > 0.0 {
        (cache_read_tokens as f64 / total_in) * 100.0
    } else {
        0.0
    };
    UsageSummary {
        requests,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_write_tokens,
        cache_hit_ratio_pct,
        avg_latency_ms,
    }
}

pub(crate) fn query_usage_by_task(
    conn: &Connection,
    since: Option<i64>,
    task_id: Option<&str>,
) -> Result<Vec<TaskUsageSummary>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT COALESCE(task_id, '(untagged)') AS bucket,
                COUNT(*), COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0),
                COALESCE(SUM(cache_read_tokens),0), COALESCE(SUM(cache_write_tokens),0),
                COALESCE(AVG(latency_ms),0.0)
         FROM proxy_usage
         WHERE (?1 IS NULL OR ts >= ?1)
           AND (?2 IS NULL OR COALESCE(task_id, '(untagged)') = ?2)
         GROUP BY bucket ORDER BY bucket",
    )?;
    let rows = stmt.query_map(params![since, task_id], |row| {
        let task_id: String = row.get(0)?;
        let requests: i64 = row.get(1)?;
        let input_tokens: i64 = row.get(2)?;
        let output_tokens: i64 = row.get(3)?;
        let cache_read_tokens: i64 = row.get(4)?;
        let cache_write_tokens: i64 = row.get(5)?;
        let avg_latency_ms: f64 = row.get(6)?;
        let summary = usage_summary(
            requests,
            input_tokens,
            output_tokens,
            cache_read_tokens,
            cache_write_tokens,
            avg_latency_ms,
        );
        Ok(TaskUsageSummary {
            task_id,
            requests: summary.requests,
            input_tokens: summary.input_tokens,
            output_tokens: summary.output_tokens,
            cache_read_tokens: summary.cache_read_tokens,
            cache_write_tokens: summary.cache_write_tokens,
            cache_hit_ratio_pct: summary.cache_hit_ratio_pct,
            avg_latency_ms: summary.avg_latency_ms,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}

pub(crate) fn query_mcp_invocations(
    conn: &Connection,
    limit: i64,
    trace_id: Option<&str>,
    since: Option<i64>,
    server: Option<&str>,
) -> Result<Vec<McpInvocationEntry>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, ts, trace_id, server, tool, env, risk, request_state, outcome, latency_ms, error_code
         FROM mcp_invocations
         WHERE (?2 IS NULL OR trace_id = ?2)
           AND (?3 IS NULL OR ts >= ?3)
           AND (?4 IS NULL OR server = ?4)
         ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit, trace_id, since, server], |row| {
        Ok(McpInvocationEntry {
            id: row.get(0)?,
            ts: row.get(1)?,
            trace_id: row.get(2)?,
            server: row.get(3)?,
            tool: row.get(4)?,
            env: row.get(5)?,
            risk: row.get(6)?,
            request_state: row.get(7)?,
            outcome: row.get(8)?,
            latency_ms: row.get(9)?,
            error_code: row.get(10)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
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
