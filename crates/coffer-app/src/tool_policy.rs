//! Pure per-tool policy decisions: agent reach normalization, enablement,
//! risk rank/override rules and reach checks.

use coffer_domain::{PolicyDocument, RiskLevel};

pub const REACHABLE_AGENT_IDS: [&str; 4] = ["claude", "codex", "antigravity", "opencode"];

/// Normalize sorted unique lower-case reach ids or report the first unknown id.
pub fn normalize_reach(ids: Vec<String>) -> Result<Vec<String>, String> {
    let mut cleaned: Vec<String> = ids
        .into_iter()
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .collect();
    cleaned.sort();
    cleaned.dedup();
    if let Some(unknown) = cleaned
        .iter()
        .find(|id| !REACHABLE_AGENT_IDS.contains(&id.as_str()))
    {
        return Err(unknown.clone());
    }
    Ok(cleaned)
}

/// Apply a normalized reach list (empty means unrestricted/all agents).
pub fn apply_reach(doc: &mut PolicyDocument, tool_uid: &str, cleaned: &[String]) {
    if cleaned.is_empty() {
        doc.tool_reach.remove(tool_uid);
    } else {
        doc.tool_reach.insert(tool_uid.to_owned(), cleaned.to_vec());
    }
}

pub fn apply_enabled(doc: &mut PolicyDocument, tool_uid: &str, enabled: bool) {
    if enabled {
        doc.disabled_tools.remove(tool_uid);
    } else {
        doc.disabled_tools.insert(tool_uid.to_owned());
    }
}

#[must_use]
pub fn risk_rank(risk: RiskLevel) -> u8 {
    match risk {
        RiskLevel::Read => 0,
        RiskLevel::Write => 1,
        RiskLevel::Destructive => 2,
    }
}

/// Current effective risk override for a tool.
#[must_use]
pub fn current_risk(doc: &PolicyDocument, tool_uid: &str, declared: RiskLevel) -> RiskLevel {
    doc.overrides.get(tool_uid).copied().unwrap_or(declared)
}

/// Whether changing `current` to `requested` lowers risk and needs approval.
#[must_use]
pub fn needs_downgrade_approval(current: RiskLevel, requested: RiskLevel) -> bool {
    risk_rank(requested) < risk_rank(current)
}

/// Store an approved risk override (reset to declared removes the override).
pub fn apply_risk_override(
    doc: &mut PolicyDocument,
    tool_uid: &str,
    declared: RiskLevel,
    requested: RiskLevel,
) {
    if requested == declared {
        doc.overrides.remove(tool_uid);
    } else {
        doc.overrides.insert(tool_uid.to_owned(), requested);
    }
}

/// Check per-tool agent reach; unrestricted tools or unknown callers are allowed.
#[must_use]
pub fn allowed_for_agent(policy: &PolicyDocument, tool_uid: &str, agent: Option<&str>) -> bool {
    let Some(allowed) = policy.tool_reach.get(tool_uid) else {
        return true;
    };
    let Some(agent) = agent else {
        return true;
    };
    allowed.iter().any(|candidate| candidate == agent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn normalizes_and_applies_reach_and_enablement() {
        assert_eq!(
            normalize_reach(vec![
                " Codex ".to_owned(),
                "claude".to_owned(),
                "codex".to_owned()
            ])
            .unwrap(),
            vec!["claude", "codex"]
        );
        assert_eq!(
            normalize_reach(vec!["cursor".to_owned()]).unwrap_err(),
            "cursor"
        );
        let mut doc = PolicyDocument::default();
        apply_reach(&mut doc, "demo:tool", &["claude".to_owned()]);
        assert!(allowed_for_agent(&doc, "demo:tool", Some("claude")));
        assert!(!allowed_for_agent(&doc, "demo:tool", Some("codex")));
        assert!(allowed_for_agent(&doc, "demo:tool", None));
        assert!(allowed_for_agent(&doc, "other:tool", Some("codex")));
        apply_reach(&mut doc, "demo:tool", &[]);
        assert!(doc.tool_reach.is_empty());
        apply_enabled(&mut doc, "demo:tool", false);
        assert!(doc.disabled_tools.contains("demo:tool"));
        apply_enabled(&mut doc, "demo:tool", true);
        assert_eq!(doc.disabled_tools, BTreeSet::new());
    }

    #[test]
    fn risk_overrides_require_approval_only_when_lowering() {
        let mut doc = PolicyDocument::default();
        let current = current_risk(&doc, "demo:tool", RiskLevel::Write);
        assert_eq!(current, RiskLevel::Write);
        assert!(needs_downgrade_approval(current, RiskLevel::Read));
        assert!(!needs_downgrade_approval(current, RiskLevel::Destructive));
        apply_risk_override(
            &mut doc,
            "demo:tool",
            RiskLevel::Write,
            RiskLevel::Destructive,
        );
        assert_eq!(
            doc.overrides.get("demo:tool"),
            Some(&RiskLevel::Destructive)
        );
        apply_risk_override(&mut doc, "demo:tool", RiskLevel::Write, RiskLevel::Write);
        assert!(doc.overrides.is_empty());
    }
}
