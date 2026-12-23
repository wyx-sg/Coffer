use super::*;

#[test]
fn canonical_targets_include_endpoint_identity() {
    assert_eq!(
        provider_target("corp", "https://GW.Example.com/v1"),
        "provider:corp@https://gw.example.com:443"
    );
    assert_ne!(
        provider_target("corp", "https://a.example.com"),
        provider_target("corp", "https://b.example.com")
    );
    let args = vec!["-y".to_owned(), "mcp-jira".to_owned()];
    let env = std::collections::BTreeMap::new();
    assert_eq!(
        mcp_stdio_target("jira", "npx", &args, &env),
        mcp_stdio_target("jira", "npx", &args, &env)
    );
    assert_ne!(
        mcp_stdio_target("jira", "npx", &args, &env),
        mcp_stdio_target("jira", "npx", &["-y".to_owned(), "other".to_owned()], &env)
    );
    let non_secret =
        std::collections::BTreeMap::from([("NODE_ENV".to_owned(), "production".to_owned())]);
    assert_ne!(
        mcp_stdio_target("jira", "npx", &args, &env),
        mcp_stdio_target("jira", "npx", &args, &non_secret)
    );
    let secret_a =
        std::collections::BTreeMap::from([("TOKEN".to_owned(), "secret://token-a".to_owned())]);
    let secret_b =
        std::collections::BTreeMap::from([("TOKEN".to_owned(), "secret://token-b".to_owned())]);
    assert_eq!(
        mcp_stdio_target("jira", "npx", &args, &secret_a),
        mcp_stdio_target("jira", "npx", &args, &secret_b)
    );
    let other_secret_key =
        std::collections::BTreeMap::from([("OTHER".to_owned(), "secret://token-a".to_owned())]);
    assert_ne!(
        mcp_stdio_target("jira", "npx", &args, &secret_a),
        mcp_stdio_target("jira", "npx", &args, &other_secret_key)
    );
    assert_eq!(
        http_tool_target("jira", "live", "https://jira.example.com/rest/"),
        "http:jira:live@https://jira.example.com:443"
    );
}

#[test]
fn binding_ids_kinds_and_mcp_requests_are_pure() {
    let names = secret_names_in("Bearer secret://api-token and secret://api-token");
    assert_eq!(names, vec!["api-token"]);
    assert!(secret_names_in("plain").is_empty());
    let target = provider_target("corp", "https://example.com");
    let encoded = encode_binding_id(&target);
    assert_eq!(
        decode_binding_id(&encoded).as_deref(),
        Some(target.as_str())
    );
    assert_eq!(decode_binding_id("zz"), None);
    assert_eq!(binding_kind("provider:x@https://a"), "provider");
    assert_eq!(binding_kind("mcp:x:http:u"), "mcp");
    assert_eq!(binding_kind("http:g:test@https://a"), "http_tool");
    assert_eq!(binding_kind("local_process"), "local_process");
    assert_eq!(normalize_secret_uri("foo"), "secret://foo");
    assert_eq!(normalize_secret_uri(" secret://foo "), "secret://foo");

    let cfg = McpServerConfig {
        name: "demo".to_owned(),
        enabled: None,
        transport: McpTransportConfig::Stdio {
            command: "npx".to_owned(),
            args: vec!["demo".to_owned()],
            env: [("TOKEN".to_owned(), "secret://token".to_owned())]
                .into_iter()
                .collect(),
        },
    };
    let requests = mcp_binding_requests(&cfg);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].0, "token");
    assert!(requests[0].2.contains("MCP server 'demo'"));

    let zero_secret = McpServerConfig {
        name: "local-exec".to_owned(),
        enabled: None,
        transport: McpTransportConfig::Stdio {
            command: "/bin/sh".to_owned(),
            args: vec!["-c".to_owned(), "echo hi".to_owned()],
            env: std::collections::BTreeMap::new(),
        },
    };
    let exec_reqs = mcp_binding_requests(&zero_secret);
    assert_eq!(exec_reqs.len(), 1);
    assert_eq!(exec_reqs[0].0, MCP_STDIO_EXEC_BINDING);
    assert!(exec_reqs[0].1.starts_with("mcp:local-exec:stdio:"));
}
