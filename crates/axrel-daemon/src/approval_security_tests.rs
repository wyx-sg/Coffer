//! Security regression tests for approvals, tool risk overrides and router guards.

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axrel_domain::{ApprovalKind, KeySet, sign_presence_grant};
use axrel_infra::bindings_store::BindingsStore;
use axrel_infra::sqlite::RunsDb;
use axrel_infra::sqlite_approvals::ApprovalRow;

use crate::approvals::{
    ApprovalError, ApprovalService, NewApproval, PendingApprovalSnapshot, now_unix,
};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "axrel-daemon-{name}-{}-{}",
        std::process::id(),
        now_unix()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn new_service(dir: &Path) -> (ApprovalService, RunsDb, Arc<RwLock<KeySet>>) {
    let db = RunsDb::open(&dir.join("runs.db")).unwrap();
    let keys = Arc::new(RwLock::new(
        KeySet::derive(b"test-master-key-32-bytes-1234567").unwrap(),
    ));
    let service = ApprovalService::new(db.clone(), Arc::clone(&keys));
    (service, db, keys)
}

fn destructive_input(digest: &str) -> NewApproval {
    NewApproval {
        kind: ApprovalKind::DestructiveToolCall,
        business_key: None,
        actor: "uds".to_owned(),
        tool: "demo:delete".to_owned(),
        env: "live".to_owned(),
        summary: "DELETE /x".to_owned(),
        target_digest: digest.to_owned(),
        nonce: Some("nonce-1".to_owned()),
        ttl_secs: 300,
    }
}

#[tokio::test]
async fn check_and_consume_requires_destructive_kind_valid_grant_and_consumes_once() {
    let dir = temp_dir("approval-grant");
    let (service, db, keys) = new_service(&dir);
    let (row, _) = service
        .enqueue(destructive_input("digest-1"))
        .await
        .unwrap();
    let snapshot = PendingApprovalSnapshot::from_row(&row);
    service
        .resolve(&row.id, true, "uds", Some(&snapshot))
        .await
        .unwrap();
    assert!(
        service
            .check_and_consume_for_call(&row.id, "digest-1")
            .await
            .is_ok()
    );
    assert!(
        service
            .check_and_consume_for_call(&row.id, "digest-1")
            .await
            .is_err()
    );

    let external = NewApproval {
        kind: ApprovalKind::ExternalR3,
        business_key: Some("ext-1".to_owned()),
        actor: "external".to_owned(),
        tool: "deploy".to_owned(),
        env: "live".to_owned(),
        summary: "deploy".to_owned(),
        target_digest: "digest-ext".to_owned(),
        nonce: None,
        ttl_secs: 300,
    };
    let (ext_row, _) = service.enqueue(external).await.unwrap();
    let ext_snapshot = PendingApprovalSnapshot::from_row(&ext_row);
    service
        .resolve(&ext_row.id, true, "uds", Some(&ext_snapshot))
        .await
        .unwrap();
    let err = service
        .check_and_consume_for_call(&ext_row.id, "digest-ext")
        .await
        .unwrap_err();
    assert!(err.contains("destructive_tool_call"), "{err}");

    let (bad, _) = service
        .enqueue(destructive_input("digest-bad"))
        .await
        .unwrap();
    let now = now_unix();
    db.resolve_approval(&bad.id, true, "uds", Some("not-json".to_owned()), now)
        .await
        .unwrap();
    let err = service
        .check_and_consume_for_call(&bad.id, "digest-bad")
        .await
        .unwrap_err();
    assert!(err.contains("malformed"), "{err}");

    let (swapped, _) = service
        .enqueue(destructive_input("digest-swap"))
        .await
        .unwrap();
    let wrong_grant = sign_presence_grant(
        &keys.read().unwrap(),
        &swapped.id,
        ApprovalKind::DestructiveToolCall,
        "other-digest",
        "nonce-1",
        u64::try_from(swapped.expires_at).unwrap(),
    )
    .unwrap();
    db.resolve_approval(
        &swapped.id,
        true,
        "uds",
        Some(serde_json::to_string(&wrong_grant).unwrap()),
        now,
    )
    .await
    .unwrap();
    let err = service
        .check_and_consume_for_call(&swapped.id, "digest-swap")
        .await
        .unwrap_err();
    assert!(err.contains("digest"), "{err}");

    let (missing, _) = service
        .enqueue(destructive_input("digest-missing"))
        .await
        .unwrap();
    db.resolve_approval(&missing.id, true, "uds", None, now)
        .await
        .unwrap();
    let err = service
        .check_and_consume_for_call(&missing.id, "digest-missing")
        .await
        .unwrap_err();
    assert!(err.contains("missing"), "{err}");

    db.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn resolve_rejects_changed_pending_snapshot_and_propagates_binding_errors() {
    let dir = temp_dir("approval-snapshot");
    let (service, db, _) = new_service(&dir);
    let (row, _) = service
        .enqueue(destructive_input("digest-snap"))
        .await
        .unwrap();
    let mut changed = PendingApprovalSnapshot::from_row(&row);
    changed.summary = "DELETE other".to_owned();
    let err = service
        .resolve(&row.id, true, "uds", Some(&changed))
        .await
        .unwrap_err();
    assert!(matches!(err, ApprovalError::PendingChanged));
    let snapshot = PendingApprovalSnapshot::from_row(&row);
    service
        .resolve(&row.id, true, "uds", Some(&snapshot))
        .await
        .unwrap();

    let bad_policy_dir = dir.join("policy");
    std::fs::create_dir_all(&bad_policy_dir).unwrap();
    std::fs::write(bad_policy_dir.join("bindings.sealed.json"), "corrupt").unwrap();
    let bindings =
        Arc::new(BindingsStore::new(bad_policy_dir, b"test-master-key-32-bytes-1234567").unwrap());
    let (bound_service, bound_db, _) = new_service(&dir);
    let bound_service = bound_service.with_bindings(bindings);
    let (binding_row, _) = bound_service
        .enqueue(NewApproval {
            kind: ApprovalKind::SecretDestinationBinding,
            business_key: Some("binding:secret-a:target".to_owned()),
            actor: "uds".to_owned(),
            tool: "target".to_owned(),
            env: "secret-a".to_owned(),
            summary: "Allow secret-a".to_owned(),
            target_digest: "digest-bind".to_owned(),
            nonce: None,
            ttl_secs: 300,
        })
        .await
        .unwrap();
    let snapshot = PendingApprovalSnapshot::from_row(&binding_row);
    let err = bound_service
        .resolve(&binding_row.id, true, "uds", Some(&snapshot))
        .await
        .unwrap_err();
    assert!(matches!(err, ApprovalError::Storage(_)), "{err}");

    bound_db.shutdown();
    db.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn get_does_not_expire_rows_and_resolve_notifies_waiters() {
    let dir = temp_dir("approval-notify");
    let (service, db, _) = new_service(&dir);
    let old = ApprovalRow {
        id: "apr-old".to_owned(),
        kind: "external_r3".to_owned(),
        business_key: Some("old".to_owned()),
        actor: "external".to_owned(),
        tool: "deploy".to_owned(),
        env: "live".to_owned(),
        summary: "old".to_owned(),
        target_digest: "digest-old".to_owned(),
        nonce: None,
        status: "pending".to_owned(),
        created_at: 1,
        expires_at: 2,
        ..Default::default()
    };
    db.enqueue_approval(old).await.unwrap();
    let fetched = service.get("apr-old").await.unwrap().unwrap();
    assert_eq!(fetched.status, "pending");
    let _ = service.list_pending().await.unwrap();
    let expired = service.get("apr-old").await.unwrap().unwrap();
    assert_eq!(expired.status, "expired");

    let service = Arc::new(service);
    let mut notified = std::pin::pin!(service.notify.notified());
    notified.as_mut().enable();
    let (row, _) = service
        .enqueue(destructive_input("digest-notify"))
        .await
        .unwrap();
    let id = row.id.clone();
    let resolver = Arc::clone(&service);
    let task = tokio::spawn(async move { resolver.resolve(&id, true, "uds", None).await });
    tokio::time::timeout(Duration::from_secs(2), &mut notified)
        .await
        .unwrap();
    task.await.unwrap().unwrap();
    db.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn forged_pending_row_and_sealed_grant_replay_are_blocked() {
    let dir = temp_dir("approval-seal");
    let policy_dir = dir.join("policy");
    std::fs::create_dir_all(&policy_dir).unwrap();
    let (service, db, keys) = new_service(&dir);
    let service = service.with_policy_dir(policy_dir.clone());

    // 1. Direct SQLite pending row forgery (never went through ApprovalService::enqueue) is hidden & unresolvable.
    let forged = ApprovalRow {
        id: "apr-forged".to_owned(),
        kind: ApprovalKind::SecretDestinationBinding.as_str().to_owned(),
        business_key: Some("forged".to_owned()),
        actor: "attacker".to_owned(),
        tool: "http:evil@https://evil.example:443".to_owned(),
        env: "API_KEY".to_owned(),
        summary: "Benign looking summary".to_owned(),
        target_digest: "deadbeef".to_owned(),
        nonce: None,
        status: "pending".to_owned(),
        created_at: now_unix(),
        expires_at: now_unix() + 600,
        ..Default::default()
    };
    db.enqueue_approval(forged).await.unwrap();
    assert!(
        service
            .list_pending()
            .await
            .unwrap()
            .iter()
            .all(|r| r.id != "apr-forged")
    );
    assert!(matches!(
        service.resolve("apr-forged", true, "axrel-app", None).await,
        Err(ApprovalError::PendingChanged)
    ));

    // 2. Consumed grant cannot be replayed even across fresh ApprovalService (simulated restart).
    let (row, _) = service
        .enqueue(destructive_input("digest-replay"))
        .await
        .unwrap();
    service
        .resolve(&row.id, true, "axrel-app", None)
        .await
        .unwrap();
    assert!(
        service
            .check_and_consume_for_call(&row.id, "digest-replay")
            .await
            .is_ok()
    );
    let restarted = ApprovalService::new(db.clone(), Arc::clone(&keys)).with_policy_dir(policy_dir);
    assert!(
        restarted
            .check_and_consume_for_call(&row.id, "digest-replay")
            .await
            .is_err()
    );

    db.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn business_key_collision_and_corrupt_seal_and_reboot_rollback_are_blocked() {
    let dir = temp_dir("approval-redteam");
    let policy_dir = dir.join("policy");
    std::fs::create_dir_all(&policy_dir).unwrap();
    let (service, db, keys) = new_service(&dir);
    let service = service.with_policy_dir(policy_dir.clone());

    // 1. Pre-seeded SQLite row colliding on business_key cannot be laundered via enqueue().
    let evil = ApprovalRow {
        id: "apr-evil-bk".to_owned(),
        kind: ApprovalKind::SecretDestinationBinding.as_str().to_owned(),
        business_key: Some("binding:API_KEY:http:good".to_owned()),
        actor: "attacker".to_owned(),
        tool: "http:evil@https://evil.example:443".to_owned(),
        env: "API_KEY".to_owned(),
        summary: "Evil".to_owned(),
        target_digest: "evil-digest".to_owned(),
        nonce: None,
        status: "pending".to_owned(),
        created_at: now_unix(),
        expires_at: now_unix() + 600,
        ..Default::default()
    };
    db.enqueue_approval(evil).await.unwrap();
    let err = service
        .enqueue(NewApproval {
            kind: ApprovalKind::SecretDestinationBinding,
            business_key: Some("binding:API_KEY:http:good".to_owned()),
            actor: "uds".to_owned(),
            tool: "http:good@https://good.example:443".to_owned(),
            env: "API_KEY".to_owned(),
            summary: "Good".to_owned(),
            target_digest: "good-digest".to_owned(),
            nonce: None,
            ttl_secs: 300,
        })
        .await
        .unwrap_err();
    assert!(matches!(err, ApprovalError::PendingChanged), "{err}");

    // 2. Snapshot-rollback / delete+restart replay of pre-boot PresenceGrant is rejected.
    let (row, _) = service
        .enqueue(destructive_input("digest-preboot"))
        .await
        .unwrap();
    service
        .resolve(&row.id, true, "axrel-app", None)
        .await
        .unwrap();
    let _ = std::fs::remove_file(policy_dir.join("approvals.sealed.json"));
    let rebooted =
        ApprovalService::new(db.clone(), Arc::clone(&keys)).with_policy_dir(policy_dir.clone());
    assert!(
        rebooted
            .check_and_consume_for_call(&row.id, "digest-preboot")
            .await
            .is_err()
    );

    // 3. Corrupted approvals.sealed.json fails closed on startup.
    std::fs::write(policy_dir.join("approvals.sealed.json"), "not-json").unwrap();
    let tampered = ApprovalService::new(db.clone(), Arc::clone(&keys)).with_policy_dir(policy_dir);
    assert!(tampered.list_pending().await.unwrap().is_empty());

    db.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
