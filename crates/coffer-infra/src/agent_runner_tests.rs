use super::*;

#[test]
fn extracts_session_id_and_reply_from_claude_json() {
    let raw = r#"{"session_id":"sess-99","result":"All tests pass."}"#;
    let (sid, reply) = extract_session_and_reply(raw);
    assert_eq!(sid, "sess-99");
    assert_eq!(reply, "All tests pass.");
}

#[test]
fn parses_codex_jsonl_and_detects_stale_session() {
    let raw = "{\"type\":\"thread.started\",\"thread_id\":\"thr-1\"}\n{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"Hel\"}}\n{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"lo\"}}\n{\"type\":\"turn.completed\"}\n";
    let (sid, reply) = parse_codex_jsonl(raw);
    assert_eq!(sid, "thr-1");
    assert_eq!(reply, "Hello");
    assert!(session_missing_in_stderr("Error: session abc not found"));
    assert!(!session_missing_in_stderr("simulated agent crash"));
}

#[tokio::test]
async fn read_capped_truncates_while_draining() {
    let data = vec![b'x'; 64];
    let captured = read_capped(std::io::Cursor::new(data), 10).await.unwrap();
    assert_eq!(captured.len(), 10);
}

#[test]
fn build_command_adds_double_dash_and_read_only_sandbox_flags() {
    let req = ChannelAgentRequest {
        agent: "codex".to_owned(),
        prompt: "--dangerously-bypass".to_owned(),
        cwd: "/tmp".to_owned(),
        resume_session_id: "--evil".to_owned(),
        model: String::new(),
        turn_token: String::new(),
        is_group_turn: true,
        read_only: true,
        agent_sock_override: None,
    };
    let (prog, args) = build_command(&req, "--evil").unwrap();
    assert_eq!(prog, "codex");
    assert!(args.windows(2).any(|w| w == ["--sandbox", "read-only"]));
    assert!(!args.iter().any(|a| a == "--evil"));
    assert!(args.windows(2).any(|w| w == ["--", "--dangerously-bypass"]));

    let claude_req = ChannelAgentRequest {
        agent: "claude".to_owned(),
        ..req
    };
    let (prog, args) = build_command(&claude_req, "sess-1").unwrap();
    assert_eq!(prog, "claude");
    assert!(args.windows(2).any(|w| w == ["--permission-mode", "plan"]));
    assert!(args.windows(2).any(|w| w == ["--", "--dangerously-bypass"]));
}
