//! `axrel support-bundle [--out <path>]`: sanitized diagnostic `.tar.gz` generator.
//!
//! Strips `secret://` references, common API keys/tokens, local proxy bearer tokens,
//! and anonymizes `$HOME` / user profile paths to `~` before writing a `0600` tarball.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use axrel_app::collect_status;
use axrel_domain::StreamMasker;
use axrel_infra::{AxrelPaths, HostEnvironment};
use axrel_ipc::{AgentErrorEnvelope, StatusSnapshot};
use flate2::Compression;
use flate2::write::GzEncoder;
use regex::Regex;
use serde_json::{Value, json};
use tar::{Builder, Header};

use crate::term_style;

const MAX_LOG_TAIL_BYTES: usize = 200 * 1024;
const MAX_LOG_TAIL_LINES: usize = 500;

struct RedactPatterns {
    secret_uri: Option<Regex>,
    bearer: Option<Regex>,
    kv_secret: Option<Regex>,
    known_tokens: Option<Regex>,
    telegram_bot: Option<Regex>,
    url_creds: Option<Regex>,
    pem_block: Option<Regex>,
    unix_home: Option<Regex>,
}

fn patterns() -> &'static RedactPatterns {
    static PATS: OnceLock<RedactPatterns> = OnceLock::new();
    PATS.get_or_init(|| RedactPatterns {
        secret_uri: Regex::new(r"secret://[A-Za-z0-9._/@:-]+").ok(),
        bearer: Regex::new(r"(?i)\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=-]{8,}").ok(),
        kv_secret: Regex::new(
            r#"(?i)\b(api[_-]?key|access[_-]?token|refresh[_-]?token|auth[_-]?token|bot[_-]?token|app[_-]?secret|client[_-]?secret|session[_-]?token|passphrase|private[_-]?key|secret[_-]?value|password|passwd|x-api-key|x-axrel-tool-session|x-axrel-channel-turn-token|authorization|cookie)\b(\s*["']?\s*[:=]\s*["']?)([^\s"',}\]]{4,})"#,
        )
        .ok(),
        known_tokens: Regex::new(
            r"\b(?:sk-[A-Za-z0-9_-]{8,}|gh[pousr]_[A-Za-z0-9]{12,}|github_pat_[A-Za-z0-9_]{12,}|xox[baprs]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{20,}|AKIA[0-9A-Z]{16}|eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}|cf_tok_[A-Za-z0-9_-]{8,})\b",
        )
        .ok(),
        telegram_bot: Regex::new(r"/bot\d+:[A-Za-z0-9_-]{20,}").ok(),
        url_creds: Regex::new(r"://[^/\s:@]+:[^/\s@]+@").ok(),
        pem_block: Regex::new(r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----").ok(),
        unix_home: Regex::new(r"(?:/Users|/home)/[A-Za-z0-9._-]+").ok(),
    })
}

fn replace_opt(re: &Option<Regex>, text: &str, rep: &str) -> String {
    match re {
        Some(regex) => regex.replace_all(text, rep).into_owned(),
        None => text.to_owned(),
    }
}

/// Thoroughly sanitize text for external sharing: strip secret refs/tokens and anonymize `$HOME`.
#[must_use]
pub fn redact_bundle_text(input: &str, user_home: &Path, extra_secrets: &[Vec<u8>]) -> String {
    let mut text = if extra_secrets.is_empty() {
        input.to_owned()
    } else {
        let masker = StreamMasker::new(extra_secrets);
        masker.mask_str(input)
    };

    let pats = patterns();
    text = replace_opt(&pats.pem_block, &text, "[REDACTED_PRIVATE_KEY]");
    text = replace_opt(&pats.secret_uri, &text, "secret://[REDACTED]");
    text = replace_opt(&pats.telegram_bot, &text, "/bot[REDACTED]");
    text = replace_opt(&pats.url_creds, &text, "://[REDACTED]@");
    text = replace_opt(&pats.bearer, &text, "$1 [REDACTED]");
    text = replace_opt(&pats.kv_secret, &text, "$1$2[REDACTED]");
    text = replace_opt(&pats.known_tokens, &text, "[REDACTED_TOKEN]");

    let home_str = user_home.display().to_string();
    if !home_str.is_empty() && home_str != "/" {
        text = text.replace(&home_str, "~");
    }
    if let Ok(env_home) = std::env::var("HOME")
        && !env_home.is_empty()
        && env_home != "/"
    {
        text = text.replace(&env_home, "~");
    }
    replace_opt(&pats.unix_home, &text, "~")
}

fn collect_local_token_literals(paths: &AxrelPaths) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let token_file = paths.local_dir().join("proxy-tokens.json");
    if let Ok(raw) = fs::read_to_string(&token_file)
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
        && let Some(obj) = val.as_object()
    {
        // Current schema nests tokens under `{"tokens": {"claude": "<hex>", ...}}`.
        let nested = obj.get("tokens").and_then(Value::as_object);
        let map = nested.unwrap_or(obj);
        for v in map.values() {
            if let Some(s) = v.as_str()
                && s.len() >= 8
            {
                out.push(s.as_bytes().to_vec());
            }
        }
    }
    let token_dir = paths.local_dir().join("proxy-tokens");
    if let Ok(entries) = fs::read_dir(&token_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file()
                && let Ok(raw) = fs::read_to_string(&p)
            {
                let trimmed = raw.trim();
                if trimmed.len() >= 8 {
                    out.push(trimmed.as_bytes().to_vec());
                }
            }
        }
    }
    out
}

fn read_daemon_log_tail(paths: &AxrelPaths) -> String {
    let log_path = axrel_infra::logging::daemon_log_path(paths);
    let Ok(bytes) = fs::read(&log_path) else {
        return String::new();
    };
    let slice = if bytes.len() > MAX_LOG_TAIL_BYTES {
        bytes.get(bytes.len() - MAX_LOG_TAIL_BYTES..).unwrap_or(&[])
    } else {
        &bytes
    };
    let text = String::from_utf8_lossy(slice);
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(MAX_LOG_TAIL_LINES);
    lines.get(start..).unwrap_or(&[]).join("\n")
}

fn append_tar_entry<W: Write>(
    builder: &mut Builder<W>,
    name: &str,
    data: &[u8],
) -> std::io::Result<()> {
    let mut header = Header::new_gnu();
    header.set_size(u64::try_from(data.len()).unwrap_or(0));
    header.set_mode(0o644);
    header.set_cksum();
    builder.append_data(&mut header, name, data)
}

/// Build a sanitized `.tar.gz` bundle from pre-collected JSON payloads and local daemon logs.
pub fn write_support_bundle_archive(
    out_path: &Path,
    paths: &AxrelPaths,
    user_home: &Path,
    status_json: &Value,
    doctor_json: &Value,
    extra_secrets: &[Vec<u8>],
) -> Result<usize, String> {
    let mut secrets = collect_local_token_literals(paths);
    secrets.extend(extra_secrets.iter().cloned());

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let meta = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "security_tier": axrel_infra::detect_security_tier().as_str(),
        "generated_at_epoch": now,
        "home": "~",
    });

    let meta_str = serde_json::to_string_pretty(&meta).unwrap_or_else(|_| "{}".to_owned());
    let status_raw = serde_json::to_string_pretty(status_json).unwrap_or_else(|_| "{}".to_owned());
    let doctor_raw = serde_json::to_string_pretty(doctor_json).unwrap_or_else(|_| "{}".to_owned());
    let log_raw = read_daemon_log_tail(paths);

    let entries = [
        (
            "meta.json",
            redact_bundle_text(&meta_str, user_home, &secrets),
        ),
        (
            "status.json",
            redact_bundle_text(&status_raw, user_home, &secrets),
        ),
        (
            "doctor.json",
            redact_bundle_text(&doctor_raw, user_home, &secrets),
        ),
        (
            "daemon.log",
            redact_bundle_text(&log_raw, user_home, &secrets),
        ),
    ];

    let mut compressed = Vec::new();
    {
        let encoder = GzEncoder::new(&mut compressed, Compression::default());
        let mut tar = Builder::new(encoder);
        for (name, content) in &entries {
            append_tar_entry(&mut tar, name, content.as_bytes()).map_err(|e| e.to_string())?;
        }
        let encoder = tar.into_inner().map_err(|e| e.to_string())?;
        encoder.finish().map_err(|e| e.to_string())?;
    }

    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    axrel_infra::fs_atomic::write_0600_atomic(out_path, &compressed).map_err(|e| e.to_string())?;
    Ok(compressed.len())
}

pub async fn cmd_support_bundle(
    paths: &AxrelPaths,
    out: Option<PathBuf>,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let user_home = axrel_infra::reconciler::user_home_dir();
    let status_val =
        match crate::uds_client::send_json(&paths.agent_sock(), "GET", "/v1/status", None).await {
            Ok((200, body)) => serde_json::from_str::<Value>(&body).ok(),
            _ => None,
        }
        .unwrap_or_else(|| {
            let env = HostEnvironment::from_paths(paths.clone());
            let snap: StatusSnapshot = collect_status(&env, 0);
            serde_json::to_value(snap).unwrap_or_else(|_| json!({}))
        });

    let doctor_val =
        match crate::uds_client::send_json(&paths.agent_sock(), "GET", "/v1/doctor", None).await {
            Ok((200, body)) => serde_json::from_str::<Value>(&body).ok(),
            _ => None,
        }
        .unwrap_or_else(|| {
            json!({
                "version": env!("CARGO_PKG_VERSION"),
                "home_dir": paths.home().display().to_string(),
                "security_tier": axrel_infra::detect_security_tier().as_str(),
                "daemon_reachable": false,
                "ok": false,
                "checks": [],
            })
        });

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let out_path =
        out.unwrap_or_else(|| PathBuf::from(format!("axrel-support-bundle-{now}.tar.gz")));
    let size =
        write_support_bundle_archive(&out_path, paths, &user_home, &status_val, &doctor_val, &[])
            .map_err(|e| {
            crate::make_err(
                "support_bundle_failed",
                e,
                "Verify write permissions for the --out path",
            )
        })?;

    if json {
        println!(
            "{}",
            json!({
                "ok": true,
                "path": out_path.display().to_string(),
                "size_bytes": size,
                "sanitized": true,
                "files": ["meta.json", "status.json", "doctor.json", "daemon.log"],
            })
        );
    } else {
        let color = term_style::stdout_color_enabled(false);
        println!(
            "{} {} ({size} bytes, secrets & home path redacted)",
            term_style::ok_text("support bundle written:", color),
            out_path.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::GzDecoder;
    use std::io::Read;

    #[test]
    fn support_bundle_never_leaks_injected_secrets_tokens_or_home_paths() {
        let tmp = std::env::temp_dir().join(format!(
            "axrel-bundle-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&tmp);
        let fake_home = tmp.join("Users/alice_secret_user");
        let axrel_home = fake_home.join(".axrel-v2");
        let paths = AxrelPaths::new(axrel_home.clone());
        paths.ensure_layout().unwrap();

        let fake_api_key = "sk-live-fake-super-secret-99887766";
        let fake_gh_token = "ghp_FakeGitHubSecretToken123456789";
        let fake_proxy_tok =
            axrel_infra::proxy_tokens::ensure_agent_token(&paths.local_dir(), "claude").unwrap();
        let fake_opencode_tok = "opencode-file-bearer-secret-998877";
        let token_dir = paths.local_dir().join("proxy-tokens");
        fs::create_dir_all(&token_dir).unwrap();
        fs::write(token_dir.join("opencode"), fake_opencode_tok).unwrap();

        let log_path = axrel_infra::logging::daemon_log_path(&paths);
        fs::create_dir_all(log_path.parent().unwrap()).unwrap();
        fs::write(
            &log_path,
            format!(
                "path={}/vault token={} auth=Bearer {} ref=secret://prod_stripe_key proxy={} oc={}\n",
                fake_home.display(),
                fake_api_key,
                fake_gh_token,
                fake_proxy_tok,
                fake_opencode_tok
            ),
        )
        .unwrap();

        let status = json!({
            "home_dir": axrel_home.display().to_string(),
            "note": format!("api_key={fake_api_key}"),
        });
        let doctor = json!({
            "home_dir": axrel_home.display().to_string(),
            "checks": [{"message": format!("checked {}/vault with secret://db_pass", fake_home.display())}],
        });

        let out_tar = tmp.join("bundle.tar.gz");
        let size =
            write_support_bundle_archive(&out_tar, &paths, &fake_home, &status, &doctor, &[])
                .unwrap();
        assert!(size > 0);

        let file = fs::File::open(&out_tar).unwrap();
        let gz = GzDecoder::new(file);
        let mut archive = tar::Archive::new(gz);
        let mut names = Vec::new();
        for entry in archive.entries().unwrap() {
            let mut entry = entry.unwrap();
            let name = entry.path().unwrap().display().to_string();
            let mut body = String::new();
            entry.read_to_string(&mut body).unwrap();
            assert!(!body.contains(fake_api_key), "leaked api key in {name}");
            assert!(!body.contains(fake_gh_token), "leaked gh token in {name}");
            assert!(
                !body.contains(&fake_proxy_tok),
                "leaked proxy tok in {name}"
            );
            assert!(
                !body.contains(fake_opencode_tok),
                "leaked opencode token file in {name}"
            );
            assert!(
                !body.contains("alice_secret_user"),
                "leaked username path in {name}: {body}"
            );
            assert!(
                !body.contains("prod_stripe_key") && !body.contains("db_pass"),
                "leaked secret:// name in {name}: {body}"
            );
            names.push(name);
        }
        assert_eq!(names.len(), 4);
        let _ = fs::remove_dir_all(&tmp);
    }
}
