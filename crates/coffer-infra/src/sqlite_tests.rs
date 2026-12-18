use super::*;

#[tokio::test]
async fn single_writer_records_audit_usage_and_sessions() {
    let dir = std::env::temp_dir().join(format!("coffer-db-test-{}", std::process::id()));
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

    db.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
