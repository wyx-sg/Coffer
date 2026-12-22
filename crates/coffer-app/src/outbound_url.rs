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
                "outbound request to Coffer's own proxy listener ({origin}) is blocked to prevent self-loop SSRF"
            ),
        }
    }
}

impl std::error::Error for OutboundUrlError {}

/// Returns true when `host` resolves syntactically to a loopback host.
#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    let clean = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if clean == "localhost" || clean.ends_with(".localhost") {
        return true;
    }
    clean.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Returns true when `host` targets well-known cloud instance metadata services.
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
    if let Ok(ip) = clean.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                let octets = v4.octets();
                octets == [169, 254, 169, 254] || octets == [169, 254, 170, 2]
            }
            IpAddr::V6(v6) => {
                if let Some(mapped) = v6.to_ipv4_mapped() {
                    let octets = mapped.octets();
                    octets == [169, 254, 169, 254] || octets == [169, 254, 170, 2]
                } else {
                    v6.segments() == [0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254]
                }
            }
        };
    }
    false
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
    }
}
