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

const MAX_MEDIA_FILE_BYTES: u64 = coffer_domain::channel::reply_rewrite::MAX_MEDIA_FILE_BYTES;
const ALLOWED_MEDIA_HOST_SUFFIXES: [&str; 8] = [
    "seatalk.io",
    "seatalk.biz",
    "seatalk.cn",
    "shopee.io",
    "shopee.sg",
    "shopee.com",
    "shopee.com.my",
    "shopee.cn",
];

fn host_matches(host: &str, suffix: &str) -> bool {
    let host = host.to_ascii_lowercase();
    host == suffix || host.ends_with(&format!(".{suffix}"))
}

fn base_host(base_url: &str) -> Option<String> {
    reqwest::Url::parse(base_url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
}

/// Validate an attachment download URL before any network or credential work.
pub(crate) fn validate_download_url(base_url: &str, raw: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(raw.trim()).map_err(|e| format!("invalid media url: {e}"))?;
    if url.scheme() != "https" {
        return Err("media url must use https".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("media url must not contain credentials".to_owned());
    }
    let Some(host) = url.host_str() else {
        return Err("media url has no host".to_owned());
    };
    let same_base = base_host(base_url).is_some_and(|base| host.eq_ignore_ascii_case(&base));
    let suffix_allowed = ALLOWED_MEDIA_HOST_SUFFIXES
        .iter()
        .any(|suffix| host_matches(host, suffix));
    if !same_base && !suffix_allowed {
        return Err(format!("media url host is not allowed: {host}"));
    }
    Ok(url)
}

pub(crate) async fn download_file_to(
    adapter: &SeaTalkAdapter,
    url: &str,
    target: &std::path::Path,
) -> Option<u64> {
    let parsed = validate_download_url(&adapter.base_url, url).ok()?;
    let same_base = parsed.host_str().is_some_and(|host| {
        base_host(&adapter.base_url).is_some_and(|base| host.eq_ignore_ascii_case(&base))
    });
    let mut request = adapter
        .client
        .get(parsed)
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECONDS));
    if same_base {
        let token = ensure_token(adapter).await.ok()?;
        request = request.bearer_auth(token);
    }
    let mut response = request.send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_MEDIA_FILE_BYTES)
    {
        return None;
    }
    let mut file = tokio::fs::File::create(target).await.ok()?;
    let mut written: u64 = 0;
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                written = written.saturating_add(chunk.len() as u64);
                if written > MAX_MEDIA_FILE_BYTES
                    || tokio::io::AsyncWriteExt::write_all(&mut file, chunk.as_ref())
                        .await
                        .is_err()
                {
                    drop(file);
                    let _ = tokio::fs::remove_file(target).await;
                    return None;
                }
            }
            Ok(None) => break,
            Err(_) => {
                drop(file);
                let _ = tokio::fs::remove_file(target).await;
                return None;
            }
        }
    }
    if tokio::io::AsyncWriteExt::flush(&mut file).await.is_err() {
        drop(file);
        let _ = tokio::fs::remove_file(target).await;
        return None;
    }
    Some(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_https_seatalk_hosts_and_same_base_host() {
        let base = "https://openapi.seatalk.io";
        assert!(validate_download_url(base, "https://openapi.seatalk.io/file/1").is_ok());
        assert!(validate_download_url(base, "https://cdn.seatalk.io/file/1").is_ok());
        assert!(validate_download_url(base, "https://files.shopee.io/a.jpg").is_ok());
        assert!(validate_download_url(base, "http://openapi.seatalk.io/file/1").is_err());
        assert!(validate_download_url(base, "https://evil.example.com/file/1").is_err());
        assert!(validate_download_url(base, "https://evilseatalk.io/file/1").is_err());
        assert!(validate_download_url(base, "https://user:pass@openapi.seatalk.io/a").is_err());
        assert!(
            validate_download_url("https://custom.internal", "https://custom.internal/x").is_ok()
        );
        assert!(
            validate_download_url("https://custom.internal", "https://openapi.seatalk.io/x")
                .is_ok()
        );
    }
}
