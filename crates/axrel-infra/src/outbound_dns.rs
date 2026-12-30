//! DNS-pinned outbound resolver for `reqwest` that validates every resolved IP
//! address against IMDS/link-local SSRF (`169.254.0.0/16`, `fe80::/10`,
//! `fd00:ec2::254`, IPv4-mapped IPv6) and self-proxy loopback before connect.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use axrel_app::outbound_url::validate_resolved_ip;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

#[derive(Debug, Clone)]
pub struct SafeDnsResolver {
    target_port: Option<u16>,
    self_proxy_listen_addr: Option<String>,
}

impl SafeDnsResolver {
    #[must_use]
    pub fn new(target_port: Option<u16>, self_proxy_listen_addr: Option<&str>) -> Self {
        Self {
            target_port,
            self_proxy_listen_addr: self_proxy_listen_addr.map(str::to_owned),
        }
    }

    #[must_use]
    pub fn for_url(raw_url: &str, self_proxy_listen_addr: Option<&str>) -> Arc<Self> {
        let port = reqwest::Url::parse(raw_url.trim())
            .ok()
            .and_then(|u| u.port_or_known_default());
        Arc::new(Self::new(port, self_proxy_listen_addr))
    }
    #[must_use]
    pub fn default_proxy_client() -> reqwest::Client {
        Self::proxy_client_for_listen_addr(None)
    }

    #[must_use]
    pub fn proxy_client_for_listen_addr(self_proxy_listen_addr: Option<&str>) -> reqwest::Client {
        let port = self_proxy_listen_addr
            .and_then(|addr| addr.rsplit_once(':'))
            .and_then(|(_, p)| p.parse::<u16>().ok());
        reqwest::Client::builder()
            .no_proxy()
            .dns_resolver(Arc::new(Self::new(port, self_proxy_listen_addr)))
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(30))
            .build()
            .unwrap_or_default()
    }
}

pub(crate) fn filter_resolved_addrs(
    addrs: Vec<SocketAddr>,
    target_port: Option<u16>,
    self_proxy_listen_addr: Option<&str>,
) -> io::Result<Vec<SocketAddr>> {
    if addrs.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::AddrNotAvailable,
            "DNS returned no addresses",
        ));
    }
    let mut validated = Vec::with_capacity(addrs.len());
    for addr in addrs {
        validate_resolved_ip(addr.ip(), target_port, self_proxy_listen_addr)
            .map_err(|err| io::Error::new(io::ErrorKind::PermissionDenied, err.to_string()))?;
        validated.push(addr);
    }
    Ok(validated)
}

impl Resolve for SafeDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let target_port = self.target_port;
        let proxy_addr = self.self_proxy_listen_addr.clone();
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|err| Box::new(err) as Box<dyn std::error::Error + Send + Sync>)?
                .collect();
            let validated = filter_resolved_addrs(addrs, target_port, proxy_addr.as_deref())
                .map_err(|err| Box::new(err) as Box<dyn std::error::Error + Send + Sync>)?;
            let iter: Addrs = Box::new(validated.into_iter());
            Ok(iter)
        })
    }
}

/// Read an HTTP response body into UTF-8 text while enforcing a hard byte cap (`max_bytes`)
/// to prevent memory exhaustion from malicious upstream servers.
pub async fn read_bounded_response_text(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<String, String> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("response exceeded {max_bytes} byte safety limit"));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_imds_link_local_mapped_ipv4_and_self_proxy_loopback() {
        let cases: &[(&str, Option<u16>, Option<&str>)] = &[
            ("169.254.169.254:80", Some(80), None),
            ("169.254.10.20:443", Some(443), None),
            ("[fe80::1]:443", Some(443), None),
            ("[fd00:ec2::254]:80", Some(80), None),
            ("[::ffff:169.254.169.254]:80", Some(80), None),
            (
                "[::ffff:127.0.0.1]:38471",
                Some(38471),
                Some("127.0.0.1:38471"),
            ),
            ("127.0.0.1:38471", Some(38471), Some("127.0.0.1:38471")),
        ];
        for (addr_str, port, proxy) in cases {
            let sock: SocketAddr = addr_str.parse().unwrap();
            assert!(
                filter_resolved_addrs(vec![sock], *port, *proxy).is_err(),
                "expected DNS block for {addr_str}"
            );
        }
        let ok_addr: SocketAddr = "93.184.216.34:443".parse().unwrap();
        assert!(filter_resolved_addrs(vec![ok_addr], Some(443), Some("127.0.0.1:38471")).is_ok());
        let ok_loop: SocketAddr = "127.0.0.1:8080".parse().unwrap();
        assert!(filter_resolved_addrs(vec![ok_loop], Some(8080), Some("127.0.0.1:38471")).is_ok());
    }
}
