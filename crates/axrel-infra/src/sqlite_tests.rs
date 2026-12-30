use super::*;

#[tokio::test]
async fn single_writer_records_audit_usage_and_sessions() {
    let dir = std::env::temp_dir().join(format!("axrel-db-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = RunsDb::open(&dir.join("runs.db")).unwrap();

    db.record_audit(AuditRecord {
        actor: "cli".to_owned(),
        action: "secret.set".to_owned(),
        target: "secret://demo".to_owned(),
        outcome: "ok".to_owned(),
        detail: String::new(),
    })
    .unwrap();
    assert_eq!(db.list_audit(10).await.unwrap().len(), 1);

    db.record_usage(ProxyUsageRecord {
        provider: "anthropic".to_owned(),
        model: "claude-sonnet".to_owned(),
        input_tokens: 200,
        output_tokens: 100,
        cache_read_tokens: 800,
        cache_write_tokens: 0,
        ttft_ms: Some(120),
        latency_ms: 450,
        status_code: 200,
        connect_error: false,
        task_id: Some("task-test".to_owned()),
        trace_id: "trace-test".to_owned(),
    })
    .unwrap();
    let summary = db.usage_summary(None).await.unwrap();
    assert_eq!(summary.requests, 1);
    assert!((summary.cache_hit_ratio_pct - 80.0).abs() < 0.01);

    db.upsert_session(RemoteSessionItem {
        id: "tg-1".to_owned(),
        source: "telegram".to_owned(),
        agent: "claude".to_owned(),
        native_session_id: "sess-abc".to_owned(),
        cwd: "/tmp".to_owned(),
        title: "Fix bug".to_owned(),
        updated_at: 0,
        place: None,
    })
    .unwrap();
    assert_eq!(
        db.list_sessions(5).await.unwrap()[0].native_session_id,
        "sess-abc"
    );

    db.record_sync_round(crate::sqlite_sync_rounds::SyncRoundRecord {
        id: "r_test".to_owned(),
        started_at: 10,
        ended_at: 20,
        trigger: "manual".to_owned(),
        actor: "cli".to_owned(),
        status: "ok".to_owned(),
        local_before: "aaa".to_owned(),
        remote_before: String::new(),
        result_commit: "bbb".to_owned(),
        pushed: true,
        files_in: 1,
        files_out: 2,
        conflicts_new: 0,
        holds: 0,
        error_code: String::new(),
        detail: "Synced".to_owned(),
        files: vec![crate::sqlite_sync_rounds::SyncRoundFileRecord {
            path: "knowledge/a.md".to_owned(),
            direction: "out".to_owned(),
            change: "M".to_owned(),
        }],
    })
    .await
    .unwrap();

    db.shutdown();
    let conn = rusqlite::Connection::open(dir.join("runs.db")).unwrap();
    let round_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sync_rounds WHERE id='r_test'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let file_path: String = conn
        .query_row(
            "SELECT path FROM sync_round_files WHERE round_id='r_test'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(round_count, 1);
    assert_eq!(file_path, "knowledge/a.md");
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn shutdown_drains_queued_writes_and_closes_connection() {
    let dir = std::env::temp_dir().join(format!(
        "axrel-db-shutdown-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("runs.db");
    let db = RunsDb::open(&path).unwrap();
    for index in 0..100 {
        db.record_audit(AuditRecord {
            actor: "test".to_owned(),
            action: "queued".to_owned(),
            target: format!("t-{index}"),
            outcome: "ok".to_owned(),
            detail: String::new(),
        })
        .unwrap();
    }
    db.save_thread_binding(ThreadBindingRow {
        channel_uid: "ch-1".to_owned(),
        chat_id: "chat-1".to_owned(),
        thread_id: "thread-1".to_owned(),
        preferred_agent: Some("claude".to_owned()),
        chat_kind: Some("direct".to_owned()),
        ..Default::default()
    })
    .unwrap();
    db.shutdown().await;
    let conn = rusqlite::Connection::open(&path).unwrap();
    let audits: i64 = conn
        .query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))
        .unwrap();
    assert_eq!(audits, 100);
    let binding: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM channel_thread_conversations WHERE channel_uid='ch-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(binding, 1);
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn dropped_audit_events_counter_tracks_closed_writer_drops() {
    let dir = std::env::temp_dir().join(format!("axrel-sqlite-drop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = RunsDb::open(&dir.join("runs.db")).unwrap();
    db.shutdown().await;
    let before = crate::sqlite::dropped_audit_events();
    let res = db.record_audit(AuditRecord {
        actor: "test".to_owned(),
        action: "after_shutdown".to_owned(),
        target: "t".to_owned(),
        outcome: "ok".to_owned(),
        detail: String::new(),
    });
    assert!(res.is_err());
    assert_eq!(crate::sqlite::dropped_audit_events(), before + 1);
    let _ = std::fs::remove_dir_all(&dir);
}
