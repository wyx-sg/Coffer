use super::*;

#[tokio::test]
async fn proxy_rejects_origin_and_forwards_with_injected_key() {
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
            api_key: Zeroizing::new("sk-real-upstream-key".to_owned()),
            auth_mode: ProviderAuthMode::AnthropicApiKey,
        },
    );
    let mut local_tokens = HashMap::new();
    local_tokens.insert("claude".to_owned(), "coffer-local-tok".to_owned());
    let state = Arc::new(ProxyState::new(
        ProxyConfig {
            local_tokens,
            routes,
        },
        None,
    ));
    let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = proxy_listener.local_addr().unwrap();
    let (ptx, prx) = tokio::sync::oneshot::channel::<()>();
    let state_for_server = Arc::clone(&state);
    tokio::spawn(async move {
        let _ = serve_proxy_on_listener(proxy_listener, state_for_server, async {
            let _ = prx.await;
        })
        .await;
    });

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let blocked = client
        .post(format!("http://{proxy_addr}/anthropic/v1/messages"))
        .header("origin", "https://evil.example")
        .header("x-api-key", "coffer-local-tok")
        .send()
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::FORBIDDEN);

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

#[tokio::test]
async fn proxy_strips_connection_nominated_headers_and_does_not_follow_redirects() {
    let upstream_app = Router::new()
        .route(
            "/v1/messages",
            any(|headers: HeaderMap| async move {
                let nominated = headers
                    .get("x-nominated")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("missing");
                let kept = headers
                    .get("x-kept")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("missing");
                let mut response = Response::builder()
                    .status(StatusCode::OK)
                    .header("connection", "x-response-hop")
                    .header("x-response-hop", "should-drop")
                    .header("x-visible", "visible")
                    .body(Body::from(format!("{nominated}:{kept}")))
                    .unwrap();
                response
                    .headers_mut()
                    .insert("connection", "x-response-hop".parse().unwrap());
                response
            }),
        )
        .route(
            "/v1/redirect",
            any(|| async {
                Response::builder()
                    .status(StatusCode::FOUND)
                    .header("location", "/v1/messages")
                    .body(Body::empty())
                    .unwrap()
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
        "openai".to_owned(),
        ProviderRoute {
            name: "openai".to_owned(),
            upstream_base: format!("http://{upstream_addr}"),
            api_key: Zeroizing::new("sk-real".to_owned()),
            auth_mode: ProviderAuthMode::OpenAiBearer,
        },
    );
    let mut local_tokens = HashMap::new();
    local_tokens.insert("codex".to_owned(), "local-token".to_owned());
    let state = Arc::new(ProxyState::new(
        ProxyConfig {
            local_tokens,
            routes,
        },
        None,
    ));
    let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = proxy_listener.local_addr().unwrap();
    let (ptx, prx) = tokio::sync::oneshot::channel::<()>();
    let state_for_server = Arc::clone(&state);
    tokio::spawn(async move {
        let _ = serve_proxy_on_listener(proxy_listener, state_for_server, async {
            let _ = prx.await;
        })
        .await;
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let response = client
        .post(format!("http://{proxy_addr}/openai/v1/messages"))
        .header("authorization", "Bearer local-token")
        .header("connection", "X-Nominated")
        .header("x-nominated", "secret")
        .header("x-kept", "kept")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(!response.headers().contains_key("x-response-hop"));
    assert_eq!(response.headers().get("x-visible").unwrap(), "visible");
    assert_eq!(response.text().await.unwrap(), "missing:kept");

    let redirect = client
        .post(format!("http://{proxy_addr}/openai/v1/redirect"))
        .header("authorization", "Bearer local-token")
        .send()
        .await
        .unwrap();
    assert_eq!(redirect.status(), StatusCode::FOUND);
    let _ = ptx.send(());
    let _ = utx.send(());
}

#[tokio::test]
async fn hot_config_swap_routes_new_provider_without_restart() {
    let state = ProxyState::new(
        ProxyConfig {
            local_tokens: HashMap::new(),
            routes: HashMap::new(),
        },
        None,
    );
    assert!(state.snapshot().routes.is_empty());
    let mut routes = HashMap::new();
    routes.insert(
        "p".to_owned(),
        ProviderRoute {
            name: "p".to_owned(),
            upstream_base: "http://127.0.0.1:1".to_owned(),
            api_key: Zeroizing::new("k".to_owned()),
            auth_mode: ProviderAuthMode::OpenAiBearer,
        },
    );
    let mut local_tokens = HashMap::new();
    local_tokens.insert("codex".to_owned(), "tok".to_owned());
    state.update_config(ProxyConfig {
        local_tokens,
        routes,
    });
    assert!(state.snapshot().routes.contains_key("p"));
}
