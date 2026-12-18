//! Dedicated SQLite writer thread loop dispatching `DbCommand`s.

use std::sync::mpsc;

use coffer_ipc::RemoteSessionItem;
use rusqlite::{Connection, params};

use crate::sqlite::{
    AuditRecord, DbCommand, DbError, McpInvocationRecord, ProxyUsageRecord, writer_query_audit,
    writer_query_mcp_invocations, writer_query_sessions, writer_query_usage,
    writer_query_usage_by_task,
};
use crate::sqlite_channel_queries as ch;

pub(crate) fn run_writer_loop(conn: Connection, rx: mpsc::Receiver<DbCommand>) {
    while let Ok(cmd) = rx.recv() {
        if matches!(cmd, DbCommand::Shutdown) {
            break;
        }
        handle_command(&conn, cmd);
    }
}

fn handle_command(conn: &Connection, cmd: DbCommand) {
    match cmd {
        DbCommand::RecordAudit {
            record,
            trace_id,
            reply,
        } => {
            let _ = reply.send(insert_audit(conn, &record, &trace_id));
        }
        DbCommand::ListAudit {
            limit,
            trace_id,
            since,
            reply,
        } => {
            let _ = reply.send(writer_query_audit(conn, limit, trace_id.as_deref(), since));
        }
        DbCommand::RecordUsage { record, reply } => {
            let _ = reply.send(insert_usage(conn, &record));
        }
        DbCommand::UsageSummary { since, reply } => {
            let _ = reply.send(writer_query_usage(conn, since));
        }
        DbCommand::UsageByTask {
            since,
            task_id,
            reply,
        } => {
            let _ = reply.send(writer_query_usage_by_task(conn, since, task_id.as_deref()));
        }
        DbCommand::RecordMcpInvocation { record, reply } => {
            let _ = reply.send(insert_mcp_invocation(conn, &record));
        }
        DbCommand::RecordSyncRound { record, reply } => {
            let _ = reply.send(crate::sqlite_sync_rounds::insert_sync_round(conn, &record));
        }
        DbCommand::ListMcpInvocations {
            limit,
            trace_id,
            since,
            server,
            reply,
        } => {
            let _ = reply.send(writer_query_mcp_invocations(
                conn,
                limit,
                trace_id.as_deref(),
                since,
                server.as_deref(),
            ));
        }
        DbCommand::UpsertSession { session, reply } => {
            let _ = reply.send(upsert_session(conn, &session));
        }
        DbCommand::ListSessions { limit, reply } => {
            let _ = reply.send(writer_query_sessions(conn, limit));
        }
        DbCommand::LoadThreadBinding {
            channel_uid,
            chat_id,
            thread_id,
            reply,
        } => {
            let _ = reply.send(ch::load_thread_binding(
                conn,
                &channel_uid,
                &chat_id,
                &thread_id,
            ));
        }
        DbCommand::SaveThreadBinding { row, reply } => {
            let _ = reply.send(ch::save_thread_binding(conn, &row));
        }
        DbCommand::LoadConversation {
            conversation_id,
            reply,
        } => {
            let _ = reply.send(ch::load_conversation(conn, &conversation_id));
        }
        DbCommand::SaveConversation { row, reply } => {
            let _ = reply.send(ch::save_conversation(conn, &row));
        }
        DbCommand::LoadPollOffset { channel_uid, reply } => {
            let _ = reply.send(ch::load_poll_offset(conn, &channel_uid));
        }
        DbCommand::SavePollOffset {
            channel_uid,
            last_update_id,
            reply,
        } => {
            let _ = reply.send(ch::save_poll_offset(conn, &channel_uid, last_update_id));
        }
        DbCommand::RecordReply { row, reply } => {
            let _ = reply.send(ch::record_reply(conn, &row));
        }
        DbCommand::RecentReplies {
            channel_uid,
            chat_id,
            limit,
            reply,
        } => {
            let _ = reply.send(ch::recent_replies(conn, &channel_uid, &chat_id, limit));
        }
        DbCommand::InsertThreadHistory { row, reply } => {
            let _ = reply.send(ch::insert_thread_history(conn, &row));
        }
        DbCommand::ListThreadHistory {
            channel_uid,
            chat_id,
            thread_id,
            reply,
        } => {
            let _ = reply.send(ch::list_thread_history(
                conn,
                &channel_uid,
                &chat_id,
                &thread_id,
            ));
        }
        DbCommand::DeleteChannelData { channel_uid, reply } => {
            let _ = reply.send(ch::delete_channel_data(conn, &channel_uid));
        }
        DbCommand::LoadThreadCursor {
            channel_uid,
            chat_id,
            thread_id,
            conversation_id,
            reply,
        } => {
            let _ = reply.send(ch::load_thread_cursor(
                conn,
                &channel_uid,
                &chat_id,
                &thread_id,
                &conversation_id,
            ));
        }
        DbCommand::SaveThreadCursor {
            channel_uid,
            chat_id,
            thread_id,
            conversation_id,
            last_message_id,
            last_message_at,
            reply,
        } => {
            let _ = reply.send(ch::save_thread_cursor(
                conn,
                &channel_uid,
                &chat_id,
                &thread_id,
                &conversation_id,
                &last_message_id,
                last_message_at,
            ));
        }
        DbCommand::PlaceForConversation {
            conversation_id,
            reply,
        } => {
            let _ = reply.send(ch::place_for_conversation(conn, &conversation_id));
        }
        DbCommand::Approval(cmd) => crate::sqlite_approvals::handle_writer(conn, cmd),
        DbCommand::Shutdown => {}
    }
}

pub(crate) fn insert_audit(
    conn: &Connection,
    record: &AuditRecord,
    trace_id: &str,
) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO audit_log (actor, action, target, outcome, detail, trace_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            record.actor,
            record.action,
            record.target,
            record.outcome,
            record.detail,
            trace_id
        ],
    )
    .map(|_| ())
    .map_err(DbError::from)
}

fn insert_usage(conn: &Connection, record: &ProxyUsageRecord) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO proxy_usage
         (provider, model, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
          ttft_ms, latency_ms, status_code, task_id, trace_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            record.provider,
            record.model,
            record.input_tokens,
            record.output_tokens,
            record.cache_read_tokens,
            record.cache_write_tokens,
            record.ttft_ms,
            record.latency_ms,
            record.status_code,
            record.task_id,
            record.trace_id
        ],
    )
    .map(|_| ())
    .map_err(DbError::from)
}

fn insert_mcp_invocation(conn: &Connection, record: &McpInvocationRecord) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO mcp_invocations
         (trace_id, server, tool, env, risk, request_state, outcome, latency_ms, error_code)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            record.trace_id,
            record.server,
            record.tool,
            record.env,
            record.risk,
            record.request_state,
            record.outcome,
            record.latency_ms,
            record.error_code
        ],
    )
    .map(|_| ())
    .map_err(DbError::from)
}

fn upsert_session(conn: &Connection, session: &RemoteSessionItem) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO remote_sessions (id, source, agent, native_session_id, cwd, title, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, unixepoch())
         ON CONFLICT(id) DO UPDATE SET
           source = excluded.source,
           agent = excluded.agent,
           native_session_id = excluded.native_session_id,
           cwd = excluded.cwd,
           title = excluded.title,
           updated_at = unixepoch()",
        params![
            session.id,
            session.source,
            session.agent,
            session.native_session_id,
            session.cwd,
            session.title
        ],
    )
    .map(|_| ())
    .map_err(DbError::from)
}
