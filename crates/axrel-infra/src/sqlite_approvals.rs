//! `runs.db` V3 approvals persistence (single-writer commands).

use tokio::sync::oneshot;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::sqlite::DbError;

pub(crate) const V3_SQL: &str = "
CREATE TABLE IF NOT EXISTS approvals (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    business_key TEXT,
    actor TEXT NOT NULL,
    tool TEXT NOT NULL,
    env TEXT NOT NULL DEFAULT 'default',
    summary TEXT NOT NULL,
    target_digest TEXT NOT NULL,
    nonce TEXT,
    status TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    resolved_at INTEGER,
    resolved_by TEXT,
    grant_json TEXT,
    consumed_at INTEGER
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_approvals_pending_bkey
    ON approvals(business_key)
    WHERE business_key IS NOT NULL AND status = 'pending';
CREATE TABLE IF NOT EXISTS provider_health (
    provider TEXT PRIMARY KEY,
    status TEXT NOT NULL,
    checked_at INTEGER NOT NULL,
    since INTEGER NOT NULL,
    source TEXT NOT NULL,
    latency_ms INTEGER,
    message TEXT NOT NULL DEFAULT ''
);
";

pub(crate) fn apply_v3(conn: &Connection) -> Result<(), DbError> {
    conn.execute_batch(V3_SQL)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ApprovalRow {
    pub id: String,
    pub kind: String,
    pub business_key: Option<String>,
    pub actor: String,
    pub tool: String,
    pub env: String,
    pub summary: String,
    pub target_digest: String,
    pub nonce: Option<String>,
    pub status: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub resolved_at: Option<i64>,
    pub resolved_by: Option<String>,
    pub grant_json: Option<String>,
    pub consumed_at: Option<i64>,
}

pub type HealthTuple = (String, String, i64, i64, String, Option<i64>, String);

pub(crate) enum ApprovalCommand {
    Enqueue {
        row: Box<ApprovalRow>,
        reply: oneshot::Sender<Result<(ApprovalRow, bool), DbError>>,
    },
    Get {
        id: String,
        reply: oneshot::Sender<Result<Option<ApprovalRow>, DbError>>,
    },
    ListPending {
        now: i64,
        reply: oneshot::Sender<Result<Vec<ApprovalRow>, DbError>>,
    },
    Resolve {
        id: String,
        approved: bool,
        resolved_by: String,
        grant_json: Option<String>,
        now: i64,
        reply: oneshot::Sender<Result<Option<ApprovalRow>, DbError>>,
    },
    Consume {
        id: String,
        now: i64,
        reply: oneshot::Sender<Result<bool, DbError>>,
    },
    FindPendingByDigest {
        digest: String,
        now: i64,
        reply: oneshot::Sender<Result<Option<ApprovalRow>, DbError>>,
    },
    UpsertHealth {
        provider: String,
        status: String,
        checked_at: i64,
        since: i64,
        source: String,
        latency_ms: Option<i64>,
        message: String,
        reply: oneshot::Sender<Result<(), DbError>>,
    },
    LoadHealth {
        reply: oneshot::Sender<Result<Vec<HealthTuple>, DbError>>,
    },
}

pub(crate) fn handle_writer(conn: &Connection, cmd: ApprovalCommand) {
    match cmd {
        ApprovalCommand::Enqueue { row, reply } => {
            let _ = reply.send(enqueue(conn, &row));
        }
        ApprovalCommand::Get { id, reply } => {
            let _ = reply.send(get(conn, &id));
        }
        ApprovalCommand::ListPending { now, reply } => {
            let _ = reply.send(list_pending(conn, now));
        }
        ApprovalCommand::Resolve {
            id,
            approved,
            resolved_by,
            grant_json,
            now,
            reply,
        } => {
            let _ = reply.send(resolve(
                conn,
                &id,
                approved,
                &resolved_by,
                grant_json.as_deref(),
                now,
            ));
        }
        ApprovalCommand::Consume { id, now, reply } => {
            let _ = reply.send(consume(conn, &id, now));
        }
        ApprovalCommand::FindPendingByDigest { digest, now, reply } => {
            let _ = reply.send(find_pending_by_digest(conn, &digest, now));
        }
        ApprovalCommand::UpsertHealth {
            provider,
            status,
            checked_at,
            since,
            source,
            latency_ms,
            message,
            reply,
        } => {
            let _ = reply.send(upsert_health(
                conn, &provider, &status, checked_at, since, &source, latency_ms, &message,
            ));
        }
        ApprovalCommand::LoadHealth { reply } => {
            let _ = reply.send(load_health(conn));
        }
    }
}

fn row_from_query(row: &rusqlite::Row<'_>) -> rusqlite::Result<ApprovalRow> {
    Ok(ApprovalRow {
        id: row.get(0)?,
        kind: row.get(1)?,
        business_key: row.get(2)?,
        actor: row.get(3)?,
        tool: row.get(4)?,
        env: row.get(5)?,
        summary: row.get(6)?,
        target_digest: row.get(7)?,
        nonce: row.get(8)?,
        status: row.get(9)?,
        created_at: row.get(10)?,
        expires_at: row.get(11)?,
        resolved_at: row.get(12)?,
        resolved_by: row.get(13)?,
        grant_json: row.get(14)?,
        consumed_at: row.get(15)?,
    })
}

fn get(conn: &Connection, id: &str) -> Result<Option<ApprovalRow>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, business_key, actor, tool, env, summary, target_digest, nonce,
                status, created_at, expires_at, resolved_at, resolved_by, grant_json, consumed_at
         FROM approvals WHERE id = ?1",
    )?;
    let mut rows = stmt.query(params![id])?;
    if let Some(row) = rows.next()? {
        return Ok(Some(row_from_query(row)?));
    }
    Ok(None)
}

fn enqueue(conn: &Connection, row: &ApprovalRow) -> Result<(ApprovalRow, bool), DbError> {
    expire_due(conn, row.created_at)?;
    if let Some(bkey) = row.business_key.as_deref() {
        let mut stmt = conn.prepare(
            "SELECT id, kind, business_key, actor, tool, env, summary, target_digest, nonce,
                    status, created_at, expires_at, resolved_at, resolved_by, grant_json, consumed_at
             FROM approvals WHERE business_key = ?1 AND status = 'pending' AND expires_at > ?2 LIMIT 1",
        )?;
        let mut rows = stmt.query(params![bkey, row.created_at])?;
        if let Some(existing) = rows.next()? {
            return Ok((row_from_query(existing)?, false));
        }
    }
    let pending: i64 = conn.query_row(
        "SELECT COUNT(*) FROM approvals WHERE status = 'pending' AND expires_at > ?1",
        params![row.created_at],
        |row| row.get(0),
    )?;
    if pending >= 16 {
        return Err(DbError::ApprovalQueueFull);
    }
    conn.execute(
        "INSERT INTO approvals
         (id, kind, business_key, actor, tool, env, summary, target_digest, nonce, status,
          created_at, expires_at, resolved_at, resolved_by, grant_json, consumed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL, NULL, NULL, NULL)",
        params![
            row.id,
            row.kind,
            row.business_key,
            row.actor,
            row.tool,
            row.env,
            row.summary,
            row.target_digest,
            row.nonce,
            "pending",
            row.created_at,
            row.expires_at
        ],
    )?;
    Ok((row.clone(), true))
}

fn expire_due(conn: &Connection, now: i64) -> Result<(), DbError> {
    conn.execute(
        "UPDATE approvals SET status = 'expired', resolved_at = ?1
         WHERE status = 'pending' AND expires_at <= ?1",
        params![now],
    )?;
    Ok(())
}

fn list_pending(conn: &Connection, now: i64) -> Result<Vec<ApprovalRow>, DbError> {
    expire_due(conn, now)?;
    let mut stmt = conn.prepare(
        "SELECT id, kind, business_key, actor, tool, env, summary, target_digest, nonce,
                status, created_at, expires_at, resolved_at, resolved_by, grant_json, consumed_at
         FROM approvals WHERE status = 'pending' AND expires_at > ?1 ORDER BY created_at ASC",
    )?;
    let rows = stmt.query_map(params![now], row_from_query)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn resolve(
    conn: &Connection,
    id: &str,
    approved: bool,
    resolved_by: &str,
    grant_json: Option<&str>,
    now: i64,
) -> Result<Option<ApprovalRow>, DbError> {
    expire_due(conn, now)?;
    let status = if approved { "approved" } else { "denied" };
    let changed = conn.execute(
        "UPDATE approvals
         SET status = ?1, resolved_at = ?2, resolved_by = ?3, grant_json = ?4
         WHERE id = ?5 AND status = 'pending' AND expires_at > ?2",
        params![status, now, resolved_by, grant_json, id],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    get(conn, id)
}

fn consume(conn: &Connection, id: &str, now: i64) -> Result<bool, DbError> {
    let changed = conn.execute(
        "UPDATE approvals SET consumed_at = ?1
         WHERE id = ?2 AND status = 'approved' AND consumed_at IS NULL AND expires_at > ?1",
        params![now, id],
    )?;
    Ok(changed == 1)
}

fn find_pending_by_digest(
    conn: &Connection,
    digest: &str,
    now: i64,
) -> Result<Option<ApprovalRow>, DbError> {
    expire_due(conn, now)?;
    let mut stmt = conn.prepare(
        "SELECT id, kind, business_key, actor, tool, env, summary, target_digest, nonce,
                status, created_at, expires_at, resolved_at, resolved_by, grant_json, consumed_at
         FROM approvals
         WHERE kind = 'destructive_tool_call' AND target_digest = ?1
           AND status = 'pending' AND expires_at > ?2 LIMIT 1",
    )?;
    let mut rows = stmt.query(params![digest, now])?;
    if let Some(row) = rows.next()? {
        return Ok(Some(row_from_query(row)?));
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
fn upsert_health(
    conn: &Connection,
    provider: &str,
    status: &str,
    checked_at: i64,
    since: i64,
    source: &str,
    latency_ms: Option<i64>,
    message: &str,
) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO provider_health (provider, status, checked_at, since, source, latency_ms, message)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(provider) DO UPDATE SET
           status = excluded.status,
           checked_at = excluded.checked_at,
           since = excluded.since,
           source = excluded.source,
           latency_ms = excluded.latency_ms,
           message = excluded.message",
        params![
            provider,
            status,
            checked_at,
            since,
            source,
            latency_ms,
            message
        ],
    )?;
    Ok(())
}

fn load_health(conn: &Connection) -> Result<Vec<HealthTuple>, DbError> {
    let mut stmt = conn.prepare(
        "SELECT provider, status, checked_at, since, source, latency_ms, message FROM provider_health",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
            row.get(6)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
