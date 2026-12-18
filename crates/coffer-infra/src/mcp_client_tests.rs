use super::*;
use coffer_domain::RiskLevel;
use serde_json::json;

#[test]
fn unmarked_mcp_tool_defaults_to_write_and_annotations_classify_correctly() {
    let unmarked = parse_mcp_tool("srv", &json!({"name": "run"})).unwrap();
    assert_eq!(unmarked.risk, RiskLevel::Write);

    let ro = parse_mcp_tool(
        "srv",
        &json!({"name": "get", "annotations": {"readOnlyHint": true}}),
    )
    .unwrap();
    assert_eq!(ro.risk, RiskLevel::Read);

    let del = parse_mcp_tool(
        "srv",
        &json!({"name": "drop", "annotations": {"destructiveHint": true, "readOnlyHint": true}}),
    )
    .unwrap();
    assert_eq!(del.risk, RiskLevel::Destructive);
}
