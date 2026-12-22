//! Dedicated SQLite writer thread loop dispatching `DbCommand`s.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use coffer_ipc::RemoteSessionItem;
use rusqlite::{Connection, params};
use tokio::sync::{mpsc, oneshot};

use crate::sqlite::{AuditRecord, DbCommand, DbError, McpInvocationRecord, ProxyUsageRecord};
use crate::sqlite_channel_queries as ch;
use crate::sqlite_queries::{
    prune_old_data, query_audit, query_mcp_invocations, query_sessions, query_usage,
    query_usage_by_task,
};

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

/// Awaitable graceful shutdown handle returned by `RunsDb::shutdown`.
pub struct DbShutdown {
    tx: mpsc::Sender<DbCommand>,
    reply: Option<oneshot::Receiver<()>>,
    sleep: Option<Pin<Box<tokio::time::Sleep>>>,
    deadline: Instant,
    complete: bool,
}

impl DbShutdown {
    pub(crate) fn new(tx: mpsc::Sender<DbCommand>) -> Self {
        Self {
            tx,
            reply: None,
            sleep: None,
            deadline: Instant::now() + SHUTDOWN_TIMEOUT,
            complete: false,
        }
    }

    fn start(&mut self) {
        if self.reply.is_some() || self.complete {
            return;
        }
        let (reply_tx, reply_rx) = oneshot::channel();
        match self.tx.try_send(DbCommand::Shutdown(reply_tx)) {
            Ok(()) => self.reply = Some(reply_rx),
            Err(mpsc::error::TrySendError::Closed(_)) => self.complete = true,
            Err(mpsc::error::TrySendError::Full(cmd)) => {
                let tx = self.tx.clone();
                if tokio::runtime::Handle::try_current().is_ok() {
                    tokio::spawn(async move {
                        let _ = tx.send(cmd).await;
                    });
                    self.reply = Some(reply_rx);
                } else if tx.blocking_send(cmd).is_ok() {
                    self.reply = Some(reply_rx);
                } else {
                    self.complete = true;
                }
            }
        }
    }
}

impl Future for DbShutdown {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.complete {
            return Poll::Ready(());
        }
        if self.reply.is_none() {
            self.start();
            if self.complete {
                return Poll::Ready(());
            }
        }
        let deadline = tokio::time::Instant::from_std(self.deadline);
        let sleep = self
            .sleep
            .get_or_insert_with(|| Box::pin(tokio::time::sleep_until(deadline)));
        let timed_out = sleep.as_mut().poll(cx).is_ready();
        let replied = self
            .reply
            .as_mut()
            .is_some_and(|reply| Pin::new(reply).poll(cx).is_ready());
        if timed_out || replied {
            self.complete = true;
            return Poll::Ready(());
        }
        Poll::Pending
    }
}

impl Drop for DbShutdown {
    fn drop(&mut self) {
        if self.complete {
            return;
        }
        self.start();
        let Some(mut reply) = (!self.complete).then(|| self.reply.take()).flatten() else {
            return;
        };
        while Instant::now() < self.deadline {
            match reply.try_recv() {
                Ok(()) | Err(oneshot::error::TryRecvError::Closed) => return,
                Err(oneshot::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(1))
                }
            }
        }
    }
}

pub(crate) fn run_writer_loop(conn: Connection, mut rx: mpsc::Receiver<DbCommand>) {
    let mut conn = Some(conn);
    while let Some(cmd) = rx.blocking_recv() {
        if let DbCommand::Shutdown(reply) = cmd {
            drop(conn.take());
            let _ = reply.send(());
            return;
        }
        if let Some(connection) = conn.as_ref() {
            handle_command(connection, cmd);
        }
    }
    drop(conn.take());
}

fn report<T>(reply: oneshot::Sender<Result<T, DbError>>, result: Result<T, DbError>) {
    if let Err(err) = &result {
        eprintln!("coffer sqlite writer error: {err}");
    }
    let _ = reply.send(result);
}

fn handle_command(conn: &Connection, cmd: DbCommand) {
    match cmd {
        DbCommand::RecordAudit {
            record,
            trace_id,
            reply,
        } => {
            report(reply, insert_audit(conn, &record, &trace_id));
        }
        DbCommand::ListAudit {
            limit,
            trace_id,
            since,
            reply,
        } => {
            report(reply, query_audit(conn, limit, trace_id.as_deref(), since));
        }
        DbCommand::RecordUsage { record, reply } => {
            report(reply, insert_usage(conn, &record));
        }
        DbCommand::UsageSummary { since, reply } => {
            report(reply, query_usage(conn, since));
        }
        DbCommand::UsageByTask {
            since,
            task_id,
            reply,
        } => {
            report(reply, query_usage_by_task(conn, since, task_id.as_deref()));
        }
        DbCommand::RecordMcpInvocation { record, reply } => {
            report(reply, insert_mcp_invocation(conn, &record));
        }
        DbCommand::RecordSyncRound { record, reply } => {
            report(
                reply,
                crate::sqlite_sync_rounds::insert_sync_round(conn, &record),
            );
        }
        DbCommand::ListMcpInvocations {
            limit,
            trace_id,
            since,
            server,
            reply,
        } => {
            report(
                reply,
                query_mcp_invocations(conn, limit, trace_id.as_deref(), since, server.as_deref()),
            );
        }
        DbCommand::UpsertSession { session, reply } => {
            report(reply, upsert_session(conn, &session));
        }
        DbCommand::ListSessions { limit, reply } => {
            report(reply, query_sessions(conn, limit));
        }
        DbCommand::LoadThreadBinding {
            channel_uid,
            chat_id,
            thread_id,
            reply,
        } => {
            report(
                reply,
                ch::load_thread_binding(conn, &channel_uid, &chat_id, &thread_id),
            );
        }
        DbCommand::SaveThreadBinding { row, reply } => {
            report(reply, ch::save_thread_binding(conn, &row));
        }
        DbCommand::LoadConversation {
            conversation_id,
            reply,
        } => {
            report(reply, ch::load_conversation(conn, &conversation_id));
        }
        DbCommand::SaveConversation { row, reply } => {
            report(reply, ch::save_conversation(conn, &row));
        }
        DbCommand::LoadPollOffset { channel_uid, reply } => {
            report(reply, ch::load_poll_offset(conn, &channel_uid));
        }
        DbCommand::SavePollOffset {
            channel_uid,
            last_update_id,
            reply,
        } => {
            report(
                reply,
                ch::save_poll_offset(conn, &channel_uid, last_update_id),
            );
        }
        DbCommand::RecordReply { row, reply } => {
            report(reply, ch::record_reply(conn, &row));
        }
        DbCommand::RecentReplies {
            channel_uid,
            chat_id,
            limit,
            reply,
        } => {
            report(
                reply,
                ch::recent_replies(conn, &channel_uid, &chat_id, limit),
            );
        }
        DbCommand::InsertThreadHistory { row, reply } => {
            report(reply, ch::insert_thread_history(conn, &row));
        }
        DbCommand::ListThreadHistory {
            channel_uid,
            chat_id,
            thread_id,
            reply,
        } => {
            report(
                reply,
                ch::list_thread_history(conn, &channel_uid, &chat_id, &thread_id),
            );
        }
        DbCommand::DeleteChannelData { channel_uid, reply } => {
            report(reply, ch::delete_channel_data(conn, &channel_uid));
        }
        DbCommand::LoadThreadCursor {
            channel_uid,
            chat_id,
            thread_id,
            conversation_id,
            reply,
        } => {
            report(
                reply,
                ch::load_thread_cursor(conn, &channel_uid, &chat_id, &thread_id, &conversation_id),
            );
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
            report(
                reply,
                ch::save_thread_cursor(
                    conn,
                    &channel_uid,
                    &chat_id,
                    &thread_id,
                    &conversation_id,
                    &last_message_id,
                    last_message_at,
                ),
            );
        }
        DbCommand::PlaceForConversation {
            conversation_id,
            reply,
        } => {
            report(reply, ch::place_for_conversation(conn, &conversation_id));
        }
        DbCommand::PruneOlderThan { cutoff, reply } => {
            report(reply, prune_old_data(conn, cutoff));
        }
        DbCommand::Approval(cmd) => crate::sqlite_approvals::handle_writer(conn, cmd),
        DbCommand::Shutdown(_) => {}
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
