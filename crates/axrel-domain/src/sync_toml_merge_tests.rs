//! Unit tests for structured TOML configuration merging.

use super::*;

const BASE_MCP: &str = r#"# shared header
[[server]]
name = "existing"
transport = "http"
url = "https://example.invalid/mcp"
enabled = true
"#;

#[test]
fn merges_different_added_entries_and_preserves_comments() {
    let local = format!(
        "{BASE_MCP}\n# local addition\n[[server]]\nname = \"local\"\ntransport = \"http\"\nurl = \"https://local.invalid/mcp\"\n"
    );
    let remote = format!(
        "{BASE_MCP}\n[[server]]\nname = \"remote\"\ntransport = \"http\"\nurl = \"https://remote.invalid/mcp\"\n"
    );
    let TomlMergeResult::Merged(merged) =
        merge_toml_config("mcp.toml", Some(BASE_MCP), &local, &remote)
    else {
        panic!("expected merged output");
    };
    assert!(merged.contains("# local addition"));
    assert!(merged.contains("name = \"existing\""));
    assert!(merged.contains("name = \"local\""));
    assert!(merged.contains("name = \"remote\""));
    let parsed: toml::Value = toml::from_str(&merged).unwrap();
    assert_eq!(parsed["server"].as_array().unwrap().len(), 3);
}

#[test]
fn merges_field_level_changes_on_same_entry() {
    let local = BASE_MCP.replace("enabled = true", "enabled = false");
    let remote = BASE_MCP.replace(
        "url = \"https://example.invalid/mcp\"",
        "url = \"https://changed.invalid/mcp\"",
    );
    let TomlMergeResult::Merged(merged) =
        merge_toml_config("mcp.toml", Some(BASE_MCP), &local, &remote)
    else {
        panic!("expected merged output");
    };
    assert!(merged.contains("enabled = false"));
    assert!(merged.contains("https://changed.invalid/mcp"));
    assert!(merged.contains("# shared header"));
}

#[test]
fn same_key_value_and_edit_delete_conflicts_fall_back() {
    let local = BASE_MCP.replace("https://example.invalid/mcp", "https://local.invalid/mcp");
    let same = local.clone();
    assert_eq!(
        merge_toml_config("mcp.toml", Some(BASE_MCP), &local, &same),
        TomlMergeResult::Merged(local.clone())
    );
    let other = BASE_MCP.replace("https://example.invalid/mcp", "https://remote.invalid/mcp");
    assert_eq!(
        merge_toml_config("mcp.toml", Some(BASE_MCP), &local, &other),
        TomlMergeResult::Conflict
    );
    let two_entries = format!(
        "{BASE_MCP}\n[[server]]\nname = \"second\"\ntransport = \"http\"\nurl = \"https://second.invalid/mcp\"\n"
    );
    let deleted_entry = "[[server]]\nname = \"second\"\ntransport = \"http\"\nurl = \"https://second.invalid/mcp\"\n";
    let modified_remote =
        BASE_MCP.replace("https://example.invalid/mcp", "https://changed.invalid/mcp");
    assert_eq!(
        merge_toml_config(
            "mcp.toml",
            Some(&two_entries),
            deleted_entry,
            &modified_remote
        ),
        TomlMergeResult::Conflict
    );
    assert_eq!(
        merge_toml_config("mcp.toml", Some(BASE_MCP), "", &modified_remote),
        TomlMergeResult::Conflict
    );
}

#[test]
fn handles_providers_and_skills_entry_keys_and_invalid_input() {
    let base = "[[provider]]\nname = \"a\"\nkind = \"anthropic\"\nbase_url = \"https://a.invalid\"\nsecret = \"secret://a\"\n";
    let local = format!(
        "{base}\n[[provider]]\nname = \"b\"\nkind = \"openai\"\nbase_url = \"https://b.invalid\"\nsecret = \"secret://b\"\n"
    );
    let remote = base.replace("https://a.invalid", "https://a2.invalid");
    let TomlMergeResult::Merged(merged) =
        merge_toml_config("providers.toml", Some(base), &local, &remote)
    else {
        panic!("expected provider merge");
    };
    assert!(merged.contains("name = \"b\""));
    assert!(merged.contains("https://a2.invalid"));

    let skills_base = "[[skill]]\nname = \"one\"\nenabled = true\n";
    let skills_local = format!("{skills_base}\n[[skill]]\nname = \"two\"\nenabled = true\n");
    let skills_remote = format!("{skills_base}\n[[skill]]\nname = \"three\"\nenabled = false\n");
    let TomlMergeResult::Merged(skills_merged) = merge_toml_config(
        "skills.toml",
        Some(skills_base),
        &skills_local,
        &skills_remote,
    ) else {
        panic!("expected skills merge");
    };
    assert!(skills_merged.contains("name = \"two\""));
    assert!(skills_merged.contains("name = \"three\""));
    assert_eq!(
        merge_toml_config("mcp.toml", None, "not = [toml", "a = 1"),
        TomlMergeResult::Invalid
    );
    assert_eq!(
        merge_toml_config("knowledge/x.md", Some(""), "a = 1", "a = 1"),
        TomlMergeResult::Conflict
    );
}

#[test]
fn rejects_duplicate_entry_names_within_one_side_and_across_sides() {
    let duplicate_side = "[[server]]\nname = \"dup\"\ntransport = \"http\"\nurl = \"https://a.invalid/mcp\"\n\n[[server]]\nname = \"dup\"\ntransport = \"http\"\nurl = \"https://b.invalid/mcp\"\n";
    assert_eq!(
        merge_toml_config("mcp.toml", None, duplicate_side, BASE_MCP),
        TomlMergeResult::Conflict
    );
    let local = format!(
        "{BASE_MCP}\n[[server]]\nname = \"dup\"\ntransport = \"http\"\nurl = \"https://local.invalid/mcp\"\n"
    );
    let remote = format!(
        "{BASE_MCP}\n[[server]]\nname = \"dup\"\ntransport = \"http\"\nurl = \"https://remote.invalid/mcp\"\n"
    );
    assert_eq!(
        merge_toml_config("mcp.toml", Some(BASE_MCP), &local, &remote),
        TomlMergeResult::Conflict
    );
}
