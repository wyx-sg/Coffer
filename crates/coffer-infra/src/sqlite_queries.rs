//! Read-only query helpers and shared row records for `RunsDb`.

use coffer_ipc::{
    AuditLogEntry, McpInvocationEntry, RemoteSessionItem, TaskUsageSummary, UsageSummary,
};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::sqlite::DbError;

#[derive(Debug, Clone)]
pub struct AuditRecord {
    pub actor: String,
    pub action: String,
    pub target: String,
    pub outcome: String,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct McpInvocationRecord {
    pub trace_id: String,
    pub server: String,
    pub tool: String,
    pub env: String,
    pub risk: String,
    pub request_state: String,
    pub outcome: String,
    pub latency_ms: i64,
    pub error_code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyUsageRecord {
    pub provider: String,
    pub model: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub ttft_ms: Option<i64>,
    pub latency_ms: i64,
    pub status_code: i64,
    #[serde(default)]
    pub connect_error: bool,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub trace_id: String,
}

/// Prune history rows older than `cutoff` (unix seconds) across retention tables.
pub(crate) fn prune_old_data(conn: &Connection, cutoff: i64) -> Result<usize, DbError> {
    let tx = conn.unchecked_transaction()?;
    let mut total = 0usize;
    for sql in [
        "DELETE FROM audit_log WHERE ts < ?1",
        "DELETE FROM proxy_usage WHERE ts < ?1",
        "DELETE FROM mcp_invocations WHERE ts < ?1",
        "DELETE FROM approvals WHERE created_at < ?1",
        "DELETE FROM channel_replies WHERE sent_at < ?1",
        "DELETE FROM sync_rounds WHERE started_at < ?1",
    ] {
        total = total.saturating_add(tx.execute(sql, [cutoff])?);
    }
    tx.execute(
        "DELETE FROM sync_round_files WHERE round_id NOT IN (SELECT id FROM sync_rounds)",
        [],
    )?;
    tx.commit()?;
    Ok(total)
}

pub(crate) fn query_audit(
    conn: &Connection,
    limit: i64,
    trace_id: Option<&str>,
    since: Option<i64>,
) -> Result<Vec<AuditLogEntry>, DbError> {
    let mut sql = String::from(
        "SELECT id, ts, actor, action, target, outcome, detail, trace_id FROM audit_log",
    );
    let mut clauses: Vec<&str> = Vec::new();
    let mut values: Vec<SqlValue> = Vec::new();
    if let Some(trace) = trace_id {
        clauses.push("trace_id = ?");
        values.push(SqlValue::Text(trace.to_owned()));
    }
    if let Some(since) = since {
        clauses.push("ts >= ?");
        values.push(SqlValue::Integer(since));
    }
    if !clauses.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&clauses.join(" AND "));
    }
    sql.push_str(" ORDER BY id DESC LIMIT ?");
    values.push(SqlValue::Integer(limit));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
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
    let sql = if since.is_some() {
        "SELECT COUNT(*),
                COALESCE(SUM(input_tokens), 0),
                COALESCE(SUM(output_tokens), 0),
                COALESCE(SUM(cache_read_tokens), 0),
                COALESCE(SUM(cache_write_tokens), 0),
                COALESCE(AVG(latency_ms), 0.0)
         FROM proxy_usage WHERE ts >= ?1"
    } else {
        "SELECT COUNT(*),
                COALESCE(SUM(input_tokens), 0),
                COALESCE(SUM(output_tokens), 0),
                COALESCE(SUM(cache_read_tokens), 0),
                COALESCE(SUM(cache_write_tokens), 0),
                COALESCE(AVG(latency_ms), 0.0)
         FROM proxy_usage"
    };
    let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<UsageSummary> {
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
    };
    match since {
        Some(since) => conn.query_row(sql, [since], map_row),
        None => conn.query_row(sql, [], map_row),
    }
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
    let total_in = (input_tokens + cache_read_tokens + cache_write_tokens) as f64;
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
    let mut sql = String::from(
        "SELECT COALESCE(task_id, '(untagged)') AS bucket,
                COUNT(*), COALESCE(SUM(input_tokens),0), COALESCE(SUM(output_tokens),0),
                COALESCE(SUM(cache_read_tokens),0), COALESCE(SUM(cache_write_tokens),0),
                COALESCE(AVG(latency_ms),0.0)
         FROM proxy_usage",
    );
    let mut clauses: Vec<&str> = Vec::new();
    let mut values: Vec<SqlValue> = Vec::new();
    if let Some(since) = since {
        clauses.push("ts >= ?");
        values.push(SqlValue::Integer(since));
    }
    if let Some(task) = task_id {
        clauses.push("COALESCE(task_id, '(untagged)') = ?");
        values.push(SqlValue::Text(task.to_owned()));
    }
    if !clauses.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&clauses.join(" AND "));
    }
    sql.push_str(" GROUP BY bucket ORDER BY bucket");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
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
    let mut sql = String::from(
        "SELECT id, ts, trace_id, server, tool, env, risk, request_state, outcome, latency_ms, error_code
         FROM mcp_invocations",
    );
    let mut clauses: Vec<&str> = Vec::new();
    let mut values: Vec<SqlValue> = Vec::new();
    if let Some(trace) = trace_id {
        clauses.push("trace_id = ?");
        values.push(SqlValue::Text(trace.to_owned()));
    }
    if let Some(since) = since {
        clauses.push("ts >= ?");
        values.push(SqlValue::Integer(since));
    }
    if let Some(server) = server {
        clauses.push("server = ?");
        values.push(SqlValue::Text(server.to_owned()));
    }
    if !clauses.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&clauses.join(" AND "));
    }
    sql.push_str(" ORDER BY id DESC LIMIT ?");
    values.push(SqlValue::Integer(limit));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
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
        "SELECT s.id, s.source, s.agent, s.native_session_id, s.cwd, s.title, s.updated_at,
                h.channel_uid, h.chat_id, h.thread_id, h.chat_kind
         FROM remote_sessions s
         LEFT JOIN channel_thread_history h ON h.conversation_id = s.id
         ORDER BY s.updated_at DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit], |row| {
        let channel_uid: Option<String> = row.get(7)?;
        let place = match channel_uid {
            Some(channel_uid) if !channel_uid.is_empty() => {
                let chat_id: String = row.get::<_, Option<String>>(8)?.unwrap_or_default();
                let thread_id: String = row.get::<_, Option<String>>(9)?.unwrap_or_default();
                let chat_kind: String = row
                    .get::<_, Option<String>>(10)?
                    .filter(|kind| !kind.is_empty())
                    .unwrap_or_else(|| "direct".to_owned());
                Some(coffer_ipc::channel::ChannelPlaceView {
                    channel_name: channel_uid.clone(),
                    channel_uid,
                    chat_id,
                    chat_kind,
                    thread_id,
                })
            }
            _ => None,
        };
        Ok(RemoteSessionItem {
            id: row.get(0)?,
            source: row.get(1)?,
            agent: row.get(2)?,
            native_session_id: row.get(3)?,
            cwd: row.get(4)?,
            title: row.get(5)?,
            updated_at: row.get(6)?,
            place,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)
}
