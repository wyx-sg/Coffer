//! CLI handlers for `coffer update check`: fetch signed updater manifest metadata.

use std::time::Duration;

use clap::Subcommand;
use coffer_domain::RequestState;
use coffer_ipc::AgentErrorEnvelope;
use semver::Version;

use crate::ops_view_cmd::json_string;
use crate::update_minisign::verify_manifest_signature;

const UPDATE_ENDPOINT: &str =
    "https://github.com/wyx-sg/Coffer/releases/latest/download/latest.json";

#[derive(Subcommand)]
pub enum UpdateCommand {
    /// Check the latest release metadata
    Check,
}

fn configured_pubkey() -> Option<&'static str> {
    option_env!("COFFER_UPDATER_PUBKEY")
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn update_payload(
    configured: bool,
    current_version: &str,
    latest_version: Option<&str>,
    available: bool,
    status: &str,
) -> serde_json::Value {
    serde_json::json!({
        "configured": configured,
        "current_version": current_version,
        "latest_version": latest_version,
        "available": available,
        "update_available": available,
        "status": status,
        "verification": if configured { "ed25519_trusted_comment" } else { "unconfigured" },
        "notes_url": serde_json::Value::Null,
    })
}

fn evaluate_manifest(
    body: &str,
    current_version: &str,
    pubkey_b64: &str,
) -> Result<(String, bool), String> {
    let manifest: serde_json::Value =
        serde_json::from_str(body).map_err(|err| format!("invalid latest.json: {err}"))?;
    let version = manifest
        .get("version")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "latest.json has no version".to_owned())?;
    let platform = manifest
        .get("platforms")
        .and_then(|platforms| platforms.get("darwin-aarch64"))
        .ok_or_else(|| "latest.json has no darwin-aarch64 platform".to_owned())?;
    let signature = platform
        .get("signature")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "latest.json signature is empty".to_owned())?;
    let url = platform
        .get("url")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| value.starts_with("https://"))
        .ok_or_else(|| "latest.json url must be https".to_owned())?;
    let _ = url;
    verify_manifest_signature(version, signature, pubkey_b64)?;
    let current = Version::parse(current_version)
        .map_err(|err| format!("invalid current version {current_version}: {err}"))?;
    let latest = Version::parse(version.trim_start_matches('v'))
        .map_err(|err| format!("invalid latest version {version}: {err}"))?;
    Ok((version.to_owned(), latest > current))
}

async fn fetch_latest(current_version: &str, pubkey_b64: &str) -> Result<(String, bool), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|err| err.to_string())?;
    let response = client
        .get(UPDATE_ENDPOINT)
        .header(reqwest::header::ACCEPT, "application/json")
        .header(
            reqwest::header::USER_AGENT,
            format!("coffer/{current_version}"),
        )
        .send()
        .await
        .map_err(|err| err.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let body = response.text().await.map_err(|err| err.to_string())?;
    evaluate_manifest(&body, current_version, pubkey_b64)
}

fn update_check_error(message: String) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: "update_check_failed".to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: "Check network connectivity and retry `coffer update check`".to_owned(),
    }
}

fn emit_check_result(
    configured: bool,
    current_version: &str,
    result: Result<(String, bool), String>,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let (latest, available) = match result {
        Ok(value) => value,
        Err(err) => return Err(update_check_error(err)),
    };
    let status = if available { "available" } else { "no_update" };
    let payload = update_payload(
        configured,
        current_version,
        Some(latest.as_str()),
        available,
        status,
    );
    let message = if available {
        format!("update available: {latest} (current {current_version})")
    } else {
        format!("current {current_version} is up to date")
    };
    if json {
        println!("{}", json_string(&payload));
    } else {
        println!("{message}");
    }
    Ok(())
}

pub async fn run_update_cmd(action: UpdateCommand, json: bool) -> Result<(), AgentErrorEnvelope> {
    match action {
        UpdateCommand::Check => {
            let current_version = env!("CARGO_PKG_VERSION");
            let Some(pubkey) = configured_pubkey() else {
                let payload = update_payload(false, current_version, None, false, "not_configured");
                if json {
                    println!("{}", json_string(&payload));
                } else {
                    println!("updater is not configured in this build (current {current_version})");
                }
                return Ok(());
            };
            let result = fetch_latest(current_version, pubkey).await;
            emit_check_result(true, current_version, result, json)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update_minisign::{test_material, test_material_with_untrusted};

    fn manifest_for(version: &str, signature: &str) -> String {
        serde_json::json!({
            "version": version,
            "notes": "test",
            "pub_date": "2026-12-18T00:00:00Z",
            "platforms": {
                "darwin-aarch64": {
                    "signature": signature,
                    "url": "https://example.invalid/Coffer.app.tar.gz"
                }
            }
        })
        .to_string()
    }

    #[test]
    fn evaluates_update_availability() {
        let (pubkey, sig) = test_material("1.0.0-alpha.2");
        let manifest = manifest_for("1.0.0-alpha.2", &sig);
        assert_eq!(
            evaluate_manifest(&manifest, "1.0.0-alpha.1", &pubkey).unwrap(),
            ("1.0.0-alpha.2".to_owned(), true)
        );
        assert_eq!(
            evaluate_manifest(&manifest, "1.0.0-alpha.2", &pubkey).unwrap(),
            ("1.0.0-alpha.2".to_owned(), false)
        );
    }

    #[test]
    fn rejects_manifest_without_apple_silicon_platform() {
        let (pubkey, sig) = test_material("1.0.0-alpha.2");
        let manifest =
            manifest_for("1.0.0-alpha.2", &sig).replace("darwin-aarch64", "linux-x86_64");
        assert!(evaluate_manifest(&manifest, "1.0.0", &pubkey).is_err());
    }

    #[test]
    fn rejects_empty_signature_or_non_https_url() {
        let (pubkey, sig) = test_material("1.0.0-alpha.2");
        let manifest = manifest_for("1.0.0-alpha.2", &sig);
        assert!(evaluate_manifest(&manifest.replace(&sig, ""), "1.0.0", &pubkey).is_err());
        assert!(
            evaluate_manifest(
                &manifest.replace("https://example.invalid", "http://example.invalid"),
                "1.0.0",
                &pubkey
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_prefix_version_and_untrusted_comment() {
        let (pubkey, sig) = test_material("1.0.0");
        let manifest = manifest_for("1.0.0-alpha.1", &sig);
        assert!(evaluate_manifest(&manifest, "0.9.0", &pubkey).is_err());
        let (pubkey, spoofed) = test_material_with_untrusted("1.0.0", "version:1.0.0-alpha.1");
        let manifest = manifest_for("1.0.0-alpha.1", &spoofed);
        assert!(evaluate_manifest(&manifest, "0.9.0", &pubkey).is_err());
    }

    #[test]
    fn rejects_bad_signature() {
        let (pubkey, sig) = test_material("1.0.0-alpha.2");
        let malformed = manifest_for("1.0.0-alpha.2", "Y2lnbmF0dXJl");
        assert!(evaluate_manifest(&malformed, "0.9.0", &pubkey).is_err());
        let tampered = manifest_for("1.0.0-alpha.2", &format!("{sig}AAAA"));
        assert!(evaluate_manifest(&tampered, "0.9.0", &pubkey).is_err());
    }

    #[test]
    fn failure_returns_error_envelope_and_honest_verification_label() {
        let failed = emit_check_result(true, "1.0.0", Err("offline".to_owned()), true);
        let err = failed.expect_err("fetch failure must return an error");
        assert_eq!(err.error_code, "update_check_failed");
        assert_eq!(err.request_state, RequestState::NotSent);
        assert!(emit_check_result(true, "1.0.0", Ok(("1.0.1".to_owned(), true)), true).is_ok());
        assert_eq!(
            update_payload(true, "1.0.0", None, false, "no_update")["verification"],
            "ed25519_trusted_comment"
        );
        assert_eq!(
            update_payload(false, "1.0.0", None, false, "not_configured")["verification"],
            "unconfigured"
        );
    }
}
