//! Process environment hardening for signed daemon and proxy entrypoints.

/// Proxy and custom CA environment variables that could redirect or intercept
/// daemon/proxy outbound traffic carrying injected credentials.
pub const STRIPPED_PROXY_ENV_VARS: &[&str] = &[
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "CURL_CA_BUNDLE",
    "REQUESTS_CA_BUNDLE",
    "NODE_EXTRA_CA_CERTS",
];

/// Return the subset of dangerous proxy/CA env vars currently set in the process.
#[must_use]
pub fn detect_untrusted_proxy_env() -> Vec<&'static str> {
    STRIPPED_PROXY_ENV_VARS
        .iter()
        .copied()
        .filter(|key| std::env::var_os(key).is_some())
        .collect()
}

/// Strip untrusted proxy/CA environment variables at the earliest single-threaded
/// entrypoint (daemon/proxy process startup, before spawning threads or runtimes).
// SAFETY: Invoked once at process startup before spawning threads or Tokio runtimes.
#[allow(unsafe_code)]
pub fn strip_untrusted_proxy_env() {
    for key in STRIPPED_PROXY_ENV_VARS {
        // Safety: called before the process becomes multi-threaded.
        unsafe {
            std::env::remove_var(key);
        }
    }
}
