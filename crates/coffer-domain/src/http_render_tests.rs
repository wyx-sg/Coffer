use std::collections::BTreeMap;

use serde_json::json;

use crate::{
    HttpToolError, render_body_template, render_header_template, render_http_request_target,
    render_path_template, template_holes, validate_tool_arguments,
};

fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn path_values_cannot_change_path_or_query_and_queries_match_v1() {
    let target = render_http_request_target(
        "/invoices/{id}",
        &json!({"id": "../x/?q=1#@evil.example"}),
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(target, "/invoices/..%2Fx%2F%3Fq%3D1%23%40evil.example");

    let target = render_http_request_target(
        "/invoices/{id}?status={status}&tag={tags}&limit=10",
        &json!({"id": "1", "tags": ["a", "b c"]}),
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(target, "/invoices/1?tag=a&tag=b%20c&limit=10");

    let missing = render_path_template("/invoices/{id}", &json!({})).unwrap_err();
    assert!(matches!(missing, HttpToolError::MissingPathParam(_)));
    assert!(missing.to_string().contains("id"));
}

#[test]
fn path_parameters_reject_dot_segments() {
    for value in [".", "..", " .. "] {
        let err =
            render_http_request_target("/items/{id}", &json!({"id": value}), &BTreeMap::new())
                .unwrap_err();
        assert!(matches!(err, HttpToolError::InvalidArguments(_)));
        assert!(err.to_string().contains("'.' or '..'"));
    }
    let env_err = render_http_request_target(
        "/{env:prefix}/items/{id}",
        &json!({"id": "ok"}),
        &vars(&[("prefix", "..")]),
    )
    .unwrap_err();
    assert!(matches!(env_err, HttpToolError::InvalidArguments(_)));
    assert!(render_path_template("/items/{id}", &json!({"id": "a/b"})).is_ok());
}

#[test]
fn path_and_query_env_variables_are_substituted_and_encoded() {
    let target = render_http_request_target(
        "/{env:prefix}/items/{id}?env={env:env_name}",
        &json!({"id": "a/b"}),
        &vars(&[("prefix", "v1/sub"), ("env_name", "test")]),
    )
    .unwrap();
    assert_eq!(target, "/v1/sub/items/a%2Fb?env=test");
    let err =
        render_http_request_target("/{env:missing}/x", &json!({}), &BTreeMap::new()).unwrap_err();
    assert!(matches!(err, HttpToolError::MissingEnvVariable(_)));
}

#[test]
fn body_template_fills_json_and_string_holes_like_v1() {
    let template = r#"{"n": {n}, "msg": "note: {note}", "status": {status}}"#;
    let rendered = render_body_template(
        template,
        &json!({"n": 3, "note": "say \"hi\""}),
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(
        rendered,
        r#"{"n": 3, "msg": "note: say \"hi\"", "status": null}"#
    );
    let parsed: serde_json::Value = serde_json::from_str(&rendered).unwrap();
    assert_eq!(
        parsed,
        json!({"n": 3, "msg": "note: say \"hi\"", "status": null})
    );

    let env_rendered = render_body_template(
        r#"{"env": "prod-{env:region}", "quoted": "{value}"}"#,
        &json!({"value": "a\"b"}),
        &vars(&[("region", "sg")]),
    )
    .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&env_rendered).unwrap(),
        json!({"env": "prod-sg", "quoted": "a\"b"})
    );

    let invalid = render_body_template("{n} and {", &json!({"n": 1}), &BTreeMap::new());
    assert!(matches!(
        invalid,
        Err(HttpToolError::InvalidBodyTemplate(_))
    ));
}

#[test]
fn headers_drop_missing_holes_and_expand_env_variables() {
    let rendered = render_header_template(
        "CID={id} region={env:region}",
        &json!({"id": "sg"}),
        &vars(&[("region", "SG")]),
    )
    .unwrap();
    assert_eq!(rendered.as_deref(), Some("CID=sg region=SG"));
    let missing = render_header_template(
        "CID={id} region={env:region} note={note}",
        &json!({"id": "sg"}),
        &vars(&[("region", "SG")]),
    )
    .unwrap();
    assert_eq!(missing, None);
    let used = template_holes(
        "/x/{id}",
        &BTreeMap::from([("X-Id".to_owned(), "{id}".to_owned())]),
        Some(r#"{"msg":"{note}"}"#),
    );
    assert!(used.contains("id") && used.contains("note"));
}

#[test]
fn schema_validation_matches_v1_keywords_and_combinators() {
    let schema = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["region", "cid"],
        "properties": {
            "region": {"type": "string", "enum": ["SG", "MY"]},
            "cid": {"type": "string"},
            "audit": {"type": "object", "additionalProperties": false, "required": ["operator"]}
        },
        "allOf": [{
            "oneOf": [
                {"properties": {"cid": {"const": "sg"}, "region": {"const": "SG"}}},
                {"properties": {"cid": {"const": "my"}, "region": {"const": "MY"}}}
            ]
        }]
    });
    assert!(validate_tool_arguments(Some(&schema), &json!({"region": "SG", "cid": "sg"})).is_ok());
    let wrong_pair =
        validate_tool_arguments(Some(&schema), &json!({"region": "SG", "cid": "my"})).unwrap_err();
    assert!(wrong_pair.contains("oneOf"), "{wrong_pair}");
    let extra =
        validate_tool_arguments(Some(&schema), &json!({"region": "SG", "cid": "sg", "z": 1}))
            .unwrap_err();
    assert!(extra.contains("additionalProperties"), "{extra}");
    assert!(validate_tool_arguments(Some(&schema), &json!({"region": "SG"})).is_err());

    let lookahead = json!({
        "type": "object",
        "properties": {"username": {"type": "string", "pattern": "^(?![0-9]+$)[0-9A-Za-z_.]+$"}}
    });
    assert!(validate_tool_arguments(Some(&lookahead), &json!({"username": "abc_1"})).is_ok());
    assert!(validate_tool_arguments(Some(&lookahead), &json!({"username": "12345"})).is_err());
    assert!(validate_tool_arguments(Some(&lookahead), &json!({"username": "bad-name"})).is_err());
}
