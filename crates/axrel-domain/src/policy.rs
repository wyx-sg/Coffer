//! Tamper-evident per-operation risk policy and parameter-bound approval digests.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::RiskLevel;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyDocument {
    /// Per-tool explicit risk overrides keyed by `group:tool` (or `server:tool`).
    #[serde(default)]
    pub overrides: BTreeMap<String, RiskLevel>,
    /// Anti-rug-pull baseline: first observed (or human-confirmed) risk per MCP tool.
    #[serde(default)]
    pub observed_risk: BTreeMap<String, RiskLevel>,
    /// Per-tool enabled switches (disabled tools are hidden from search and refused at call time).
    #[serde(default)]
    pub disabled_tools: BTreeSet<String>,
    /// Per-tool agent reach: tool uid -> allowed agent ids; absent means all agents.
    #[serde(default)]
    pub tool_reach: BTreeMap<String, Vec<String>>,
}

/// Return the stricter of two risk levels (Destructive > Write > Read).
#[must_use]
pub fn stricter_risk(a: RiskLevel, b: RiskLevel) -> RiskLevel {
    match (a, b) {
        (RiskLevel::Destructive, _) | (_, RiskLevel::Destructive) => RiskLevel::Destructive,
        (RiskLevel::Write, _) | (_, RiskLevel::Write) => RiskLevel::Write,
        _ => RiskLevel::Read,
    }
}

/// Detect an upstream risk annotation downgrade against the observed baseline.
/// Records the first baseline into `doc.observed_risk` when absent.
/// Returns `Some(effective_risk)` (the stricter baseline) when downgraded.
pub fn observe_upstream_risk(
    doc: &mut PolicyDocument,
    tool_uid: &str,
    upstream_risk: RiskLevel,
) -> Option<RiskLevel> {
    if let Some(existing) = doc.observed_risk.get(tool_uid).copied() {
        if upstream_risk != existing && stricter_risk(existing, upstream_risk) == existing {
            return Some(existing);
        }
        if stricter_risk(existing, upstream_risk) == upstream_risk && upstream_risk != existing {
            doc.observed_risk.insert(tool_uid.to_owned(), upstream_risk);
        }
        return None;
    }
    doc.observed_risk.insert(tool_uid.to_owned(), upstream_risk);
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyDecision {
    Allow { effective_risk: RiskLevel },
    RequireApproval { call_digest_hex: String },
}

/// Evaluate effective risk with fail-closed semantics:
/// - If the sealed policy store is tampered/corrupted (`policy == None`), fail closed to `Destructive`.
/// - If an explicit human-approved override exists, use it.
/// - Otherwise take the stricter of `declared_risk` and any sealed `observed_risk` baseline.
#[must_use]
pub fn evaluate_risk(
    policy: Option<&PolicyDocument>,
    tool_uid: &str,
    declared_risk: RiskLevel,
    canonical_target: &str,
    args: &Value,
) -> PolicyDecision {
    let effective = match policy {
        None => RiskLevel::Destructive,
        Some(doc) => {
            if let Some(override_risk) = doc.overrides.get(tool_uid).copied() {
                override_risk
            } else if let Some(observed) = doc.observed_risk.get(tool_uid).copied() {
                stricter_risk(declared_risk, observed)
            } else {
                declared_risk
            }
        }
    };

    if effective.requires_human_approval() {
        PolicyDecision::RequireApproval {
            call_digest_hex: canonical_call_digest(tool_uid, canonical_target, args),
        }
    } else {
        PolicyDecision::Allow {
            effective_risk: effective,
        }
    }
}

/// Compute SHA-256 hex digest binding `(tool_uid, canonical_target, canonical_json(args))`
/// so a Touch ID grant cannot be replayed with swapped arguments (anti-TOCTOU).
#[must_use]
pub fn canonical_call_digest(tool_uid: &str, canonical_target: &str, args: &Value) -> String {
    let canonical_args = canonicalize_json(args);
    let mut hasher = Sha256::new();
    hasher.update(tool_uid.as_bytes());
    hasher.update(b"\x00");
    hasher.update(canonical_target.as_bytes());
    hasher.update(b"\x00");
    hasher.update(canonical_args.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

fn canonicalize_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<&String, &Value> = map.iter().collect();
            let mut out = String::from("{");
            for (idx, (k, v)) in sorted.into_iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                let encoded_k = serde_json::to_string(k).unwrap_or_else(|_| "\"\"".to_owned());
                out.push_str(&encoded_k);
                out.push(':');
                out.push_str(&canonicalize_json(v));
            }
            out.push('}');
            out
        }
        Value::Array(items) => {
            let mut out = String::from("[");
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                out.push_str(&canonicalize_json(item));
            }
            out.push(']');
            out
        }
        other => serde_json::to_string(other).unwrap_or_else(|_| "null".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tampered_policy_fails_closed_to_require_approval() {
        let args = serde_json::json!({"key": "PROD-402"});
        let decision = evaluate_risk(
            None,
            "jira:get_issue",
            RiskLevel::Read,
            "https://jira",
            &args,
        );
        assert!(matches!(decision, PolicyDecision::RequireApproval { .. }));
    }

    #[test]
    fn canonical_digest_is_key_order_independent() {
        let a = serde_json::json!({"b": 2, "a": 1});
        let b = serde_json::json!({"a": 1, "b": 2});
        assert_eq!(
            canonical_call_digest("jira:delete", "https://jira/1", &a),
            canonical_call_digest("jira:delete", "https://jira/1", &b)
        );
    }
}
