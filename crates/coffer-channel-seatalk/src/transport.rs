//! SeaTalk Open API transport: app-access-token cache, code-100 refresh and
//! single/group send routing.

use std::time::Duration;

use serde_json::{Value, json};

use crate::SeaTalkAdapter;

const REQUEST_TIMEOUT_SECONDS: u64 = 30;

pub(crate) async fn ensure_token(adapter: &SeaTalkAdapter) -> Result<String, String> {
    if let Some(token) = adapter.cached_token() {
        return Ok(token);
    }
    let body = json!({"app_id": adapter.app_id, "app_secret": adapter.app_secret});
    let response = adapter
        .client
        .post(format!("{}/auth/app_access_token", adapter.base_url))
        .json(&body)
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECONDS))
        .send()
        .await
        .map_err(|e| adapter.sanitize(&format!("seatalk token transport error: {e}")))?;
    let payload: Value = response
        .json()
        .await
        .map_err(|e| adapter.sanitize(&format!("seatalk token invalid JSON: {e}")))?;
    let code = payload.get("code").and_then(Value::as_i64).unwrap_or(-1);
    if code != 0 {
        return Err(adapter.sanitize(&format!(
            "seatalk token rejected (code={code}): {}",
            payload.get("message").and_then(Value::as_str).unwrap_or("")
        )));
    }
    let token = payload
        .get("app_access_token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if token.is_empty() {
        return Err("seatalk token response missing app_access_token".to_owned());
    }
    let expire = payload
        .get("expire")
        .and_then(Value::as_u64)
        .unwrap_or(7200);
    adapter.store_token(token.clone(), expire);
    Ok(token)
}

pub(crate) async fn request(
    adapter: &SeaTalkAdapter,
    method: &str,
    path: &str,
    body: Option<&Value>,
    params: Option<&[(String, String)]>,
    retries: u8,
) -> Result<Value, String> {
    let mut attempt = 0u8;
    loop {
        let token = ensure_token(adapter).await?;
        let url = format!("{}{}", adapter.base_url, path);
        let verb = reqwest::Method::from_bytes(method.as_bytes())
            .map_err(|e| format!("invalid method: {e}"))?;
        let mut builder = adapter
            .client
            .request(verb, url)
            .bearer_auth(&token)
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECONDS));
        if let Some(params) = params {
            builder = builder.query(params);
        }
        if let Some(body) = body {
            builder = builder.json(body);
        }
        let response = builder
            .send()
            .await
            .map_err(|e| adapter.sanitize(&format!("seatalk {path} transport error: {e}")))?;
        let status = response.status().as_u16();
        let payload: Value = response.json().await.map_err(|e| {
            adapter.sanitize(&format!("seatalk {path} non-JSON response ({status}): {e}"))
        })?;
        let code = payload.get("code").and_then(Value::as_i64).unwrap_or(-1);
        if status == 200 && code == 0 {
            return Ok(payload);
        }
        if code == 100 && attempt < retries {
            adapter.clear_token();
            attempt = attempt.saturating_add(1);
            continue;
        }
        if (status == 429 || code == 101) && attempt < retries {
            attempt = attempt.saturating_add(1);
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        }
        let detail = payload
            .get("message")
            .or_else(|| payload.get("msg"))
            .and_then(Value::as_str)
            .unwrap_or("");
        return Err(adapter.sanitize(&format!(
            "seatalk {path} rejected (code={code}, http={status}): {detail}"
        )));
    }
}

pub(crate) async fn post(
    adapter: &SeaTalkAdapter,
    path: &str,
    body: &Value,
) -> Result<Value, String> {
    request(adapter, "POST", path, Some(body), None, 2).await
}

pub(crate) async fn get(
    adapter: &SeaTalkAdapter,
    path: &str,
    params: &[(String, String)],
) -> Result<Value, String> {
    request(adapter, "GET", path, None, Some(params), 2).await
}

pub(crate) async fn send_message(
    adapter: &SeaTalkAdapter,
    chat_kind: &str,
    chat_id: &str,
    thread_id: &str,
    mut message: Value,
) -> Result<String, String> {
    if !thread_id.is_empty() {
        if let Some(obj) = message.as_object_mut() {
            obj.insert("thread_id".to_owned(), Value::String(thread_id.to_owned()));
        }
    }
    let (path, body) = if chat_kind == "group" {
        (
            "/messaging/v2/group_chat",
            json!({"group_id": chat_id, "message": message}),
        )
    } else {
        (
            "/messaging/v2/single_chat",
            json!({"employee_code": chat_id, "message": message}),
        )
    };
    let payload = post(adapter, path, &body).await?;
    Ok(payload
        .get("message_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned())
}

pub(crate) async fn download_file_bytes(adapter: &SeaTalkAdapter, url: &str) -> Option<Vec<u8>> {
    let token = ensure_token(adapter).await.ok()?;
    let response = adapter
        .client
        .get(url)
        .bearer_auth(token)
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECONDS))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.bytes().await.ok().map(|b| b.to_vec())
}
