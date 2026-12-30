//! Token-free active provider health probes (model list endpoints) and cached state.

use std::time::{Duration, Instant};

use axrel_domain::{
    ProviderHealthRecord, ProviderHealthStatus, classify_probe_http, classify_request_observation,
    merge_health,
};

use crate::providers::{ProviderEntry, ProviderKind};
use crate::secret_store::SecretStore;
use crate::sqlite::RunsDb;

#[derive(Debug, Clone)]
pub struct ProbeOutcome {
    pub status: ProviderHealthStatus,
    pub latency_ms: Option<i64>,
    pub message: String,
}

/// Derive provider health from a ProxyUsageRecord-like observation.
#[must_use]
pub fn observe_proxy_request(
    provider: &str,
    previous: Option<&ProviderHealthRecord>,
    status_code: Option<u16>,
    connect_error: bool,
    checked_at: i64,
) -> Option<ProviderHealthRecord> {
    let status = classify_request_observation(status_code, connect_error)?;
    let message = match status {
        ProviderHealthStatus::Reachable => "observed successful proxy request",
        ProviderHealthStatus::KeyRejected => "upstream rejected provider key (401/403)",
        _ => "upstream connection failed",
    };
    Some(merge_health(
        provider,
        previous,
        status,
        checked_at,
        axrel_domain::HealthSource::Request,
        None,
        message,
    ))
}

/// Probe one provider's model list endpoint using `reqwest` with `no_proxy()`.
/// Never logs or includes API key material in messages.
pub async fn probe_provider(entry: &ProviderEntry, api_key: &str) -> ProbeOutcome {
    probe_provider_with_proxy_addr(entry, api_key, None).await
}

/// Probe one provider's model list endpoint while also blocking self-proxy loopback SSRF.
pub async fn probe_provider_with_proxy_addr(
    entry: &ProviderEntry,
    api_key: &str,
    self_proxy_listen_addr: Option<&str>,
) -> ProbeOutcome {
    let started = Instant::now();
    if let Err(err) = axrel_app::secret_policy::validate_outbound_url(
        &entry.base_url,
        true,
        entry.allow_insecure_http,
        self_proxy_listen_addr,
    ) {
        return ProbeOutcome {
            status: ProviderHealthStatus::Unreachable,
            latency_ms: None,
            message: err.to_string(),
        };
    }
    let base = entry.base_url.trim_end_matches('/');
    let url = match entry.kind {
        ProviderKind::Anthropic => format!("{base}/v1/models"),
        ProviderKind::Openai => format!("{base}/v1/models"),
        ProviderKind::Gemini => format!("{base}/v1beta/models"),
    };
    let client = match reqwest::Client::builder()
        .no_proxy()
        .dns_resolver(crate::outbound_dns::SafeDnsResolver::for_url(
            &url,
            self_proxy_listen_addr,
        ))
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            return ProbeOutcome {
                status: ProviderHealthStatus::Unreachable,
                latency_ms: None,
                message: err.to_string(),
            };
        }
    };
    let req = match entry.kind {
        ProviderKind::Anthropic => client
            .get(&url)
            .header("x-api-key", api_key)
            .header("anthropic-version", "2023-06-01"),
        ProviderKind::Openai => client.get(&url).bearer_auth(api_key),
        ProviderKind::Gemini => client.get(&url).header("x-goog-api-key", api_key),
    };
    match req.send().await {
        Ok(resp) => {
            let code = resp.status().as_u16();
            let body = crate::outbound_dns::read_bounded_response_text(resp, 64 * 1024)
                .await
                .unwrap_or_default();
            let lower = body.to_ascii_lowercase();
            let hints_auth = lower.contains("invalid api key")
                || lower.contains("unauthorized")
                || lower.contains("authentication")
                || lower.contains("permission");
            let status = classify_probe_http(code, hints_auth);
            let message = match status {
                ProviderHealthStatus::Reachable => format!("HTTP {code}"),
                ProviderHealthStatus::KeyRejected => {
                    format!("HTTP {code}: authentication rejected")
                }
                _ => format!("HTTP {code}"),
            };
            ProbeOutcome {
                status,
                latency_ms: Some(i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX)),
                message,
            }
        }
        Err(err) => ProbeOutcome {
            status: ProviderHealthStatus::Unreachable,
            latency_ms: Some(i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX)),
            message: format!("connection error: {err}"),
        },
    }
}

/// Resolve the API key for a provider if its secret binding allows probing.
/// Unbound or unresolved secrets return `None` (probe skipped as PendingApproval).
pub fn resolve_probe_key(
    entry: &ProviderEntry,
    secrets: &SecretStore,
    is_bound: impl Fn(&str) -> bool,
) -> Option<String> {
    let name = entry
        .secret
        .strip_prefix("secret://")
        .unwrap_or(&entry.secret);
    if !is_bound(name) {
        return None;
    }
    secrets
        .get(name)
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Persist a probe/observation result in `runs.db` V3 `provider_health`.
pub async fn store_health_record(db: &RunsDb, record: &ProviderHealthRecord) -> bool {
    db.upsert_provider_health(
        &record.provider,
        record.status.as_str(),
        record.checked_at,
        record.since,
        record.source.as_str(),
        record.latency_ms,
        &record.message,
    )
    .await
    .is_ok()
}

/// Record proxy usage in `runs.db` and apply passive health observation (only 2xx/401/403/connect errors).
pub async fn record_usage_and_observe_health(db: &RunsDb, record: crate::sqlite::ProxyUsageRecord) {
    let status_code = u16::try_from(record.status_code).ok();
    let connect_error = record.connect_error;
    let provider = record.provider.clone();
    let _ = db.record_usage(record);
    let previous = load_health_records(db)
        .await
        .into_iter()
        .find(|r| r.provider == provider);
    let Some(status) = classify_request_observation(status_code, connect_error) else {
        return;
    };
    let message = match status {
        ProviderHealthStatus::Reachable => "observed successful proxy request",
        ProviderHealthStatus::KeyRejected => "upstream rejected provider key (401/403)",
        _ => "upstream connection failed",
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let observed = merge_health(
        &provider,
        previous.as_ref(),
        status,
        now,
        axrel_domain::HealthSource::Request,
        None,
        message,
    );
    store_health_record(db, &observed).await;
}

/// Load cached provider health records from `runs.db`.
pub async fn load_health_records(db: &RunsDb) -> Vec<ProviderHealthRecord> {
    db.load_provider_health()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(
            |(provider, status, checked_at, since, source, latency, message)| {
                ProviderHealthRecord::from_row(
                    provider, status, checked_at, since, source, latency, message,
                )
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axrel_domain::ProviderHealthStatus;
    use axum::Router;
    use axum::body::Body;
    use axum::http::StatusCode;
    use axum::response::Response;
    use axum::routing::get;

    #[tokio::test]
    async fn probe_does_not_follow_redirects() {
        let app = Router::new()
            .route(
                "/v1/models",
                get(|| async {
                    Response::builder()
                        .status(StatusCode::SEE_OTHER)
                        .header("location", "/ok")
                        .body(Body::empty())
                        .unwrap()
                }),
            )
            .route("/ok", get(|| async { "ok" }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let entry = ProviderEntry {
            name: "probe".to_owned(),
            kind: ProviderKind::Openai,
            base_url: format!("http://{addr}"),
            secret: "secret://probe-key".to_owned(),
            enabled: None,
            models: Vec::new(),
            model_windows: std::collections::BTreeMap::new(),
            allow_insecure_http: false,
        };
        let outcome = probe_provider(&entry, "sk-test").await;
        assert_eq!(outcome.status, ProviderHealthStatus::Unreachable);
        assert!(outcome.message.contains("303"), "{}", outcome.message);
        server.abort();
    }
}
