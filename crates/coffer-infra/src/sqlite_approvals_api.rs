//! `RunsDb` approval & provider health API methods (single-writer commands).

use std::sync::mpsc;

use crate::sqlite::{DbError, RunsDb};
use crate::sqlite_approvals::{ApprovalCommand, ApprovalRow, HealthTuple};

impl RunsDb {
    pub fn enqueue_approval(&self, row: ApprovalRow) -> Result<(ApprovalRow, bool), DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(crate::sqlite::DbCommand::Approval(
                ApprovalCommand::Enqueue {
                    row: Box::new(row),
                    reply: reply_tx,
                },
            ))
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn get_approval(&self, id: &str) -> Result<Option<ApprovalRow>, DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(crate::sqlite::DbCommand::Approval(ApprovalCommand::Get {
                id: id.to_owned(),
                reply: reply_tx,
            }))
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn list_pending_approvals(&self, now: i64) -> Result<Vec<ApprovalRow>, DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(crate::sqlite::DbCommand::Approval(
                ApprovalCommand::ListPending {
                    now,
                    reply: reply_tx,
                },
            ))
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn resolve_approval(
        &self,
        id: &str,
        approved: bool,
        resolved_by: &str,
        grant_json: Option<String>,
        now: i64,
    ) -> Result<Option<ApprovalRow>, DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(crate::sqlite::DbCommand::Approval(
                ApprovalCommand::Resolve {
                    id: id.to_owned(),
                    approved,
                    resolved_by: resolved_by.to_owned(),
                    grant_json,
                    now,
                    reply: reply_tx,
                },
            ))
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn consume_approval_grant(&self, id: &str, now: i64) -> Result<bool, DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(crate::sqlite::DbCommand::Approval(
                ApprovalCommand::Consume {
                    id: id.to_owned(),
                    now,
                    reply: reply_tx,
                },
            ))
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn find_pending_approval_by_digest(
        &self,
        digest: &str,
        now: i64,
    ) -> Result<Option<ApprovalRow>, DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(crate::sqlite::DbCommand::Approval(
                ApprovalCommand::FindPendingByDigest {
                    digest: digest.to_owned(),
                    now,
                    reply: reply_tx,
                },
            ))
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_provider_health(
        &self,
        provider: &str,
        status: &str,
        checked_at: i64,
        since: i64,
        source: &str,
        latency_ms: Option<i64>,
        message: &str,
    ) -> Result<(), DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(crate::sqlite::DbCommand::Approval(
                ApprovalCommand::UpsertHealth {
                    provider: provider.to_owned(),
                    status: status.to_owned(),
                    checked_at,
                    since,
                    source: source.to_owned(),
                    latency_ms,
                    message: message.to_owned(),
                    reply: reply_tx,
                },
            ))
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn load_provider_health(&self) -> Result<Vec<HealthTuple>, DbError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(crate::sqlite::DbCommand::Approval(
                ApprovalCommand::LoadHealth { reply: reply_tx },
            ))
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approvals_enqueue_idempotent_resolve_and_consume_once() {
        let dir = std::env::temp_dir().join(format!("coffer-appr-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = RunsDb::open(&dir.join("runs.db")).unwrap();
        let row = ApprovalRow {
            id: "apr-1".to_owned(),
            kind: "external_r3".to_owned(),
            business_key: Some("rel:1".to_owned()),
            actor: "work".to_owned(),
            tool: "deploy".to_owned(),
            env: "live".to_owned(),
            summary: "deploy".to_owned(),
            target_digest: "abc".to_owned(),
            nonce: Some("n1".to_owned()),
            status: "pending".to_owned(),
            created_at: 100,
            expires_at: 400,
            ..Default::default()
        };
        let (created, is_new) = db.enqueue_approval(row.clone()).unwrap();
        assert!(is_new && created.id == "apr-1");
        let mut dup = row.clone();
        dup.id = "apr-2".to_owned();
        let (existing, is_new2) = db.enqueue_approval(dup).unwrap();
        assert!(!is_new2 && existing.id == "apr-1");
        let resolved = db
            .resolve_approval("apr-1", true, "tty", Some("{\"ok\":true}".to_owned()), 110)
            .unwrap()
            .unwrap();
        assert_eq!(resolved.status, "approved");
        assert!(db.consume_approval_grant("apr-1", 120).unwrap());
        assert!(!db.consume_approval_grant("apr-1", 121).unwrap());
        db.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
