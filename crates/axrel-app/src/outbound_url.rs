//! Pure outbound URL policy for TLS enforcement and anti-SSRF protection.

use std::fmt;
use std::net::IpAddr;

use url::Url;

pub const INSECURE_HTTP_WARNING: &str =
    "[WARNING: INSECURE PLAINTEXT HTTP — credentials will be transmitted without TLS]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutboundUrlError {
    InvalidUrl(String),
    InsecureHttp { origin: String },
    BlockedMetadataHost { host: String },
    BlockedSelfLoop { origin: String },
}

impl fmt::Display for OutboundUrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(msg) => write!(f, "invalid outbound URL: {msg}"),
            Self::InsecureHttp { origin } => write!(
                f,
                "refusing to send secret credentials over plaintext http:// to non-loopback target {origin}; use https:// or explicitly set allow_insecure_http = true"
            ),
            Self::BlockedMetadataHost { host } => write!(
                f,
                "outbound request to cloud metadata endpoint '{host}' is blocked"
            ),
            Self::BlockedSelfLoop { origin } => write!(
                f,
                "outbound request to Axrel's own proxy listener ({origin}) is blocked to prevent self-loop SSRF"
            ),
        }
    }
}

impl std::error::Error for OutboundUrlError {}

/// Returns true when `host` resolves syntactically to a loopback or unspecified host
/// (including IPv4-mapped IPv6 such as `::ffff:127.0.0.1`, `0.0.0.0`, and `::`).
#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    let clean = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean == "localhost" || clean.ends_with(".localhost") {
        return true;
    }
    clean.parse::<IpAddr>().is_ok_and(|ip| {
        let canonical = ip.to_canonical();
        canonical.is_loopback() || canonical.is_unspecified()
    })
}

/// Returns true when an IP address falls into link-local (`169.254.0.0/16`, `fe80::/10`)
/// or AWS IPv6 IMDS (`fd00:ec2::254`) ranges, normalizing IPv4-mapped IPv6 addresses.
#[must_use]
pub fn is_blocked_metadata_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => {
            let seg0 = v6.segments()[0];
            let is_link_local = (seg0 & 0xffc0) == 0xfe80;
            let is_aws_imds = v6.segments() == [0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254];
            is_link_local || is_aws_imds
        }
    }
}

/// Validate a DNS-resolved IP address (and optional target port) against IMDS/link-local
/// SSRF and self-proxy loopback attacks (immune to `.nip.io` and DNS rebinding).
pub fn validate_resolved_ip(
    ip: IpAddr,
    target_port: Option<u16>,
    self_proxy_listen_addr: Option<&str>,
) -> Result<(), OutboundUrlError> {
    validate_resolved_ip_strict(ip, target_port, self_proxy_listen_addr, false)
}

/// Like [`validate_resolved_ip`], and when `require_loopback` is true (e.g. plaintext
/// `http://*.localhost` carrying secrets without `allow_insecure_http`), rejects any
/// resolved address that is not loopback.
pub fn validate_resolved_ip_strict(
    ip: IpAddr,
    target_port: Option<u16>,
    self_proxy_listen_addr: Option<&str>,
    require_loopback: bool,
) -> Result<(), OutboundUrlError> {
    let canonical = ip.to_canonical();
    if is_blocked_metadata_ip(canonical) {
        return Err(OutboundUrlError::BlockedMetadataHost {
            host: canonical.to_string(),
        });
    }
    if canonical.is_unspecified() {
        return Err(OutboundUrlError::BlockedSelfLoop {
            origin: canonical.to_string(),
        });
    }
    if require_loopback && !canonical.is_loopback() {
        return Err(OutboundUrlError::InsecureHttp {
            origin: canonical.to_string(),
        });
    }
    if let Some(proxy_addr) = self_proxy_listen_addr
        && let Some(proxy_port) = parse_listen_port(proxy_addr)
        && canonical.is_loopback()
        && target_port == Some(proxy_port)
    {
        return Err(OutboundUrlError::BlockedSelfLoop {
            origin: format!("{canonical}:{proxy_port}"),
        });
    }
    Ok(())
}

/// Returns true when `host` targets well-known cloud instance metadata services
/// or link-local IP ranges (`169.254.0.0/16`, `fe80::/10`, `fd00:ec2::254`).
#[must_use]
pub fn is_cloud_metadata_host(host: &str) -> bool {
    let clean = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if matches!(
        clean.as_str(),
        "169.254.169.254"
            | "169.254.170.2"
            | "fd00:ec2::254"
            | "metadata.google.internal"
            | "metadata.goog"
    ) {
        return true;
    }
    clean.parse::<IpAddr>().is_ok_and(is_blocked_metadata_ip)
}

/// Returns true when `raw_url` is a non-loopback plaintext `http://` URL.
#[must_use]
pub fn is_non_loopback_http(raw_url: &str) -> bool {
    let Ok(url) = Url::parse(raw_url.trim()) else {
        return false;
    };
    url.scheme().eq_ignore_ascii_case("http")
        && url.host_str().is_some_and(|host| !is_loopback_host(host))
}

fn parse_listen_port(listen_addr: &str) -> Option<u16> {
    let trimmed = listen_addr.trim();
    if let Ok(sock) = trimmed.parse::<std::net::SocketAddr>() {
        return Some(sock.port());
    }
    trimmed.rsplit_once(':')?.1.parse::<u16>().ok()
}

/// Validate an outbound HTTP/MCP/Provider URL before injecting credentials or sending traffic.
pub fn validate_outbound_url(
    raw_url: &str,
    carries_secret: bool,
    allow_insecure_http: bool,
    self_proxy_listen_addr: Option<&str>,
) -> Result<(), OutboundUrlError> {
    let url =
        Url::parse(raw_url.trim()).map_err(|e| OutboundUrlError::InvalidUrl(e.to_string()))?;
    let scheme = url.scheme().to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(OutboundUrlError::InvalidUrl(format!(
            "unsupported scheme '{scheme}'"
        )));
    }
    let Some(host) = url.host_str() else {
        return Err(OutboundUrlError::InvalidUrl("missing host".to_owned()));
    };
    if is_cloud_metadata_host(host) {
        return Err(OutboundUrlError::BlockedMetadataHost {
            host: host.to_owned(),
        });
    }
    let clean_host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if clean_host
        .parse::<IpAddr>()
        .is_ok_and(|ip| ip.to_canonical().is_unspecified())
    {
        return Err(OutboundUrlError::BlockedSelfLoop {
            origin: clean_host.to_owned(),
        });
    }
    let origin = match url.port_or_known_default() {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    };
    if let Some(proxy_addr) = self_proxy_listen_addr
        && let Some(proxy_port) = parse_listen_port(proxy_addr)
        && is_loopback_host(host)
        && url.port_or_known_default() == Some(proxy_port)
    {
        return Err(OutboundUrlError::BlockedSelfLoop { origin });
    }
    if carries_secret && scheme == "http" && !is_loopback_host(host) && !allow_insecure_http {
        return Err(OutboundUrlError::InsecureHttp { origin });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_https_for_non_loopback_secrets_unless_explicitly_opted_in() {
        assert!(validate_outbound_url("https://api.example.com/v1", true, false, None).is_ok());
        assert!(validate_outbound_url("http://127.0.0.1:8080/v1", true, false, None).is_ok());
        assert!(validate_outbound_url("http://localhost:3000/mcp", true, false, None).is_ok());
        assert!(validate_outbound_url("http://[::1]:9000/api", true, false, None).is_ok());
        assert!(validate_outbound_url("http://intranet.corp/public", false, false, None).is_ok());
        assert!(matches!(
            validate_outbound_url("http://api.example.com/v1", true, false, None),
            Err(OutboundUrlError::InsecureHttp { .. })
        ));
        assert!(validate_outbound_url("http://api.example.com/v1", true, true, None).is_ok());
    }

    #[test]
    fn blocks_cloud_metadata_and_self_proxy_loop() {
        for url in [
            "http://169.254.169.254/latest/meta-data/",
            "https://169.254.169.254/latest/meta-data/",
            "http://[fd00:ec2::254]/latest/meta-data/",
            "http://[::ffff:169.254.169.254]/latest/meta-data/",
            "http://metadata.google.internal/computeMetadata/v1/",
        ] {
            assert!(
                matches!(
                    validate_outbound_url(url, false, true, None),
                    Err(OutboundUrlError::BlockedMetadataHost { .. })
                ),
                "expected metadata block for {url}"
            );
        }
        assert!(matches!(
            validate_outbound_url(
                "http://127.0.0.1:38471/anthropic/v1/messages",
                false,
                true,
                Some("127.0.0.1:38471")
            ),
            Err(OutboundUrlError::BlockedSelfLoop { .. })
        ));
        assert!(matches!(
            validate_outbound_url(
                "http://localhost:38471/openai/v1/chat",
                true,
                true,
                Some("127.0.0.1:38471")
            ),
            Err(OutboundUrlError::BlockedSelfLoop { .. })
        ));
        assert!(
            validate_outbound_url(
                "http://127.0.0.1:38472/ok",
                true,
                false,
                Some("127.0.0.1:38471")
            )
            .is_ok()
        );
        // IPv4-mapped IPv6 and link-local ranges must be blocked via validate_resolved_ip.
        assert!(
            validate_resolved_ip(
                "::ffff:127.0.0.1".parse().unwrap(),
                Some(38471),
                Some("127.0.0.1:38471")
            )
            .is_err()
        );
        assert!(
            validate_resolved_ip("::ffff:169.254.169.254".parse().unwrap(), Some(80), None)
                .is_err()
        );
        assert!(validate_resolved_ip("fe80::1".parse().unwrap(), Some(80), None).is_err());
        assert!(validate_resolved_ip("169.254.1.2".parse().unwrap(), Some(80), None).is_err());
        assert!(validate_resolved_ip("93.184.216.34".parse().unwrap(), Some(443), None).is_ok());

        // Plaintext *.localhost carrying secrets requires resolved IP to be loopback.
        assert!(matches!(
            validate_resolved_ip_strict("93.184.216.34".parse().unwrap(), Some(80), None, true),
            Err(OutboundUrlError::InsecureHttp { .. })
        ));
        assert!(
            validate_resolved_ip_strict("127.0.0.1".parse().unwrap(), Some(8080), None, true)
                .is_ok()
        );
        assert!(
            validate_resolved_ip_strict(
                "::ffff:127.0.0.1".parse().unwrap(),
                Some(8080),
                None,
                true
            )
            .is_ok()
        );
        assert!(matches!(
            validate_resolved_ip_strict("0.0.0.0".parse().unwrap(), Some(8080), None, true),
            Err(OutboundUrlError::BlockedSelfLoop { .. })
        ));
    }
}
