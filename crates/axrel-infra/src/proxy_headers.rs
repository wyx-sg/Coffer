//! Loopback Host validation and hop-by-hop header classification for the local proxy.

use std::collections::{HashMap, HashSet};

use axum::http::{HeaderMap, HeaderValue};
use axum::response::Response;

pub(crate) fn is_loopback_host(host: &str) -> bool {
    let host = host.trim().to_ascii_lowercase();
    if let Some(rest) = host.strip_prefix("[::1]") {
        if rest.is_empty() {
            return true;
        }
        return rest
            .strip_prefix(':')
            .is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()));
    }
    let (name, port) = host
        .rsplit_once(':')
        .map_or((host.as_str(), None), |(name, port)| (name, Some(port)));
    if name.contains(':') {
        return false;
    }
    if let Some(port) = port
        && (port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    matches!(name, "127.0.0.1" | "localhost")
}

pub(crate) fn is_hop_by_hop(lower: &str) -> bool {
    matches!(
        lower,
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
    )
}

/// Header names nominated by `Connection:` headers (RFC 9110 §7.6.1).
pub(crate) fn connection_header_names(headers: &HeaderMap) -> HashSet<String> {
    let mut names = HashSet::new();
    for value in headers.get_all("connection") {
        let Ok(text) = value.to_str() else {
            continue;
        };
        for token in text.split(',') {
            let name = token.trim().to_ascii_lowercase();
            if !name.is_empty() {
                names.insert(name);
            }
        }
    }
    names
}

/// Validate and build the upstream proxy URL, rejecting path-traversal segments (`..`,
/// `.%2e`, `%2e.`, `%2e%2e`, `\`), origin escapes, path-prefix escapes, and self-proxy loopback SSRF.
pub(crate) fn build_safe_proxy_target_url(
    upstream_base: &str,
    rest: &str,
    query: Option<&str>,
    self_proxy_listen_addr: Option<&str>,
) -> Result<String, &'static str> {
    if rest.contains('\\')
        || rest.contains('#')
        || rest.contains('?')
        || rest.chars().any(char::is_control)
        || rest.split('/').any(|seg| {
            let lower = seg.to_ascii_lowercase();
            let decoded_dots = lower.replace("%2e", ".");
            decoded_dots == ".."
                || decoded_dots == "."
                || lower.contains("%2f")
                || lower.contains("%5c")
        })
    {
        return Err("invalid path segment");
    }
    let base_trimmed = upstream_base.trim_end_matches('/');
    let base_url = reqwest::Url::parse(base_trimmed).map_err(|_| "invalid upstream base")?;
    let mut target_url = format!("{base_trimmed}/{rest}");
    if let Some(q) = query {
        target_url.push('?');
        target_url.push_str(q);
    }
    let parsed = reqwest::Url::parse(&target_url).map_err(|_| "invalid target url")?;
    if parsed.scheme() != base_url.scheme()
        || parsed.host_str() != base_url.host_str()
        || parsed.port_or_known_default() != base_url.port_or_known_default()
    {
        return Err("upstream origin escape rejected");
    }
    let base_path = base_url.path().trim_end_matches('/');
    if !base_path.is_empty() {
        let target_path = parsed.path();
        if target_path != base_path && !target_path.starts_with(&format!("{base_path}/")) {
            return Err("upstream path prefix escape rejected");
        }
    }
    axrel_app::outbound_url::validate_outbound_url(
        &target_url,
        false,
        true,
        self_proxy_listen_addr,
    )
    .map_err(|_| "blocked outbound target")?;
    Ok(target_url)
}

#[cfg(feature = "full")]
pub(crate) fn locate_proxy_binary() -> Option<std::path::PathBuf> {
    #[cfg(any(debug_assertions, feature = "e2e"))]
    if let Ok(explicit) = std::env::var("AXREL_PROXY_BIN")
        && !explicit.trim().is_empty()
    {
        let path = std::path::PathBuf::from(explicit);
        return path.is_file().then_some(path);
    }
    let candidate = std::env::current_exe().ok()?.parent()?.join("axrel-proxy");
    candidate.is_file().then_some(candidate)
}

pub(crate) fn build_route_clients(
    routes: &HashMap<String, crate::proxy::ProviderRoute>,
    listen_addr: Option<&str>,
) -> HashMap<String, reqwest::Client> {
    routes
        .iter()
        .map(|(k, r)| {
            let resolver =
                crate::outbound_dns::SafeDnsResolver::for_url(&r.upstream_base, listen_addr);
            let client = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(std::time::Duration::from_secs(15))
                .read_timeout(std::time::Duration::from_secs(300))
                .pool_max_idle_per_host(16)
                .dns_resolver(resolver)
                .build()
                .unwrap_or_else(|_| {
                    crate::outbound_dns::SafeDnsResolver::proxy_client_for_listen_addr(listen_addr)
                });
            (k.clone(), client)
        })
        .collect()
}

pub(crate) fn traced(response: Response, trace_id: &str) -> Response {
    let (mut parts, body) = response.into_parts();
    if let Ok(value) = HeaderValue::from_str(trace_id) {
        parts.headers.insert("x-axrel-trace", value);
    }
    Response::from_parts(parts, body)
}

pub(crate) fn verify_local_token(
    headers: &HeaderMap,
    tokens: &HashMap<String, String>,
) -> Option<String> {
    let presented = extract_bearer(headers)?;
    let mut matched: Option<String> = None;
    for (agent, expected) in tokens {
        if constant_time_eq(presented.as_bytes(), expected.as_bytes()) {
            matched = Some(agent.clone());
        }
    }
    matched
}

fn extract_bearer(headers: &HeaderMap) -> Option<&str> {
    if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok())
        && let Some(tok) = auth.strip_prefix("Bearer ")
    {
        return Some(tok);
    }
    if let Some(key) = headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
        return Some(key);
    }
    headers.get("x-goog-api-key").and_then(|v| v.to_str().ok())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .fold(0u8, |acc, (&x, &y)| acc | (x ^ y))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_host_validation_rejects_bad_ipv6_port_and_accepts_case() {
        assert!(is_loopback_host("[::1]"));
        assert!(is_loopback_host("[::1]:38471"));
        assert!(!is_loopback_host("[::1]:evil.com"));
        assert!(!is_loopback_host("[::1]:"));
        assert!(!is_loopback_host("[::1]:12x"));
        assert!(is_loopback_host("LOCALHOST:38470"));
        assert!(is_loopback_host("127.0.0.1:80"));
        assert!(!is_loopback_host("localhost.evil:80"));
    }

    #[test]
    fn connection_nominated_headers_are_parsed_case_insensitively() {
        let mut headers = HeaderMap::new();
        headers.insert("connection", "X-Internal, Keep-Alive".parse().unwrap());
        headers.append("connection", "X-Another".parse().unwrap());
        let names = connection_header_names(&headers);
        assert!(names.contains("x-internal"));
        assert!(names.contains("keep-alive"));
        assert!(names.contains("x-another"));
    }

    #[test]
    fn build_safe_proxy_target_url_blocks_traversal_and_escapes() {
        for bad in [
            "../admin",
            "v1/../../secret",
            "%2e%2e/secret",
            ".%2e/secret",
            "%2e./secret",
            "%2E%2E/secret",
            "a%2fb/c",
            "a%5cb/c",
            "a\\b",
            "v1#fragment",
            "v1?injected=1",
            "v1\r\nX-Injected: 1",
        ] {
            assert!(
                build_safe_proxy_target_url("https://api.example.com/v1", bad, None, None).is_err(),
                "expected rejection for {bad}"
            );
        }
        // Self-proxy loopback SSRF is rejected.
        assert!(
            build_safe_proxy_target_url(
                "http://127.0.0.1:38471/anthropic",
                "v1/messages",
                None,
                Some("127.0.0.1:38471"),
            )
            .is_err()
        );
        // Valid paths with query pass cleanly.
        assert_eq!(
            build_safe_proxy_target_url(
                "https://api.example.com/v1/",
                "messages",
                Some("beta=true"),
                Some("127.0.0.1:38471"),
            )
            .unwrap(),
            "https://api.example.com/v1/messages?beta=true"
        );
    }

    #[test]
    fn verify_local_token_supports_bearer_api_key_and_gemini_header() {
        let mut tokens = HashMap::new();
        tokens.insert("claude".to_owned(), "tok-secret-123".to_owned());

        let mut h1 = HeaderMap::new();
        h1.insert("authorization", "Bearer tok-secret-123".parse().unwrap());
        assert_eq!(verify_local_token(&h1, &tokens).as_deref(), Some("claude"));

        let mut h2 = HeaderMap::new();
        h2.insert("x-api-key", "tok-secret-123".parse().unwrap());
        assert_eq!(verify_local_token(&h2, &tokens).as_deref(), Some("claude"));

        let mut h3 = HeaderMap::new();
        h3.insert("x-goog-api-key", "tok-secret-123".parse().unwrap());
        assert_eq!(verify_local_token(&h3, &tokens).as_deref(), Some("claude"));

        let mut h4 = HeaderMap::new();
        h4.insert("authorization", "Bearer wrong".parse().unwrap());
        assert!(verify_local_token(&h4, &tokens).is_none());
    }
}
