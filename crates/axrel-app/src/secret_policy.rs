//! Pure secret-boundary policy: canonical destination targets, binding request
//! construction and binding-id encoding.

use axrel_domain::{HttpEnvConfig, SecretRef};
use sha2::{Digest, Sha256};
use url::Url;

use crate::http_tool_policy::LoadedHttpTool;
use crate::mcp_config::{McpServerConfig, McpTransportConfig};
pub use crate::outbound_url::{
    INSECURE_HTTP_WARNING, OutboundUrlError, is_cloud_metadata_host, is_loopback_host,
    is_non_loopback_http, validate_outbound_url,
};

/// Lowercase `scheme://host[:port]` for a URL; falls back to a trimmed string.
#[must_use]
pub fn canonical_origin(raw: &str) -> String {
    let trimmed = raw.trim();
    match Url::parse(trimmed) {
        Ok(url) => {
            let Some(host) = url.host_str() else {
                return trimmed.trim_end_matches('/').to_ascii_lowercase();
            };
            let scheme = url.scheme().to_ascii_lowercase();
            let host = host.to_ascii_lowercase();
            match url.port_or_known_default() {
                Some(port) => format!("{scheme}://{host}:{port}"),
                None => format!("{scheme}://{host}"),
            }
        }
        Err(_) => trimmed.trim_end_matches('/').to_ascii_lowercase(),
    }
}

/// Canonical URL (origin + path, no query/fragment, no trailing slash).
#[must_use]
pub fn canonical_http_url(raw: &str) -> String {
    let trimmed = raw.trim();
    match Url::parse(trimmed) {
        Ok(url) => {
            let Some(host) = url.host_str() else {
                return trimmed.trim_end_matches('/').to_ascii_lowercase();
            };
            let scheme = url.scheme().to_ascii_lowercase();
            let host = host.to_ascii_lowercase();
            let mut out = match url.port_or_known_default() {
                Some(port) => format!("{scheme}://{host}:{port}"),
                None => format!("{scheme}://{host}"),
            };
            let path = url.path().trim_end_matches('/');
            if !path.is_empty() {
                out.push_str(path);
            }
            out
        }
        Err(_) => trimmed.trim_end_matches('/').to_ascii_lowercase(),
    }
}

/// Provider secret destination: provider name + endpoint origin.
#[must_use]
pub fn provider_target(name: &str, base_url: &str) -> String {
    format!("provider:{name}@{}", canonical_origin(base_url))
}

/// MCP server secret destination bound to name + launch command/args/env digest.
#[must_use]
pub fn mcp_stdio_target(
    name: &str,
    command: &str,
    args: &[String],
    env: &std::collections::BTreeMap<String, String>,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"stdio-v2\0");
    hasher.update(command.as_bytes());
    for arg in args {
        hasher.update([0]);
        hasher.update(arg.as_bytes());
    }
    for (key, value) in env {
        hasher.update([0, b'E']);
        hasher.update(key.as_bytes());
        hasher.update([0]);
        if value.starts_with("secret://") {
            hasher.update(b"secret-env");
        } else {
            hasher.update(b"plain-env\0");
            hasher.update(value.as_bytes());
        }
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for byte in digest.iter().take(16) {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    format!("mcp:{name}:stdio:{hex}")
}

/// MCP HTTP secret destination bound to name + canonical URL.
#[must_use]
pub fn mcp_http_target(name: &str, url: &str) -> String {
    format!("mcp:{name}:http:{}", canonical_http_url(url))
}

/// MCP destination target for either transport.
#[must_use]
pub fn mcp_target(name: &str, transport: &McpTransportConfig) -> String {
    match transport {
        McpTransportConfig::Stdio { command, args, env } => {
            mcp_stdio_target(name, command, args, env)
        }
        McpTransportConfig::Http { url, .. } => mcp_http_target(name, url),
    }
}

/// HTTP tool secret destination: group + environment + endpoint origin.
#[must_use]
pub fn http_tool_target(group: &str, env: &str, base_url: &str) -> String {
    format!("http:{group}:{env}@{}", canonical_origin(base_url))
}

/// Synthetic binding key gating local command execution for channel bridges.
pub const CHANNEL_BRIDGE_EXEC_BINDING: &str = "__channel_bridge_exec__";

/// Channel secret destination: channel type + uid + endpoint origin (and bridge digest when applicable).
#[must_use]
pub fn channel_target(uid: &str, channel_type: &str, api_base_url: Option<&str>) -> String {
    channel_target_for_bridge(uid, channel_type, api_base_url, None, &[], None)
}

/// Channel destination binding including a cryptographic digest of `(bridge_command, bridge_args, sdk_dir)`
/// for subprocess-backed channels (`seatalk`, `external_bridge`) so unsealed `channels.toml` edits cannot
/// redirect secrets or execute arbitrary commands.
#[must_use]
pub fn channel_target_for_bridge(
    uid: &str,
    channel_type: &str,
    api_base_url: Option<&str>,
    bridge_command: Option<&str>,
    bridge_args: &[String],
    sdk_dir: Option<&str>,
) -> String {
    let origin = match api_base_url.map(str::trim).filter(|url| !url.is_empty()) {
        Some(url) => canonical_origin(url),
        None => match channel_type {
            "telegram" => "https://api.telegram.org:443".to_owned(),
            "seatalk" => "https://openapi.seatalk.io:443".to_owned(),
            _ => "default".to_owned(),
        },
    };
    let has_bridge_cfg = matches!(channel_type, "seatalk" | "external_bridge")
        || bridge_command.is_some_and(|v| !v.trim().is_empty())
        || !bridge_args.is_empty()
        || sdk_dir.is_some_and(|v| !v.trim().is_empty());
    if !has_bridge_cfg {
        return format!("channel:{channel_type}:{uid}@{origin}");
    }
    let mut hasher = Sha256::new();
    hasher.update(b"channel-bridge-v1\0");
    let cmd = bridge_command
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(if channel_type == "seatalk" {
            "axrel-seatalk-bridge"
        } else {
            ""
        });
    hasher.update(cmd.as_bytes());
    for arg in bridge_args {
        hasher.update([0]);
        hasher.update(arg.as_bytes());
    }
    hasher.update([0, b'S']);
    hasher.update(sdk_dir.map(str::trim).unwrap_or("").as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for byte in digest.iter().take(16) {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    format!("channel:{channel_type}:{uid}@{origin}#bridge:{hex}")
}

/// Extract every valid `secret://<name>` reference found in a string.
#[must_use]
pub fn secret_names_in(raw: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = raw;
    while let Some(idx) = rest.find("secret://") {
        let after = rest.get(idx + "secret://".len()..).unwrap_or("");
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .unwrap_or(after.len());
        let name = after.get(..end).unwrap_or("");
        if !name.is_empty() && !names.iter().any(|existing| existing == name) {
            names.push(name.to_owned());
        }
        let advance = idx + "secret://".len() + end.max(1);
        match rest.get(advance..) {
            Some(next) => rest = next,
            None => break,
        }
    }
    names
}

#[must_use]
pub fn encode_binding_id(target: &str) -> String {
    target
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[must_use]
pub fn decode_binding_id(raw: &str) -> Option<String> {
    if !raw.len().is_multiple_of(2) || !raw.is_ascii() {
        return None;
    }
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    let chars: Vec<char> = raw.chars().collect();
    for pair in chars.chunks(2) {
        let hex: String = pair.iter().collect();
        bytes.push(u8::from_str_radix(&hex, 16).ok()?);
    }
    String::from_utf8(bytes).ok()
}

#[must_use]
pub fn local_process_target(argv0: &str, cwd: &str) -> String {
    let clean_argv = argv0.trim();
    let clean_cwd = cwd.trim();
    match (clean_argv.is_empty(), clean_cwd.is_empty()) {
        (true, true) => "local_process".to_owned(),
        (false, true) => format!("local_process:{clean_argv}"),
        (true, false) => format!("local_process:@{clean_cwd}"),
        (false, false) => format!("local_process:{clean_argv}@{clean_cwd}"),
    }
}

#[must_use]
pub fn binding_kind(target: &str) -> &'static str {
    if target.starts_with("provider:") {
        "provider"
    } else if target.starts_with("mcp:") {
        "mcp"
    } else if target.starts_with("http:") {
        "http_tool"
    } else if target.starts_with("channel:") {
        "channel"
    } else if target == "local_process" || target.starts_with("local_process:") {
        "local_process"
    } else {
        "other"
    }
}

#[must_use]
pub fn normalize_secret_uri(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("secret://") {
        trimmed.to_owned()
    } else {
        format!("secret://{trimmed}")
    }
}

fn push_unique(list: &mut Vec<String>, name: String) {
    if !name.is_empty() && !list.contains(&name) {
        list.push(name);
    }
}

/// Build a human-readable approval summary for a provider destination binding.
#[must_use]
pub fn provider_binding_summary(
    name: &str,
    secret_name: &str,
    base_url: &str,
    allow_insecure_http: bool,
) -> String {
    let origin = canonical_origin(base_url);
    let mut summary =
        format!("Allow secret://{secret_name} to be sent to provider '{name}' at {origin}");
    if allow_insecure_http && is_non_loopback_http(base_url) {
        summary.push(' ');
        summary.push_str(INSECURE_HTTP_WARNING);
    }
    summary
}

/// Synthetic binding key gating local command execution for zero-secret stdio MCP servers.
pub const MCP_STDIO_EXEC_BINDING: &str = "__mcp_stdio_exec__";

/// Build binding requests for an MCP server's configured secrets and stdio execution.
#[must_use]
pub fn mcp_binding_requests(cfg: &McpServerConfig) -> Vec<(String, String, String)> {
    let target = mcp_target(&cfg.name, &cfg.transport);
    let mut secrets = Vec::new();
    let (kind, warn_insecure, stdio_command) = match &cfg.transport {
        McpTransportConfig::Stdio { command, env, .. } => {
            for value in env.values() {
                if let Some(name) = value.strip_prefix("secret://") {
                    push_unique(&mut secrets, name.to_owned());
                }
            }
            ("stdio", false, Some(command.as_str()))
        }
        McpTransportConfig::Http {
            url,
            headers,
            allow_insecure_http,
        } => {
            for value in headers.values() {
                for name in secret_names_in(value) {
                    push_unique(&mut secrets, name);
                }
            }
            (
                "http",
                *allow_insecure_http && is_non_loopback_http(url),
                None,
            )
        }
    };
    if secrets.is_empty()
        && let Some(command) = stdio_command
    {
        return vec![(
            MCP_STDIO_EXEC_BINDING.to_owned(),
            target,
            format!(
                "Allow stdio MCP server '{}' to execute local command `{command}`",
                cfg.name
            ),
        )];
    }
    secrets
        .into_iter()
        .map(|secret| {
            let mut summary = format!(
                "Allow secret://{secret} to be used by MCP server '{}' ({kind})",
                cfg.name
            );
            if warn_insecure {
                summary.push(' ');
                summary.push_str(INSECURE_HTTP_WARNING);
            }
            (secret, target.clone(), summary)
        })
        .collect()
}

/// Build binding requests for an HTTP tool environment's auth and secret headers.
#[must_use]
pub fn http_binding_requests(
    tool: &LoadedHttpTool,
    env_name: &str,
    env_cfg: &HttpEnvConfig,
) -> Vec<(String, String, String)> {
    let target = http_tool_target(&tool.group.group.name, env_name, &env_cfg.base_url);
    let mut secrets = Vec::new();
    if let Some(auth) = &env_cfg.auth
        && let Ok(secret_ref) = auth.secret_ref()
    {
        push_unique(&mut secrets, secret_ref.name().to_owned());
    }
    for raw in env_cfg.secret_headers.values() {
        if let Ok(secret_ref) = SecretRef::parse(raw) {
            push_unique(&mut secrets, secret_ref.name().to_owned());
        }
    }
    let origin = canonical_origin(&env_cfg.base_url);
    let warn_insecure = env_cfg.allow_insecure_http && is_non_loopback_http(&env_cfg.base_url);
    secrets
        .into_iter()
        .map(|secret| {
            let mut summary = format!(
                "Allow secret://{secret} to be sent to HTTP tool group '{}' ({env_name}) at {origin}",
                tool.group.group.name
            );
            if warn_insecure {
                summary.push(' ');
                summary.push_str(INSECURE_HTTP_WARNING);
            }
            (secret, target.clone(), summary)
        })
        .collect()
}

#[cfg(test)]
#[path = "secret_policy_tests.rs"]
mod tests;
