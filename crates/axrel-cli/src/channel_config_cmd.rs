//! CLI handlers for channel config show/enable/disable/set.

use serde_json::Value;

use axrel_domain::RequestState;
use axrel_infra::AxrelPaths;
use axrel_ipc::AgentErrorEnvelope;

use crate::sync_cmd::url_escape;
use crate::uds_client;

fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        request_state: RequestState::NotSent,
        message,
        next_action: next.to_owned(),
    }
}

async fn call(
    paths: &AxrelPaths,
    method: &str,
    uri: &str,
    body: Option<String>,
) -> Result<(u16, String), AgentErrorEnvelope> {
    uds_client::send_json(&paths.admin_sock(), method, uri, body)
        .await
        .map_err(crate::uds_error_envelope)
}

fn ok_or_err(code: u16, body: String) -> Result<String, AgentErrorEnvelope> {
    if (200..300).contains(&code) {
        return Ok(body);
    }
    if let Ok(env) = serde_json::from_str::<AgentErrorEnvelope>(&body) {
        return Err(env);
    }
    Err(envelope(
        "daemon_http_error",
        format!("daemon returned HTTP {code}: {body}"),
        "Run `axrel doctor --json` for diagnostics",
    ))
}

async fn load_config(
    paths: &AxrelPaths,
    target: &str,
) -> Result<(Value, String), AgentErrorEnvelope> {
    let (code, body) = call(
        paths,
        "GET",
        &format!("/v1/channels/{}/config", url_escape(target)),
        None,
    )
    .await?;
    let body = ok_or_err(code, body)?;
    let parsed: Value = serde_json::from_str(&body)
        .map_err(|e| envelope("decode_failed", e.to_string(), "Retry"))?;
    let revision = parsed
        .get("revision")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let config = parsed.get("config").cloned().unwrap_or(Value::Null);
    Ok((config, revision))
}

async fn save_config(
    paths: &AxrelPaths,
    target: &str,
    config: Value,
    revision: &str,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let payload = serde_json::json!({"config": config, "revision": revision}).to_string();
    let (code, body) = call(
        paths,
        "POST",
        &format!("/v1/channels/{}/config", url_escape(target)),
        Some(payload),
    )
    .await?;
    let body = ok_or_err(code, body)?;
    if json {
        println!("{body}");
    } else {
        println!("saved channel {target}");
    }
    Ok(())
}

pub async fn cmd_show(
    paths: &AxrelPaths,
    target: &str,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let (config, revision) = load_config(paths, target).await?;
    if json {
        println!(
            "{}",
            serde_json::json!({"config": config, "revision": revision})
        );
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(&config).unwrap_or_default()
        );
    }
    Ok(())
}

pub async fn cmd_toggle(
    paths: &AxrelPaths,
    target: &str,
    enabled: bool,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let (mut config, revision) = load_config(paths, target).await?;
    let Some(object) = config.as_object_mut() else {
        return Err(envelope(
            "invalid_config",
            "config is not an object".to_owned(),
            "Check channels.toml",
        ));
    };
    object.insert("enabled".to_owned(), Value::Bool(enabled));
    save_config(paths, target, config, &revision, json).await
}

fn parse_field_value(field: &str, raw: &str) -> Result<Value, AgentErrorEnvelope> {
    match field {
        "enabled" | "require_mention" | "others_can_ask" => {
            raw.parse::<bool>().map(Value::Bool).map_err(|_| {
                envelope(
                    "invalid_value",
                    format!("{field} expects true/false"),
                    "Pass true or false",
                )
            })
        }
        "wait_after_text_seconds"
        | "wait_after_forward_seconds"
        | "new_conversation_after_idle_hours" => raw
            .parse::<f64>()
            .map(|value| serde_json::json!(value))
            .map_err(|_| {
                envelope(
                    "invalid_value",
                    format!("{field} expects a number"),
                    "Pass a numeric value",
                )
            }),
        "directories" | "bridge_args" => {
            let items: Vec<Value> = raw
                .split(',')
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
                .map(|value| Value::String(value.to_owned()))
                .collect();
            Ok(Value::Array(items))
        }
        "bot_token_secret"
        | "api_base_url"
        | "app_id"
        | "app_secret_ref"
        | "sdk_dir"
        | "bridge_command"
        | "transcribe_provider"
        | "transcribe_model" => {
            if raw.is_empty() {
                Ok(Value::Null)
            } else {
                Ok(Value::String(raw.to_owned()))
            }
        }
        "name" | "default_agent" | "direct_reply_style" | "group_reply_style" => {
            Ok(Value::String(raw.to_owned()))
        }
        other => Err(envelope(
            "unknown_channel_field",
            format!("unsupported channel field: {other}"),
            "Supported fields: name, default_agent, enabled, require_mention, others_can_ask, wait_after_text_seconds, wait_after_forward_seconds, new_conversation_after_idle_hours, directories, direct_reply_style, group_reply_style, bot_token_secret, api_base_url, app_id, app_secret_ref, sdk_dir, bridge_command, bridge_args, transcribe_provider, transcribe_model",
        )),
    }
}

pub(crate) fn emit_human_or_json(body: &str, json: bool) {
    if json {
        println!("{body}");
    } else if let Ok(val) = serde_json::from_str::<serde_json::Value>(body) {
        if let Some(text) = val
            .get("detail")
            .or_else(|| val.get("message"))
            .and_then(serde_json::Value::as_str)
        {
            println!("{text}");
        } else if let Some(items) = val.get("messages").and_then(serde_json::Value::as_array) {
            for item in items {
                let s = item.get("sender").and_then(|v| v.as_str()).unwrap_or("?");
                let t = item.get("text").and_then(|v| v.as_str()).unwrap_or("");
                println!("[{s}] {t}");
            }
        } else if val.get("sent").and_then(serde_json::Value::as_bool) == Some(true) {
            let ch = val
                .get("channel")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("channel");
            println!("sent notification via {ch}");
        } else if val.get("ok").and_then(serde_json::Value::as_bool) == Some(true) {
            println!("ok");
        } else {
            println!("{body}");
        }
    } else if !body.trim().is_empty() {
        println!("{body}");
    }
}

pub async fn cmd_set(
    paths: &AxrelPaths,
    target: &str,
    field: &str,
    raw_value: &str,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let (mut config, revision) = load_config(paths, target).await?;
    let value = parse_field_value(field, raw_value)?;
    let Some(object) = config.as_object_mut() else {
        return Err(envelope(
            "invalid_config",
            "config is not an object".to_owned(),
            "Check channels.toml",
        ));
    };
    object.insert(field.to_owned(), value);
    save_config(paths, target, config, &revision, json).await
}
