//! ApprovalService state machine: idempotent enqueue, resolve/grant signing, verify and consume.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use coffer_domain::KeySet;
use coffer_domain::{ApprovalKind, PresenceGrant, sign_presence_grant, verify_presence_grant};
use coffer_infra::bindings_store::BindingsStore;
use coffer_infra::sqlite::AuditRecord;
use coffer_infra::sqlite_approvals::ApprovalRow;

use crate::approvals::{
    ApprovalDetailView, ApprovalError, ApprovalService, NewApproval, VerifyApprovalResponse,
    now_unix,
};

impl ApprovalService {
    #[must_use]
    pub fn new(db: coffer_infra::sqlite::RunsDb, keys: Arc<RwLock<KeySet>>) -> Self {
        Self {
            db,
            keys,
            bindings: None,
            seq: AtomicU64::new(1),
        }
    }

    #[must_use]
    pub fn with_bindings(mut self, bindings: Arc<BindingsStore>) -> Self {
        self.bindings = Some(bindings);
        self
    }

    fn next_id(&self) -> String {
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        format!("apr-{n}")
    }

    pub fn to_detail(row: &ApprovalRow) -> ApprovalDetailView {
        let grant = row
            .grant_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<PresenceGrant>(raw).ok());
        ApprovalDetailView {
            id: row.id.clone(),
            kind: row.kind.clone(),
            business_key: row.business_key.clone(),
            actor: row.actor.clone(),
            tool: row.tool.clone(),
            env: row.env.clone(),
            summary: row.summary.clone(),
            target_digest: row.target_digest.clone(),
            nonce: row.nonce.clone(),
            status: row.status.clone(),
            created_at: row.created_at,
            expires_at: row.expires_at,
            resolved_at: row.resolved_at,
            resolved_by: row.resolved_by.clone(),
            grant,
            consumed_at: row.consumed_at,
        }
    }

    pub async fn enqueue(&self, input: NewApproval) -> Result<(ApprovalRow, bool), ApprovalError> {
        let now = now_unix();
        let ttl = input.ttl_secs.clamp(1, 1800);
        let mut business_key = input.business_key;
        if input.kind == ApprovalKind::DestructiveToolCall && business_key.is_none() {
            if let Ok(Some(existing)) = self
                .db
                .find_pending_approval_by_digest(&input.target_digest, now)
                .await
            {
                return Ok((existing, false));
            }
        }
        let mut id = self.next_id();
        for _ in 0..32 {
            if self.db.get_approval(&id).await.ok().flatten().is_none() {
                break;
            }
            id = self.next_id();
        }
        if input.kind != ApprovalKind::DestructiveToolCall && business_key.is_none() {
            business_key = Some(format!("auto:{id}"));
        }
        let row = ApprovalRow {
            id,
            kind: input.kind.as_str().to_owned(),
            business_key,
            actor: input.actor,
            tool: input.tool,
            env: input.env,
            summary: input.summary,
            target_digest: input.target_digest,
            nonce: input.nonce,
            status: "pending".to_owned(),
            created_at: now,
            expires_at: now.saturating_add(ttl),
            ..Default::default()
        };
        self.db
            .enqueue_approval(row)
            .await
            .map_err(|err| match err {
                coffer_infra::sqlite::DbError::ApprovalQueueFull => ApprovalError::QueueFull,
                other => ApprovalError::Storage(other.to_string()),
            })
    }

    pub async fn get(&self, id: &str) -> Result<Option<ApprovalRow>, ApprovalError> {
        let _ = self.db.list_pending_approvals(now_unix()).await;
        self.db
            .get_approval(id)
            .await
            .map_err(|e| ApprovalError::Storage(e.to_string()))
    }

    pub async fn list_pending(&self) -> Result<Vec<ApprovalRow>, ApprovalError> {
        self.db
            .list_pending_approvals(now_unix())
            .await
            .map_err(|e| ApprovalError::Storage(e.to_string()))
    }

    pub async fn resolve(
        &self,
        id: &str,
        approved: bool,
        resolved_by: &str,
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
        if now > row.expires_at {
            let _ = self.db.list_pending_approvals(now).await;
            return Err(ApprovalError::Expired);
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
            return Err(ApprovalError::Expired);
        };
        if approved
            && updated.kind == ApprovalKind::SecretDestinationBinding.as_str()
            && let Some(bindings) = &self.bindings
            && !updated.env.is_empty()
            && !updated.tool.is_empty()
        {
            let _ = bindings.grant(&updated.env, &updated.tool);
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
        if status != "approved" {
            return invalid(
                "not_approved",
                row.business_key,
                &status,
                row.expires_at,
                false,
            );
        }
        if grant.approval_id != row.id {
            return invalid(
                "approval_id_mismatch",
                row.business_key,
                &status,
                row.expires_at,
                false,
            );
        }
        if grant.target_digest != row.target_digest || row.target_digest != target_digest {
            return invalid(
                "digest_mismatch",
                row.business_key,
                &status,
                row.expires_at,
                false,
            );
        }
        if let Some(expected_nonce) = nonce {
            if grant.nonce != expected_nonce {
                return invalid(
                    "nonce_mismatch",
                    row.business_key,
                    &status,
                    row.expires_at,
                    false,
                );
            }
        }
        if let Some(row_nonce) = row.nonce.as_deref() {
            if grant.nonce != row_nonce {
                return invalid(
                    "nonce_mismatch",
                    row.business_key,
                    &status,
                    row.expires_at,
                    false,
                );
            }
        }
        match ApprovalKind::parse(&row.kind) {
            Some(kind) if kind == grant.kind => {}
            _ => {
                return invalid(
                    "kind_mismatch",
                    row.business_key,
                    &status,
                    row.expires_at,
                    false,
                );
            }
        }
        if now_secs_u64(now) > grant.expires_at {
            return invalid("expired", row.business_key, &status, row.expires_at, false);
        }
        let verify_result = {
            let keys = self.keys.read().map_err(|_| {
                invalid(
                    "key_unavailable",
                    row.business_key.clone(),
                    &status,
                    row.expires_at,
                    false,
                )
            });
            match keys {
                Ok(keys) => verify_presence_grant(&keys, grant, target_digest, now_secs_u64(now)),
                Err(resp) => return resp,
            }
        };
        if let Err(err) = verify_result {
            let reason = match err {
                coffer_domain::GrantError::Expired => "expired",
                coffer_domain::GrantError::DigestMismatch => "digest_mismatch",
                coffer_domain::GrantError::InvalidSignature => "invalid_signature",
            };
            return invalid(reason, row.business_key, &status, row.expires_at, false);
        }
        if consume {
            match self.db.consume_approval_grant(id, now).await {
                Ok(true) => VerifyApprovalResponse {
                    valid: true,
                    reason: None,
                    business_key: row.business_key,
                    status,
                    expires_at: row.expires_at,
                    consumed: true,
                },
                _ => invalid(
                    "already_consumed",
                    row.business_key,
                    &status,
                    row.expires_at,
                    true,
                ),
            }
        } else {
            VerifyApprovalResponse {
                valid: true,
                reason: None,
                business_key: row.business_key,
                status,
                expires_at: row.expires_at,
                consumed: row.consumed_at.is_some(),
            }
        }
    }

    #[allow(dead_code)]
    pub async fn resolve_from_channel(
        &self,
        id: &str,
        approved: bool,
        channel_actor: &str,
    ) -> Result<ApprovalRow, ApprovalError> {
        let actor = if channel_actor.starts_with("seatalk") || channel_actor.starts_with("telegram")
        {
            channel_actor.to_owned()
        } else {
            format!("channel:{channel_actor}")
        };
        self.resolve(id, approved, &actor).await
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
