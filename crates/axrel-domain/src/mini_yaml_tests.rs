use super::*;

#[test]
fn parses_nested_maps_lists_and_flow_collections() {
    let raw = r#"
name: demo-skill
description: >-
  Handles account login
  and token refresh.
requires:
  commands:
    - git
    - command: jq
      why: parse json
  secrets: [api-token, "db_password"]
metadata:
  layer: domain
  phase: P1
"#;
    let parsed = parse_yaml(raw).unwrap();
    assert_eq!(
        parsed.get("name").and_then(YamlValue::as_str),
        Some("demo-skill")
    );
    let desc = parsed
        .get("description")
        .and_then(YamlValue::as_str)
        .unwrap();
    assert!(desc.contains("Handles account login and token refresh."));
    let commands = parsed
        .get("requires")
        .and_then(|r| r.get("commands"))
        .and_then(YamlValue::as_list)
        .unwrap();
    assert_eq!(commands.len(), 2);
    assert_eq!(
        commands
            .get(1)
            .and_then(|v| v.get("command"))
            .and_then(YamlValue::as_str),
        Some("jq")
    );
    let secrets = parsed
        .get("requires")
        .and_then(|r| r.get("secrets"))
        .and_then(YamlValue::as_list)
        .unwrap();
    assert_eq!(secrets.len(), 2);
}

#[test]
fn rejects_unterminated_frontmatter_and_flow_lists() {
    assert!(split_frontmatter("---\nname: x\n").is_err());
    assert!(parse_yaml("title: [unclosed\n").is_err());
    assert!(split_frontmatter("plain markdown").unwrap().is_none());
}
