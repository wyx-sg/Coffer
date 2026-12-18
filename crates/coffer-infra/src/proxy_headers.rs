//! Loopback Host validation and hop-by-hop header classification for the local proxy.

use std::collections::HashSet;

use axum::http::HeaderMap;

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
}
