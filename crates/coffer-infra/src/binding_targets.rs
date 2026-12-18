//! Canonical secret-destination binding targets shared by providers, MCP servers
//! and declarative HTTP tools.

use reqwest::Url;
use sha2::{Digest, Sha256};

use crate::mcp_config::McpTransportConfig;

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

/// MCP server secret destination bound to name + launch command/args digest.
#[must_use]
pub fn mcp_stdio_target(name: &str, command: &str, args: &[String]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(command.as_bytes());
    for arg in args {
        hasher.update([0]);
        hasher.update(arg.as_bytes());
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
        McpTransportConfig::Stdio { command, args, .. } => mcp_stdio_target(name, command, args),
        McpTransportConfig::Http { url, .. } => mcp_http_target(name, url),
    }
}

/// HTTP tool secret destination: group + environment + endpoint origin.
#[must_use]
pub fn http_tool_target(group: &str, env: &str, base_url: &str) -> String {
    format!("http:{group}:{env}@{}", canonical_origin(base_url))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_targets_include_endpoint_identity() {
        assert_eq!(
            provider_target("corp", "https://GW.Example.com/v1"),
            "provider:corp@https://gw.example.com:443"
        );
        assert_ne!(
            provider_target("corp", "https://a.example.com"),
            provider_target("corp", "https://b.example.com")
        );
        let args = vec!["-y".to_owned(), "mcp-jira".to_owned()];
        assert_eq!(
            mcp_stdio_target("jira", "npx", &args),
            mcp_stdio_target("jira", "npx", &args)
        );
        assert_ne!(
            mcp_stdio_target("jira", "npx", &args),
            mcp_stdio_target("jira", "npx", &["-y".to_owned(), "other".to_owned()])
        );
        assert_eq!(
            http_tool_target("jira", "live", "https://jira.example.com/rest/"),
            "http:jira:live@https://jira.example.com:443"
        );
    }

    #[test]
    fn extracts_embedded_secret_references() {
        let names = secret_names_in("Bearer secret://api-token and secret://api-token");
        assert_eq!(names, vec!["api-token"]);
        assert!(secret_names_in("plain").is_empty());
    }
}
