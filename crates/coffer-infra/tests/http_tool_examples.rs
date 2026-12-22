//! Validates every template under `examples/http-tools/*.toml` parses cleanly,
//! declares `test` + `live` environments with `secret://` refs, and never drifts.

use std::fs;
use std::path::PathBuf;

use coffer_domain::{HttpToolGroup, RiskLevel, http_tool::effective_tool_risk};

#[test]
fn all_example_http_tool_templates_parse_and_follow_security_conventions() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let examples_dir = manifest_dir
        .join("..")
        .join("..")
        .join("examples")
        .join("http-tools");
    assert!(
        examples_dir.is_dir(),
        "missing examples directory: {}",
        examples_dir.display()
    );

    let mut found = Vec::new();
    for entry in fs::read_dir(&examples_dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let raw = fs::read_to_string(&path).unwrap();
        let group = HttpToolGroup::parse_toml(&raw)
            .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()));

        assert_eq!(
            group.group.name,
            stem,
            "{}: group.name must match filename",
            path.display()
        );
        assert_eq!(
            group.group.default_env.as_deref(),
            Some("test"),
            "{}: default_env must be 'test' for safe-by-default execution",
            path.display()
        );

        let (_, test_env) = group.resolve_env(Some("test")).unwrap();
        let (_, live_env) = group.resolve_env(Some("live")).unwrap();
        assert!(
            live_env.require_confirm,
            "{}: [env.live] must set require_confirm = true",
            path.display()
        );
        for (env_label, env_cfg) in [("test", &test_env), ("live", &live_env)] {
            assert!(
                env_cfg.base_url.starts_with("https://"),
                "{} [{env_label}]: base_url must use https://",
                path.display()
            );
            let auth = env_cfg
                .auth
                .as_ref()
                .unwrap_or_else(|| panic!("{} [{env_label}]: must declare auth", path.display()));
            auth.secret_ref().unwrap_or_else(|e| {
                panic!(
                    "{} [{env_label}]: invalid secret:// ref: {e}",
                    path.display()
                )
            });
        }

        assert!(
            !group.tool.is_empty(),
            "{}: must define at least one [[tool]]",
            path.display()
        );
        let has_read = group
            .tool
            .iter()
            .any(|t| effective_tool_risk(t, &test_env) == RiskLevel::Read);
        let has_destructive = group
            .tool
            .iter()
            .any(|t| effective_tool_risk(t, &live_env) == RiskLevel::Destructive);
        assert!(has_read, "{}: should include a read tool", path.display());
        assert!(
            has_destructive,
            "{}: should include a destructive tool gated on live",
            path.display()
        );

        found.push(stem);
    }

    found.sort();
    assert_eq!(
        found,
        vec!["cloudflare", "github", "jira", "linear", "notion", "stripe"]
    );
}
