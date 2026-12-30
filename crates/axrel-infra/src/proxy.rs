//! Zero-copy byte-passthrough local LLM streaming proxy for Anthropic, OpenAI, and
//! Gemini with strict `Host` & `Origin` isolation, hot config swap, constant-time
//! local token verification and sideband SSE token/cache/TTFT usage telemetry.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, RwLock};
use std::time::Instant;

use axrel_domain::SseUsageAccumulator;
use axrel_domain::trace::{sanitize_task_id, sanitize_trace_id, strip_task_path_prefix};
use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use bytes::Bytes;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use zeroize::Zeroizing;

use crate::proxy_headers::{connection_header_names, is_hop_by_hop, is_loopback_host};
use crate::proxy_protocol::zeroizing_string;
use crate::sqlite::{ProxyUsageRecord, RunsDb};

#[derive(Clone, Serialize, Deserialize)]
pub struct ProviderRoute {
    pub name: String,
    pub upstream_base: String,
    #[serde(with = "zeroizing_string")]
    pub api_key: Zeroizing<String>,
    pub auth_mode: ProviderAuthMode,
}

impl fmt::Debug for ProviderRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderRoute")
            .field("name", &self.name)
            .field("upstream_base", &self.upstream_base)
            .field("api_key", &"[REDACTED]")
            .field("auth_mode", &self.auth_mode)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderAuthMode {
    AnthropicApiKey,
    OpenAiBearer,
    GeminiApiKey,
}

#[derive(Debug, Clone, Default)]
pub struct ProxyConfig {
    /// agent_id -> local bearer token (also accepts the legacy single token as `default`).
    pub local_tokens: HashMap<String, String>,
    pub routes: HashMap<String, ProviderRoute>,
}

pub type UsageSink = Arc<dyn Fn(ProxyUsageRecord) + Send + Sync>;

pub struct ProxyState {
    config: RwLock<Arc<ProxyConfig>>,
    pub client: reqwest::Client,
    pub usage_sink: Option<UsageSink>,
}

impl ProxyState {
    #[must_use]
    pub fn new(config: ProxyConfig, usage_sink: Option<UsageSink>) -> Self {
        Self::new_with_listen_addr(config, usage_sink, None)
    }

    #[must_use]
    pub fn new_with_listen_addr(
        config: ProxyConfig,
        usage_sink: Option<UsageSink>,
        listen_addr: Option<&str>,
    ) -> Self {
        Self {
            config: RwLock::new(Arc::new(config)),
            client: crate::outbound_dns::SafeDnsResolver::proxy_client_for_listen_addr(listen_addr),
            usage_sink,
        }
    }

    #[must_use]
    pub fn with_db(config: ProxyConfig, db: RunsDb) -> Self {
        let sink: UsageSink = Arc::new(move |record| {
            let _ = db.record_usage(record);
        });
        Self::new(config, Some(sink))
    }

    pub fn update_config(&self, config: ProxyConfig) {
        if let Ok(mut guard) = self.config.write() {
            *guard = Arc::new(config);
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> Arc<ProxyConfig> {
        self.config
            .read()
            .map(|g| Arc::clone(&g))
            .unwrap_or_else(|_| Arc::new(ProxyConfig::default()))
    }
}

pub fn build_proxy_router(state: Arc<ProxyState>) -> Router {
    Router::new()
        .route("/{provider}/{*rest}", any(handle_proxy))
        .with_state(state)
}

pub async fn serve_proxy_on_listener<F>(
    listener: TcpListener,
    state: Arc<ProxyState>,
    shutdown: F,
) -> Result<(), std::io::Error>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    axum::serve(listener, build_proxy_router(state))
        .with_graceful_shutdown(shutdown)
        .await
}

pub async fn serve_proxy<F>(
    addr: &str,
    state: Arc<ProxyState>,
    shutdown: F,
) -> Result<(), std::io::Error>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind(addr).await?;
    serve_proxy_on_listener(listener, state, shutdown).await
}

async fn handle_proxy(
    State(state): State<Arc<ProxyState>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if headers.contains_key("origin") {
        return (StatusCode::FORBIDDEN, "origin header rejected").into_response();
    }
    let Some(host) = headers.get("host").and_then(|v| v.to_str().ok()) else {
        return (StatusCode::FORBIDDEN, "missing host header").into_response();
    };
    if !is_loopback_host(host) {
        return (StatusCode::FORBIDDEN, "non-loopback host rejected").into_response();
    }
    let config = state.snapshot();
    // 3. Verify local bearer token.
    if verify_local_token(&headers, &config.local_tokens).is_none() {
        return (StatusCode::UNAUTHORIZED, "invalid local proxy token").into_response();
    }
    let now_nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let trace_id = sanitize_trace_id(
        headers.get("x-axrel-trace").and_then(|v| v.to_str().ok()),
        now_nanos ^ ((std::process::id() as u64) << 32),
    );
    let header_task =
        sanitize_task_id(headers.get("x-axrel-task-id").and_then(|v| v.to_str().ok()));

    let (path_task, stripped_path) = strip_task_path_prefix(uri.path());
    let task_id = header_task.or(path_task);
    let Some((provider_key, rest)) = stripped_path.split_once('/') else {
        return traced(
            (StatusCode::NOT_FOUND, "missing provider prefix").into_response(),
            &trace_id,
        );
    };
    let Some(route) = config.routes.get(provider_key).cloned() else {
        return traced(
            (StatusCode::NOT_FOUND, "unknown provider").into_response(),
            &trace_id,
        );
    };

    let mut target_url = format!("{}/{}", route.upstream_base.trim_end_matches('/'), rest);
    if let Some(q) = uri.query() {
        target_url.push('?');
        target_url.push_str(q);
    }

    let started = Instant::now();
    let req_body = reqwest::Body::wrap_stream(body.into_data_stream());

    let mut out_req = state.client.request(method, &target_url).body(req_body);
    let nominated = connection_header_names(&headers);
    for (name, val) in &headers {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop(&lower)
            || nominated.contains(&lower)
            || matches!(
                lower.as_str(),
                "host"
                    | "authorization"
                    | "x-api-key"
                    | "x-goog-api-key"
                    | "x-axrel-task-id"
                    | "x-axrel-trace"
            )
        {
            continue;
        }
        out_req = out_req.header(name, val);
    }
    out_req = match route.auth_mode {
        ProviderAuthMode::AnthropicApiKey => out_req.header("x-api-key", route.api_key.as_str()),
        ProviderAuthMode::OpenAiBearer => out_req.bearer_auth(route.api_key.as_str()),
        ProviderAuthMode::GeminiApiKey => out_req.header("x-goog-api-key", route.api_key.as_str()),
    };

    let upstream = match out_req.send().await {
        Ok(resp) => resp,
        Err(err) => {
            if let Some(sink) = &state.usage_sink {
                sink(ProxyUsageRecord {
                    provider: route.name.clone(),
                    model: "passthrough".to_owned(),
                    input_tokens: 0,
                    output_tokens: 0,
                    cache_read_tokens: 0,
                    cache_write_tokens: 0,
                    ttft_ms: None,
                    latency_ms: i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX),
                    status_code: 0,
                    connect_error: true,
                    task_id: task_id.clone(),
                    trace_id: trace_id.clone(),
                });
            }
            return traced(
                (StatusCode::BAD_GATEWAY, format!("upstream error: {err}")).into_response(),
                &trace_id,
            );
        }
    };

    let status = upstream.status();
    let response_nominated = connection_header_names(upstream.headers());
    let mut resp_builder = Response::builder()
        .status(status)
        .header("x-axrel-trace", &trace_id);
    for (name, val) in upstream.headers() {
        let lower = name.as_str().to_ascii_lowercase();
        if is_hop_by_hop(&lower) || response_nominated.contains(&lower) {
            continue;
        }
        if let (Ok(hn), Ok(hv)) = (
            HeaderName::from_bytes(name.as_str().as_bytes()),
            HeaderValue::from_bytes(val.as_bytes()),
        ) {
            resp_builder = resp_builder.header(hn, hv);
        }
    }

    let stream_state = ProxyStream {
        upstream: upstream.bytes_stream().boxed(),
        acc: SseUsageAccumulator::default(),
        started,
        ttft_ms: None,
        provider: route.name.clone(),
        status_code: i64::from(status.as_u16()),
        sink: state.usage_sink.clone(),
        recorded: false,
        task_id,
        trace_id,
    };
    let body_stream = futures_util::stream::unfold(stream_state, |mut st| async move {
        match st.upstream.next().await {
            Some(Ok(bytes)) => {
                if st.ttft_ms.is_none() {
                    st.ttft_ms =
                        Some(i64::try_from(st.started.elapsed().as_millis()).unwrap_or(i64::MAX));
                }
                st.acc.push_chunk(&bytes);
                Some((Ok::<Bytes, std::io::Error>(bytes), st))
            }
            Some(Err(err)) => {
                st.finish();
                let io_err = std::io::Error::other(err.to_string());
                Some((Err(io_err), st))
            }
            None => {
                st.finish();
                None
            }
        }
    });
    resp_builder
        .body(Body::from_stream(body_stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

struct ProxyStream {
    upstream: std::pin::Pin<Box<dyn futures_util::Stream<Item = reqwest::Result<Bytes>> + Send>>,
    acc: SseUsageAccumulator,
    started: Instant,
    ttft_ms: Option<i64>,
    provider: String,
    status_code: i64,
    sink: Option<UsageSink>,
    recorded: bool,
    task_id: Option<String>,
    trace_id: String,
}

impl ProxyStream {
    fn finish(&mut self) {
        if self.recorded {
            return;
        }
        self.recorded = true;
        self.acc.finish();
        if let Some(sink) = &self.sink {
            let latency_ms = i64::try_from(self.started.elapsed().as_millis()).unwrap_or(i64::MAX);
            let model = if self.acc.usage.model.is_empty() {
                "passthrough".to_owned()
            } else {
                self.acc.usage.model.clone()
            };
            sink(ProxyUsageRecord {
                provider: self.provider.clone(),
                model,
                input_tokens: self.acc.usage.input_tokens,
                output_tokens: self.acc.usage.output_tokens,
                cache_read_tokens: self.acc.usage.cache_read_tokens,
                cache_write_tokens: self.acc.usage.cache_write_tokens,
                ttft_ms: self.ttft_ms,
                latency_ms,
                status_code: self.status_code,
                connect_error: false,
                task_id: self.task_id.clone(),
                trace_id: self.trace_id.clone(),
            });
        }
    }
}

impl Drop for ProxyStream {
    fn drop(&mut self) {
        self.finish();
    }
}

fn traced(response: Response, trace_id: &str) -> Response {
    let (mut parts, body) = response.into_parts();
    if let Ok(value) = HeaderValue::from_str(trace_id) {
        parts.headers.insert("x-axrel-trace", value);
    }
    Response::from_parts(parts, body)
}

fn verify_local_token(headers: &HeaderMap, tokens: &HashMap<String, String>) -> Option<String> {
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
#[path = "proxy_tests.rs"]
mod tests;
