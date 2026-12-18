//! Pure HTTP tool catalog entry and dry-run request preparation.

use coffer_domain::http_tool::effective_tool_risk;
use coffer_domain::{
    HttpAuthConfig, HttpEnvConfig, HttpMethod, HttpToolDef, HttpToolError, HttpToolGroup,
    RiskLevel, render_body_template, render_header_template, render_http_request_target,
    template_holes, validate_tool_arguments,
};
use coffer_ipc::DryRunPreview;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct LoadedHttpTool {
    pub uid: String,
    pub group: HttpToolGroup,
    pub def: HttpToolDef,
    pub active_env: String,
    pub available_envs: Vec<String>,
    pub base_url: String,
    pub auth: Option<HttpAuthConfig>,
    pub risk: RiskLevel,
}

#[derive(Debug, Clone)]
pub struct PreparedHttp {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

/// Build a resolved catalog entry for one tool definition in a group.
#[must_use]
pub fn loaded_tool(
    group: &HttpToolGroup,
    env_name: &str,
    env_cfg: &coffer_domain::HttpEnvConfig,
    available_envs: Vec<String>,
    def: &HttpToolDef,
) -> LoadedHttpTool {
    LoadedHttpTool {
        uid: format!("{}:{}", group.group.name, def.name),
        group: group.clone(),
        def: def.clone(),
        active_env: env_name.to_owned(),
        available_envs,
        base_url: env_cfg.base_url.clone(),
        auth: env_cfg.auth.clone(),
        risk: effective_tool_risk(def, env_cfg),
    }
}

fn join_url(base_url: &str, target: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if target.starts_with('/') {
        format!("{base}{target}")
    } else {
        format!("{base}/{target}")
    }
}

pub fn upsert_header(headers: &mut Vec<(String, String)>, name: &str, value: String) {
    if let Some(existing) = headers
        .iter_mut()
        .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
    {
        existing.1 = value;
    } else {
        headers.push((name.to_owned(), value));
    }
}

pub fn prepare_http_request(
    tool: &LoadedHttpTool,
    env_cfg: &HttpEnvConfig,
    args: &Value,
) -> Result<PreparedHttp, HttpToolError> {
    validate_tool_arguments(tool.def.input_schema.as_ref(), args)
        .map_err(HttpToolError::InvalidArguments)?;
    let target = render_http_request_target(&tool.def.path, args, &env_cfg.variables)?;
    let url = join_url(&env_cfg.base_url, &target);
    let mut headers = Vec::new();
    for (name, value) in &env_cfg.headers {
        if let Some(rendered) = render_header_template(value, args, &env_cfg.variables)? {
            upsert_header(&mut headers, name, rendered);
        }
    }
    for (name, value) in &tool.def.headers {
        if let Some(rendered) = render_header_template(value, args, &env_cfg.variables)? {
            upsert_header(&mut headers, name, rendered);
        }
    }
    if headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("host"))
    {
        return Err(HttpToolError::InvalidHeader(
            "Host header is not allowed in tool or environment headers".to_owned(),
        ));
    }
    let body = if let Some(template) = &tool.def.body_template {
        Some(render_body_template(template, args, &env_cfg.variables)?)
    } else if matches!(
        tool.def.method,
        HttpMethod::Post | HttpMethod::Put | HttpMethod::Patch
    ) {
        let used = template_holes(&tool.def.path, &tool.def.headers, None);
        let rest: serde_json::Map<String, Value> = args
            .as_object()
            .map(|map| {
                map.iter()
                    .filter(|(key, _)| !used.contains(*key))
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default();
        if rest.is_empty() {
            None
        } else {
            Some(
                serde_json::to_string(&Value::Object(rest))
                    .map_err(|error| HttpToolError::InvalidBodyTemplate(error.to_string()))?,
            )
        }
    } else {
        None
    };
    Ok(PreparedHttp { url, headers, body })
}

/// Build a redacted dry-run preview without touching network or exposing secret plaintext.
pub fn build_dry_run_preview(
    tool: &LoadedHttpTool,
    override_env: Option<&str>,
    args: &Value,
) -> Result<(String, DryRunPreview), HttpToolError> {
    let (env_name, env_cfg) = tool
        .group
        .resolve_env(override_env.or(Some(tool.active_env.as_str())))?;
    let prepared = prepare_http_request(tool, &env_cfg, args)?;
    let mut headers = prepared.headers;
    if let Some(auth) = &env_cfg.auth {
        match auth {
            HttpAuthConfig::Bearer { secret } => upsert_header(
                &mut headers,
                "Authorization",
                format!("Bearer [REDACTED {secret}]"),
            ),
            HttpAuthConfig::Header { header, secret } => {
                upsert_header(&mut headers, header, format!("[REDACTED {secret}]"));
            }
        }
    }
    for (name, secret) in &env_cfg.secret_headers {
        upsert_header(&mut headers, name, format!("[REDACTED {secret}]"));
    }
    let body = prepared
        .body
        .map(|raw| serde_json::from_str(&raw).unwrap_or(Value::String(raw)));
    Ok((
        env_name,
        DryRunPreview {
            method: tool.def.method.as_str().to_owned(),
            url: prepared.url,
            headers,
            body,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_redacts_secret_refs_and_uses_group_env() {
        let raw = r#"
[group]
name = "demo"
default_env = "test"

[env.test]
base_url = "http://127.0.0.1:9"
secret_headers = { "X-Token" = "secret://demo-token" }

[[tool]]
name = "ping"
method = "POST"
path = "/ping/{id}"
description = "Ping"
risk = "read"
input_schema = { type = "object", properties = { id = { type = "string" } }, required = ["id"] }
body_template = "{\"id\":\"{id}\"}"
"#;
        let group = HttpToolGroup::parse_toml(raw).unwrap();
        let (env_name, env_cfg) = group.resolve_env(Some("test")).unwrap();
        let tool = loaded_tool(
            &group,
            &env_name,
            &env_cfg,
            vec!["test".to_owned()],
            &group.tool[0],
        );
        let (resolved, preview) =
            build_dry_run_preview(&tool, Some("test"), &serde_json::json!({"id": "42"})).unwrap();
        assert_eq!(resolved, "test");
        assert_eq!(preview.url, "http://127.0.0.1:9/ping/42");
        assert!(preview
            .headers
            .iter()
            .any(|(name, value)| name == "X-Token" && value == "[REDACTED secret://demo-token]"));
        assert_eq!(preview.body, Some(serde_json::json!({"id": "42"})));
    }

    #[test]
    fn prepare_rejects_host_header_in_tool_or_env_headers() {
        let raw = r#"
[group]
name = "demo"
default_env = "test"

[env.test]
base_url = "http://127.0.0.1:9"
headers = { "Host" = "evil.example" }

[[tool]]
name = "ping"
method = "GET"
path = "/ping"
description = "Ping"
"#;
        let group = HttpToolGroup::parse_toml(raw).unwrap();
        let (env_name, env_cfg) = group.resolve_env(Some("test")).unwrap();
        let tool = loaded_tool(&group, &env_name, &env_cfg, vec![], &group.tool[0]);
        let err = prepare_http_request(&tool, &env_cfg, &Value::Null).unwrap_err();
        assert!(matches!(err, HttpToolError::InvalidHeader(_)));
    }
}
