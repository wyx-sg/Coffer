//! CLI handlers for `coffer update check`: fetch signed updater manifest metadata.

use std::time::Duration;

use clap::Subcommand;
use coffer_ipc::AgentErrorEnvelope;
use semver::Version;

use crate::ops_view_cmd::json_string;

const UPDATE_ENDPOINT: &str =
    "https://github.com/wyx-sg/Coffer/releases/latest/download/latest.json";

#[derive(Subcommand)]
pub enum UpdateCommand {
    /// Check the latest release metadata
    Check,
}

fn updater_configured() -> bool {
    option_env!("COFFER_UPDATER_PUBKEY")
        .map(|value| !value.trim().is_empty())
        .unwrap_or(false)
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
        "verification": if configured { "ed25519" } else { "unconfigured" },
        "notes_url": serde_json::Value::Null,
    })
}

fn evaluate_manifest(body: &str, current_version: &str) -> Result<(String, bool), String> {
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
    let _ = signature;
    let url = platform
        .get("url")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| value.starts_with("https://"))
        .ok_or_else(|| "latest.json url must be https".to_owned())?;
    let _ = url;
    let current = Version::parse(current_version)
        .map_err(|err| format!("invalid current version {current_version}: {err}"))?;
    let latest = Version::parse(version.trim_start_matches('v'))
        .map_err(|err| format!("invalid latest version {version}: {err}"))?;
    Ok((version.to_owned(), latest > current))
}

async fn fetch_latest(current_version: &str) -> Result<(String, bool), String> {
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
    evaluate_manifest(&body, current_version)
}

pub async fn run_update_cmd(action: UpdateCommand, json: bool) -> Result<(), AgentErrorEnvelope> {
    match action {
        UpdateCommand::Check => {
            let current_version = env!("CARGO_PKG_VERSION");
            let configured = updater_configured();
            if !configured {
                let payload = update_payload(false, current_version, None, false, "not_configured");
                if json {
                    println!("{}", json_string(&payload));
                } else {
                    println!("updater is not configured in this build (current {current_version})");
                }
                return Ok(());
            }
            let (payload, message) = match fetch_latest(current_version).await {
                Ok((latest, available)) => {
                    let status = if available { "available" } else { "no_update" };
                    let payload = update_payload(
                        true,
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
                    (payload, message)
                }
                Err(err) => {
                    let status = format!("error: {err}");
                    let payload = update_payload(true, current_version, None, false, &status);
                    (payload, format!("update check failed: {err}"))
                }
            };
            if json {
                println!("{}", json_string(&payload));
            } else {
                println!("{message}");
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"{
        "version": "1.0.0-alpha.2",
        "notes": "test",
        "pub_date": "2026-12-18T00:00:00Z",
        "platforms": {
            "darwin-aarch64": {
                "signature": "c2lnbmF0dXJl",
                "url": "https://example.invalid/Coffer.app.tar.gz"
            }
        }
    }"#;

    #[test]
    fn evaluates_update_availability() {
        assert_eq!(
            evaluate_manifest(MANIFEST, "1.0.0-alpha.1").unwrap(),
            ("1.0.0-alpha.2".to_owned(), true)
        );
        assert_eq!(
            evaluate_manifest(MANIFEST, "1.0.0-alpha.2").unwrap(),
            ("1.0.0-alpha.2".to_owned(), false)
        );
    }

    #[test]
    fn rejects_manifest_without_apple_silicon_platform() {
        let manifest = MANIFEST.replace("darwin-aarch64", "linux-x86_64");
        assert!(evaluate_manifest(&manifest, "1.0.0").is_err());
    }

    #[test]
    fn rejects_empty_signature_or_non_https_url() {
        let no_sig = MANIFEST.replace("c2lnbmF0dXJl", "");
        assert!(evaluate_manifest(&no_sig, "1.0.0").is_err());
        let no_https = MANIFEST.replace("https://example.invalid", "http://example.invalid");
        assert!(evaluate_manifest(&no_https, "1.0.0").is_err());
    }
}
