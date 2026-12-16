//! Zero-copy byte-passthrough local LLM streaming proxy (`127.0.0.1:38471`)
//! for Anthropic, OpenAI, and Gemini with strict `Host` & `Origin` isolation.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use coffer_domain::SseUsageAccumulator;
use futures_util::StreamExt;
use tokio::net::TcpListener;

use crate::sqlite::{ProxyUsageRecord, RunsDb};

#[derive(Debug, Clone)]
pub struct ProviderRoute {
    pub name: String,
    pub upstream_base: String,
    pub api_key: String,
    pub auth_mode: ProviderAuthMode,
}

#[derive(Debug, Clone, Copy)]
pub enum ProviderAuthMode {
    AnthropicApiKey,
    OpenAiBearer,
    GeminiApiKey,
}

pub struct ProxyState {
    pub local_token: String,
    pub routes: HashMap<String, ProviderRoute>,
    pub client: reqwest::Client,
    pub db: Option<RunsDb>,
}

pub fn build_proxy_router(state: Arc<ProxyState>) -> Router {
    Router::new()
        .route("/{provider}/{*rest}", any(handle_proxy))
        .with_state(state)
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
    axum::serve(listener, build_proxy_router(state))
        .with_graceful_shutdown(shutdown)
        .await
}

async fn handle_proxy(
    State(state): State<Arc<ProxyState>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Response {
    // 1. Unconditionally reject browser requests carrying Origin header.
    if headers.contains_key("origin") {
        return (StatusCode::FORBIDDEN, "origin header rejected").into_response();
    }
    // 2. Strict loopback Host check (anti-DNS-rebinding).
    if let Some(host) = headers.get("host").and_then(|v| v.to_str().ok())
        && !is_loopback_host(host)
    {
        return (StatusCode::FORBIDDEN, "non-loopback host rejected").into_response();
    }
    // 3. Verify local bearer token.
    if !verify_local_token(&headers, &state.local_token) {
        return (StatusCode::UNAUTHORIZED, "invalid local proxy token").into_response();
    }

    let path = uri.path().trim_start_matches('/');
    let Some((provider_key, rest)) = path.split_once('/') else {
        return (StatusCode::NOT_FOUND, "missing provider prefix").into_response();
    };
    let Some(route) = state.routes.get(provider_key) else {
        return (StatusCode::NOT_FOUND, "unknown provider").into_response();
    };

    let mut target_url = format!("{}/{}", route.upstream_base.trim_end_matches('/'), rest);
    if let Some(q) = uri.query() {
        target_url.push('?');
        target_url.push_str(q);
    }

    let started = Instant::now();
    let req_bytes = match axum::body::to_bytes(body, 32 * 1024 * 1024).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::PAYLOAD_TOO_LARGE, "request too large").into_response(),
    };

    let mut out_req = state.client.request(method, &target_url).body(req_bytes);
    for (name, val) in &headers {
        let lower = name.as_str().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "host" | "authorization" | "x-api-key" | "x-goog-api-key" | "content-length"
        ) {
            continue;
        }
        out_req = out_req.header(name, val);
    }
    out_req = match route.auth_mode {
        ProviderAuthMode::AnthropicApiKey => out_req.header("x-api-key", &route.api_key),
        ProviderAuthMode::OpenAiBearer => out_req.bearer_auth(&route.api_key),
        ProviderAuthMode::GeminiApiKey => out_req.header("x-goog-api-key", &route.api_key),
    };

    let upstream = match out_req.send().await {
        Ok(resp) => resp,
        Err(err) => {
            return (StatusCode::BAD_GATEWAY, format!("upstream error: {err}")).into_response();
        }
    };

    let status = upstream.status();
    let mut resp_builder = Response::builder().status(status);
    for (name, val) in upstream.headers() {
        if let (Ok(hn), Ok(hv)) = (
            HeaderName::from_bytes(name.as_str().as_bytes()),
            HeaderValue::from_bytes(val.as_bytes()),
        ) {
            resp_builder = resp_builder.header(hn, hv);
        }
    }

    // Zero-copy streaming passthrough with sideband SSE token/cache/TTFT accumulator.
    let db_opt = state.db.clone();
    let provider_name = route.name.clone();
    let status_code = i64::from(status.as_u16());
    let mut upstream_stream = upstream.bytes_stream();
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(16);

    tokio::spawn(async move {
        let mut acc = SseUsageAccumulator::default();
        let mut ttft_ms: Option<i64> = None;
        while let Some(chunk) = upstream_stream.next().await {
            match chunk {
                Ok(bytes) => {
                    if ttft_ms.is_none() {
                        ttft_ms =
                            Some(i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX));
                    }
                    acc.push_chunk(&bytes);
                    if tx.send(Ok(bytes)).await.is_err() {
                        break;
                    }
                }
                Err(err) => {
                    let _ = tx.send(Err(std::io::Error::other(err.to_string()))).await;
                    break;
                }
            }
        }
        acc.finish();
        if let Some(db) = db_opt {
            let latency_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
            let model = if acc.usage.model.is_empty() {
                "passthrough".to_owned()
            } else {
                acc.usage.model
            };
            let _ = db.record_usage(ProxyUsageRecord {
                provider: provider_name,
                model,
                input_tokens: acc.usage.input_tokens,
                output_tokens: acc.usage.output_tokens,
                cache_read_tokens: acc.usage.cache_read_tokens,
                cache_write_tokens: acc.usage.cache_write_tokens,
                ttft_ms,
                latency_ms,
                status_code,
            });
        }
    });

    let body_stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    });
    resp_builder
        .body(Body::from_stream(body_stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn is_loopback_host(host: &str) -> bool {
    let bare = host.split(':').next().unwrap_or("");
    matches!(bare, "127.0.0.1" | "localhost" | "[::1]")
}

fn verify_local_token(headers: &HeaderMap, expected: &str) -> bool {
    if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok())
        && let Some(tok) = auth.strip_prefix("Bearer ")
    {
        return tok == expected;
    }
    if let Some(key) = headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
        return key == expected;
    }
    if let Some(key) = headers.get("x-goog-api-key").and_then(|v| v.to_str().ok()) {
        return key == expected;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn proxy_rejects_origin_and_forwards_with_injected_key() {
        // Start tiny mock upstream server.
        let upstream_app = Router::new().route(
            "/v1/messages",
            any(|headers: HeaderMap| async move {
                let got = headers
                    .get("x-api-key")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_owned();
                format!("injected:{got}")
            }),
        );
        let upstream_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_addr = upstream_listener.local_addr().unwrap();
        let (utx, urx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let _ = axum::serve(upstream_listener, upstream_app)
                .with_graceful_shutdown(async {
                    let _ = urx.await;
                })
                .await;
        });

        let mut routes = HashMap::new();
        routes.insert(
            "anthropic".to_owned(),
            ProviderRoute {
                name: "anthropic".to_owned(),
                upstream_base: format!("http://{upstream_addr}"),
                api_key: "sk-real-upstream-key".to_owned(),
                auth_mode: ProviderAuthMode::AnthropicApiKey,
            },
        );
        let state = Arc::new(ProxyState {
            local_token: "coffer-local-tok".to_owned(),
            routes,
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            db: None,
        });
        let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = proxy_listener.local_addr().unwrap();
        let (ptx, prx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let _ = axum::serve(proxy_listener, build_proxy_router(state))
                .with_graceful_shutdown(async {
                    let _ = prx.await;
                })
                .await;
        });

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        // 1. Origin header must be unconditionally rejected.
        let blocked = client
            .post(format!("http://{proxy_addr}/anthropic/v1/messages"))
            .header("origin", "https://evil.example")
            .header("x-api-key", "coffer-local-tok")
            .send()
            .await
            .unwrap();
        assert_eq!(blocked.status(), StatusCode::FORBIDDEN);

        // 2. Valid local token swaps in real upstream key byte-for-byte.
        let ok = client
            .post(format!("http://{proxy_addr}/anthropic/v1/messages"))
            .header("x-api-key", "coffer-local-tok")
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
        assert_eq!(ok.text().await.unwrap(), "injected:sk-real-upstream-key");

        let _ = ptx.send(());
        let _ = utx.send(());
    }
}
