//! ApprovalService state machine: idempotent enqueue, resolve/grant signing, verify and consume.

use std::sync::atomic::AtomicU64;
use std::sync::{Arc, RwLock};

use axrel_domain::KeySet;
use axrel_domain::{ApprovalKind, PresenceGrant, sign_presence_grant, verify_presence_grant};
use axrel_infra::bindings_store::BindingsStore;
use axrel_infra::sqlite::AuditRecord;
use axrel_infra::sqlite_approvals::ApprovalRow;

use crate::approvals::{
    ApprovalError, ApprovalService, PendingApprovalSnapshot, VerifyApprovalResponse, now_unix,
};

impl ApprovalService {
    #[must_use]
    pub fn new(db: axrel_infra::sqlite::RunsDb, keys: Arc<RwLock<KeySet>>) -> Self {
        let seal = crate::approval_seal::ApprovalSealStore::new(None, Arc::clone(&keys));
        Self {
            db,
            keys,
            bindings: None,
            seal,
            seq: AtomicU64::new(1),
            notify: tokio::sync::Notify::new(),
        }
    }

    #[must_use]
    pub fn with_policy_dir(mut self, policy_dir: std::path::PathBuf) -> Self {
        self.seal = crate::approval_seal::ApprovalSealStore::new(
            Some(policy_dir.join("approvals.sealed.json")),
            Arc::clone(&self.keys),
        );
        self
    }

    pub fn reseal_store(&self) -> Result<(), String> {
        self.seal.reseal()
    }

    #[must_use]
    pub fn is_pending_sealed(&self, row: &ApprovalRow) -> bool {
        self.seal.verify_pending(row)
    }

    #[must_use]
    pub fn with_bindings(mut self, bindings: Arc<BindingsStore>) -> Self {
        self.bindings = Some(bindings);
        self
    }

    pub async fn get(&self, id: &str) -> Result<Option<ApprovalRow>, ApprovalError> {
        self.db
            .get_approval(id)
            .await
            .map_err(|e| ApprovalError::Storage(e.to_string()))
    }

    pub async fn list_pending(&self) -> Result<Vec<ApprovalRow>, ApprovalError> {
        let rows = self
            .db
            .list_pending_approvals(now_unix())
            .await
            .map_err(|e| ApprovalError::Storage(e.to_string()))?;
        Ok(rows
            .into_iter()
            .filter(|row| self.seal.verify_pending(row))
            .collect())
    }

    pub async fn resolve(
        &self,
        id: &str,
        approved: bool,
        resolved_by: &str,
        expected: Option<&PendingApprovalSnapshot>,
    ) -> Result<ApprovalRow, ApprovalError> {
        let now = now_unix();
        let Some(row) = self
            .db
            .get_approval(id)
            .await
            .map_err(|e| ApprovalError::Storage(e.to_string()))?
        else {
            return Err(ApprovalError::NotFound(id.to_owned()));
        };
        if row.status != "pending" {
            return Err(ApprovalError::AlreadyResolved);
        }
        if now >= row.expires_at {
            let _ = self.db.list_pending_approvals(now).await;
            return Err(ApprovalError::Expired);
        }
        if let Some(snapshot) = expected
            && !snapshot.matches(&row)
        {
            return Err(ApprovalError::PendingChanged);
        }
        if !self.seal.verify_pending(&row) {
            return Err(ApprovalError::PendingChanged);
        }
        let grant_json = if approved {
            let kind = ApprovalKind::parse(&row.kind).unwrap_or(ApprovalKind::ExternalR3);
            let keys = self
                .keys
                .read()
                .map_err(|_| ApprovalError::Storage("key lock poisoned".to_owned()))?;
            let grant = sign_presence_grant(
                &keys,
                &row.id,
                kind,
                &row.target_digest,
                row.nonce.as_deref().unwrap_or(""),
                row.expires_at.max(0) as u64,
            )
            .map_err(|e| ApprovalError::Storage(e.to_string()))?;
            Some(serde_json::to_string(&grant).unwrap_or_default())
        } else {
            None
        };
        let updated = self
            .db
            .resolve_approval(id, approved, resolved_by, grant_json, now)
            .await
            .map_err(|e| ApprovalError::Storage(e.to_string()))?;
        let Some(updated) = updated else {
            return match self.db.get_approval(id).await {
                Ok(Some(current)) if current.status == "expired" || now >= current.expires_at => {
                    Err(ApprovalError::Expired)
                }
                Ok(Some(_)) => Err(ApprovalError::AlreadyResolved),
                Ok(None) => Err(ApprovalError::NotFound(id.to_owned())),
                Err(err) => Err(ApprovalError::Storage(err.to_string())),
            };
        };
        let expected_status = if approved { "approved" } else { "denied" };
        if updated.status != expected_status {
            return Err(ApprovalError::AlreadyResolved);
        }
        self.seal.clear_pending(id, now);
        if approved {
            self.seal
                .record_issued_this_boot(&updated.id, updated.nonce.as_deref().unwrap_or(""));
        }
        self.notify.notify_waiters();
        if approved
            && updated.kind == ApprovalKind::SecretDestinationBinding.as_str()
            && let Some(bindings) = &self.bindings
            && !updated.env.is_empty()
            && !updated.tool.is_empty()
        {
            if updated.tool == "local_process" || updated.tool.starts_with("local_process:") {
                let ttl = std::env::var("AXREL_LOCAL_PROCESS_TTL_SECS")
                    .ok()
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(900)
                    .max(1);
                bindings
                    .grant_with_ttl(&updated.env, &updated.tool, ttl)
                    .map_err(|err| ApprovalError::Storage(err.to_string()))?;
            } else {
                bindings
                    .grant(&updated.env, &updated.tool)
                    .map_err(|err| ApprovalError::Storage(err.to_string()))?;
            }
        }
        let _ = self.db.record_audit(AuditRecord {
            actor: resolved_by.to_owned(),
            action: if approved {
                "approval.approved".to_owned()
            } else {
                "approval.denied".to_owned()
            },
            target: updated.tool.clone(),
            outcome: updated.id.clone(),
            detail: updated.target_digest.clone(),
        });
        Ok(updated)
    }

    pub async fn verify(
        &self,
        id: &str,
        grant: &PresenceGrant,
        target_digest: &str,
        nonce: Option<&str>,
        consume: bool,
    ) -> VerifyApprovalResponse {
        let now = now_unix();
        let row = self.db.get_approval(id).await.ok().flatten();
        let Some(row) = row else {
            return invalid("not_found", None, "missing", 0, false);
        };
        let status = row.status.clone();
        let bk = row.business_key;
        let exp = row.expires_at;
        if status != "approved" {
            return invalid("not_approved", bk, &status, exp, false);
        }
        if grant.approval_id != row.id {
            return invalid("approval_id_mismatch", bk, &status, exp, false);
        }
        if grant.target_digest != row.target_digest || row.target_digest != target_digest {
            return invalid("digest_mismatch", bk, &status, exp, false);
        }
        if let Some(expected_nonce) = nonce
            && grant.nonce != expected_nonce
        {
            return invalid("nonce_mismatch", bk, &status, exp, false);
        }
        if let Some(row_nonce) = row.nonce.as_deref()
            && grant.nonce != row_nonce
        {
            return invalid("nonce_mismatch", bk, &status, exp, false);
        }
        match ApprovalKind::parse(&row.kind) {
            Some(kind) if kind == grant.kind => {}
            _ => return invalid("kind_mismatch", bk, &status, exp, false),
        }
        if now_secs_u64(now) > grant.expires_at {
            return invalid("expired", bk, &status, exp, false);
        }
        let verify_result = {
            let keys = self
                .keys
                .read()
                .map_err(|_| invalid("key_unavailable", bk.clone(), &status, exp, false));
            match keys {
                Ok(keys) => verify_presence_grant(&keys, grant, target_digest, now_secs_u64(now)),
                Err(resp) => return resp,
            }
        };
        if let Err(err) = verify_result {
            let reason = match err {
                axrel_domain::GrantError::Expired => "expired",
                axrel_domain::GrantError::DigestMismatch => "digest_mismatch",
                axrel_domain::GrantError::InvalidSignature => "invalid_signature",
            };
            return invalid(reason, bk, &status, exp, false);
        }
        if !self.seal.was_issued_this_boot(id, &grant.nonce) {
            return invalid("grant_not_active_in_boot", bk, &status, exp, true);
        }
        if consume {
            match self.seal.try_mark_consumed(id, &grant.nonce, exp, now) {
                Ok(true) => {}
                Ok(false) => return invalid("already_consumed", bk, &status, exp, true),
                Err(_) => return invalid("approval_seal_error", bk, &status, exp, false),
            }
            match self.db.consume_approval_grant(id, now).await {
                Ok(true) => VerifyApprovalResponse {
                    valid: true,
                    reason: None,
                    business_key: bk,
                    status,
                    expires_at: exp,
                    consumed: true,
                },
                _ => invalid("already_consumed", bk, &status, exp, true),
            }
        } else {
            VerifyApprovalResponse {
                valid: true,
                reason: None,
                business_key: bk,
                status,
                expires_at: exp,
                consumed: row.consumed_at.is_some() || self.seal.is_consumed(id, &grant.nonce),
            }
        }
    }

    pub async fn check_and_consume_for_call(
        &self,
        id: &str,
        target_digest: &str,
    ) -> Result<(), String> {
        let now = now_unix();
        let row = self
            .db
            .get_approval(id)
            .await
            .ok()
            .flatten()
            .ok_or_else(|| "approval not found".to_owned())?;
        if row.kind != ApprovalKind::DestructiveToolCall.as_str() {
            return Err("approval kind is not destructive_tool_call".to_owned());
        }
        if row.status != "approved" {
            return Err("approval is not approved".to_owned());
        }
        if row.target_digest != target_digest {
            return Err("approval digest does not match this call".to_owned());
        }
        if row.consumed_at.is_some() {
            return Err("approval grant already consumed".to_owned());
        }
        if now > row.expires_at {
            return Err("approval expired".to_owned());
        }
        let grant_json = row
            .grant_json
            .as_deref()
            .ok_or_else(|| "approval grant is missing".to_owned())?;
        let grant: PresenceGrant = serde_json::from_str(grant_json)
            .map_err(|_| "approval grant is malformed".to_owned())?;
        if grant.approval_id != row.id || grant.kind != ApprovalKind::DestructiveToolCall {
            return Err("approval grant does not match approval row".to_owned());
        }
        if grant.nonce != row.nonce.as_deref().unwrap_or("") {
            return Err("approval grant nonce mismatch".to_owned());
        }
        {
            let keys = self
                .keys
                .read()
                .map_err(|_| "approval key unavailable".to_owned())?;
            verify_presence_grant(&keys, &grant, target_digest, now_secs_u64(now)).map_err(
                |err| {
                    match err {
                        axrel_domain::GrantError::Expired => "approval grant expired",
                        axrel_domain::GrantError::DigestMismatch => {
                            "approval grant digest mismatch"
                        }
                        axrel_domain::GrantError::InvalidSignature => {
                            "approval grant signature invalid"
                        }
                    }
                    .to_owned()
                },
            )?;
        }
        if !self.seal.was_issued_this_boot(id, &grant.nonce) {
            return Err("approval grant is not active in the current daemon session".to_owned());
        }
        match self
            .seal
            .try_mark_consumed(id, &grant.nonce, row.expires_at, now)
        {
            Ok(true) => {}
            Ok(false) => return Err("approval grant already consumed".to_owned()),
            Err(err) => return Err(err),
        }
        match self.db.consume_approval_grant(id, now).await {
            Ok(true) => Ok(()),
            _ => Err("approval grant already consumed or expired".to_owned()),
        }
    }
}

fn now_secs_u64(now: i64) -> u64 {
    u64::try_from(now).unwrap_or(0)
}

fn invalid(
    reason: &str,
    business_key: Option<String>,
    status: &str,
    expires_at: i64,
    consumed: bool,
) -> VerifyApprovalResponse {
    VerifyApprovalResponse {
        valid: false,
        reason: Some(reason.to_owned()),
        business_key,
        status: status.to_owned(),
        expires_at,
        consumed,
    }
}
