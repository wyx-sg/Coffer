//! `RunsDb` approval & provider health API methods (single-writer commands).

use crate::sqlite::{DbCommand, DbError, RunsDb};
use crate::sqlite_approvals::{ApprovalCommand, ApprovalRow, HealthTuple};

impl RunsDb {
    pub async fn enqueue_approval(&self, row: ApprovalRow) -> Result<(ApprovalRow, bool), DbError> {
        self.send(|reply| {
            DbCommand::Approval(ApprovalCommand::Enqueue {
                row: Box::new(row),
                reply,
            })
        })
        .await
    }

    pub async fn get_approval(&self, id: &str) -> Result<Option<ApprovalRow>, DbError> {
        let id = id.to_owned();
        self.send(|reply| DbCommand::Approval(ApprovalCommand::Get { id, reply }))
            .await
    }

    pub async fn list_pending_approvals(&self, now: i64) -> Result<Vec<ApprovalRow>, DbError> {
        self.send(|reply| DbCommand::Approval(ApprovalCommand::ListPending { now, reply }))
            .await
    }

    pub async fn resolve_approval(
        &self,
        id: &str,
        approved: bool,
        resolved_by: &str,
        grant_json: Option<String>,
        now: i64,
    ) -> Result<Option<ApprovalRow>, DbError> {
        let (id, resolved_by) = (id.to_owned(), resolved_by.to_owned());
        self.send(|reply| {
            DbCommand::Approval(ApprovalCommand::Resolve {
                id,
                approved,
                resolved_by,
                grant_json,
                now,
                reply,
            })
        })
        .await
    }

    pub async fn consume_approval_grant(&self, id: &str, now: i64) -> Result<bool, DbError> {
        let id = id.to_owned();
        self.send(|reply| DbCommand::Approval(ApprovalCommand::Consume { id, now, reply }))
            .await
    }

    pub async fn find_pending_approval_by_digest(
        &self,
        digest: &str,
        now: i64,
    ) -> Result<Option<ApprovalRow>, DbError> {
        let digest = digest.to_owned();
        self.send(|reply| {
            DbCommand::Approval(ApprovalCommand::FindPendingByDigest { digest, now, reply })
        })
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_provider_health(
        &self,
        provider: &str,
        status: &str,
        checked_at: i64,
        since: i64,
        source: &str,
        latency_ms: Option<i64>,
        message: &str,
    ) -> Result<(), DbError> {
        let (provider, status, source, message) = (
            provider.to_owned(),
            status.to_owned(),
            source.to_owned(),
            message.to_owned(),
        );
        self.send(|reply| {
            DbCommand::Approval(ApprovalCommand::UpsertHealth {
                provider,
                status,
                checked_at,
                since,
                source,
                latency_ms,
                message,
                reply,
            })
        })
        .await
    }

    pub async fn load_provider_health(&self) -> Result<Vec<HealthTuple>, DbError> {
        self.send(|reply| DbCommand::Approval(ApprovalCommand::LoadHealth { reply }))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn approvals_enqueue_idempotent_resolve_and_consume_once() {
        let dir = std::env::temp_dir().join(format!("coffer-appr-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = RunsDb::open(&dir.join("runs.db")).unwrap();
        let row = ApprovalRow {
            id: "apr-1".to_owned(),
            kind: "external_r3".to_owned(),
            business_key: Some("rel:1".to_owned()),
            actor: "external".to_owned(),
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
        let (created, is_new) = db.enqueue_approval(row.clone()).await.unwrap();
        assert!(is_new && created.id == "apr-1");
        let mut dup = row.clone();
        dup.id = "apr-2".to_owned();
        let (existing, is_new2) = db.enqueue_approval(dup).await.unwrap();
        assert!(!is_new2 && existing.id == "apr-1");
        let resolved = db
            .resolve_approval("apr-1", true, "tty", Some("{\"ok\":true}".to_owned()), 110)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(resolved.status, "approved");
        assert!(db.consume_approval_grant("apr-1", 120).await.unwrap());
        assert!(!db.consume_approval_grant("apr-1", 121).await.unwrap());
        db.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
