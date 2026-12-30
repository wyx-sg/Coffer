use super::*;

#[test]
fn target_validation_rejects_overlap_home_root_and_non_empty() {
    let base = Path::new("/tmp/axrel/mig");
    let source = base.join("src");
    let parent = base.to_path_buf();
    assert_eq!(
        validate_migration_targets(&source, &parent, Path::new("/Users/me"), false, false),
        Err(MigrationTargetError::TargetOverlapsSource(
            parent.display().to_string(),
            source.display().to_string()
        ))
    );
    assert_eq!(
        validate_migration_targets(
            &source,
            Path::new("/"),
            Path::new("/Users/me"),
            false,
            false
        ),
        Err(MigrationTargetError::UnsafeTarget("/".to_owned()))
    );
    assert_eq!(
        validate_migration_targets(
            &source,
            Path::new("/Users/me"),
            Path::new("/Users/me"),
            false,
            false
        ),
        Err(MigrationTargetError::UnsafeTarget("/Users/me".to_owned()))
    );
    assert_eq!(
        validate_migration_targets(
            &source,
            &base.join("target"),
            Path::new("/Users/me"),
            true,
            false
        ),
        Err(MigrationTargetError::TargetNotEmpty(
            base.join("target").display().to_string()
        ))
    );
    assert!(
        validate_migration_targets(
            &source,
            &base.join("target"),
            Path::new("/Users/me"),
            true,
            true
        )
        .is_ok()
    );
}

#[test]
fn assigns_deterministic_secret_names_and_rewrites_refs() {
    let mut notes = BTreeMap::new();
    notes.insert(
        "secret/<hex>".to_owned(),
        MigrationNote {
            label: "Jira Live".to_owned(),
            description: "desc".to_owned(),
        },
    );
    let map = assign_secret_names(
        &[
            "secret/<hex>".to_owned(),
            "channel/seatalk/app-secret".to_owned(),
        ],
        &notes,
    );
    assert_eq!(
        map.get("secret/<hex>").map(String::as_str),
        Some("jira-live")
    );
    assert_eq!(
        map.get("channel/seatalk/app-secret").map(String::as_str),
        Some("channel.seatalk.app-secret")
    );
    assert_eq!(
        rewrite_secret_ref("secret://secret/<hex>", &map).as_deref(),
        Some("secret://jira-live")
    );
    assert_eq!(
        rewrite_secret_ref("already-valid", &map).as_deref(),
        Some("secret://already-valid")
    );
    assert!(rewrite_required_secret_ref("secret://bad/name", &map, "ctx").is_err());
}

#[test]
fn extracts_v1_json_fields_and_channel_type() {
    let value = serde_json::json!({
        "name": " demo ",
        "enabled": false,
        "timeout": 3,
        "models": [{"id": "m1"}, "m2"]
    });
    assert_eq!(json_str(&value, &["name"]).as_deref(), Some("demo"));
    assert_eq!(json_bool(&value, &["enabled"]), Some(false));
    assert_eq!(json_f64(&value, &["timeout"]), Some(3.0));
    assert_eq!(json_string_list(&value, &["models"]), vec!["m1", "m2"]);
    assert_eq!(
        infer_channel_type("u", "n", Some("telegram".to_owned())),
        "telegram"
    );
    assert_eq!(
        infer_channel_type("my-bridge", "b", None),
        "external_bridge"
    );
    assert_eq!(
        infer_channel_type("u", "n", Some("seatalk".to_owned())),
        "seatalk"
    );
    assert_eq!(infer_channel_type("seatalk-bot", "n", None), "seatalk");
    assert_eq!(infer_channel_type("u", "n", None), "external_bridge");
}
