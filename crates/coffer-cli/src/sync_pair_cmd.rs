//! CLI handlers for `coffer sync pair|approve|pair --list|rotate-key`.

use coffer_infra::CofferPaths;
use coffer_ipc::AgentErrorEnvelope;
use serde_json::json;

use crate::sync_cmd::{call, print_result, url_escape};

pub(crate) async fn pair(
    paths: &CofferPaths,
    json: bool,
    list: bool,
    consume: bool,
) -> Result<i32, AgentErrorEnvelope> {
    if list {
        let body = call(paths, "GET", "/v1/sync/pair", None).await?;
        print_result(json, &body, |value| {
            for request in value
                .get("requests")
                .and_then(|v| v.as_array())
                .map(Vec::as_slice)
                .unwrap_or(&[])
            {
                println!(
                    "{}  {}  code={}",
                    request
                        .get("request_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or(""),
                    request.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                    request.get("code").and_then(|v| v.as_str()).unwrap_or("")
                );
            }
        });
        return Ok(0);
    }
    if consume {
        let body = call(paths, "POST", "/v1/sync/pair/consume", Some(json!({}))).await?;
        print_result(json, &body, |value| {
            println!(
                "consumed={} fingerprint={}",
                value
                    .get("consumed")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
                value
                    .get("fingerprint")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
            );
        });
        return Ok(0);
    }
    let body = call(paths, "POST", "/v1/sync/pair/request", Some(json!({}))).await?;
    print_result(json, &body, |value| {
        println!(
            "request {} (machine {})",
            value
                .get("request_id")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
            value
                .get("machine_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
        );
        for code in value
            .get("codes")
            .and_then(|v| v.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            println!(
                "code {} for {} ({})",
                code.get("code").and_then(|v| v.as_str()).unwrap_or(""),
                code.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                code.get("machine_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
            );
        }
    });
    Ok(0)
}

pub(crate) async fn approve(
    paths: &CofferPaths,
    json: bool,
    id: String,
) -> Result<i32, AgentErrorEnvelope> {
    let body = call(
        paths,
        "POST",
        &format!("/v1/sync/pair/{}/approve", url_escape(&id)),
        Some(json!({})),
    )
    .await?;
    print_result(json, &body, |value| {
        println!(
            "approved {} code={} keyshare={}",
            value
                .get("request_id")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
            value.get("code").and_then(|v| v.as_str()).unwrap_or(""),
            value
                .get("keyshare_path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
        );
    });
    Ok(0)
}

pub(crate) async fn rotate_key(paths: &CofferPaths, json: bool) -> Result<i32, AgentErrorEnvelope> {
    let body = call(paths, "POST", "/v1/sync/rotate-key", Some(json!({}))).await?;
    print_result(json, &body, |value| {
        println!(
            "rotated key {} -> {} ({} secrets re-encrypted)",
            value
                .get("previous_fingerprint")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
            value
                .get("fingerprint")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
            value
                .get("secrets_reencrypted")
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
        );
    });
    Ok(0)
}
