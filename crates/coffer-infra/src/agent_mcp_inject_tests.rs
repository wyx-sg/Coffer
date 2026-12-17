use super::*;
use crate::agent_manifest::manifest_by_id;

#[test]
fn injects_and_removes_mcp_entries_preserving_other_servers_and_comments() {
    let base = std::env::temp_dir().join(format!("coffer-mcpinj-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let home = base.join("home");
    let local = base.join("local");
    fs::create_dir_all(home.join(".claude")).unwrap();
    fs::create_dir_all(home.join(".codex")).unwrap();
    fs::create_dir_all(home.join(".config/opencode")).unwrap();
    let store = ConfigFileStore::new(local.join("config-backups"));
    let bin = "/usr/local/bin/coffer";

    let codex_path = home.join(".codex/config.toml");
    fs::write(
        &codex_path,
        "# keep me\napproval_policy = \"on-request\"\n[mcp_servers.other]\ncommand = \"x\"\n",
    )
    .unwrap();
    let codex = HostManifest {
        id: "codex-test",
        display_name: "Codex test",
        root_rel: ".codex",
        shared_skills: true,
        skills_sub: "",
        legacy_skills_rel: &[],
        provider_path: crate::agent_manifest::ProviderPathKind::CodexConfig,
        mcp_kind: McpConfigKind::CodexToml,
        global_mode: coffer_domain::global_block::GlobalDeliveryMode::InlineCopy,
        global_file: Some("AGENTS.md"),
    };
    let codex = &codex;
    let out = sync_host_mcp(codex, &home, bin, &store, false).unwrap();
    assert!(out.changed);
    let text = fs::read_to_string(&codex_path).unwrap();
    assert!(text.contains("# keep me"));
    assert!(text.contains("[mcp_servers.coffer]"));
    assert!(text.contains("tool_timeout_sec = 86400"));
    assert!(text.contains("[mcp_servers.other]"));
    assert_eq!(inspect_mcp_config(codex, &home, bin).0, "synced");
    remove_host_mcp(codex, &home, bin, &store).unwrap();
    let after = fs::read_to_string(&codex_path).unwrap();
    assert!(!after.contains("[mcp_servers.coffer]"));
    assert!(after.contains("# keep me") && after.contains("[mcp_servers.other]"));

    let claude = manifest_by_id("claude").unwrap();
    fs::write(
        home.join(".claude.json"),
        r#"{"mcpServers":{"other":{"command":"y"}},"theme":"dark"}"#,
    )
    .unwrap();
    let out = sync_host_mcp(claude, &home, bin, &store, false).unwrap();
    assert!(out.changed);
    let value: Value =
        serde_json::from_str(&fs::read_to_string(home.join(".claude.json")).unwrap()).unwrap();
    assert_eq!(value["theme"], "dark");
    assert!(value["mcpServers"]["other"].is_object());
    assert_eq!(value["mcpServers"]["coffer"]["args"][0], "mcp-shim");

    let opencode = manifest_by_id("opencode").unwrap();
    fs::write(
        home.join(".config/opencode/opencode.jsonc"),
        "// comment\n{}\n",
    )
    .unwrap();
    let out = sync_host_mcp(opencode, &home, bin, &store, false).unwrap();
    assert!(out.hint.is_some());
    assert!(home.join(".config/opencode/opencode.json").exists());
    assert_eq!(inspect_mcp_config(opencode, &home, bin).0, "synced");
    let _ = fs::remove_dir_all(&base);
}
