//! Declarative TOML HTTP tool loader, environment selector, and reqwest executor.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use coffer_domain::http_tool::effective_tool_risk;
use coffer_domain::{
    HttpAuthConfig, HttpEnvConfig, HttpMethod, HttpToolDef, HttpToolError, HttpToolGroup,
    RequestState, RiskLevel, render_body_template, render_header_template,
    render_http_request_target, template_holes, validate_tool_arguments,
};
use coffer_ipc::{DryRunPreview, ToolSummary};
use serde_json::Value;
use thiserror::Error;

use crate::binding_targets::http_tool_target;
use crate::bindings_store::BindingsStore;
use crate::secret_store::{SecretStore, SecretStoreError};

#[derive(Debug, Error)]
pub enum HttpExecError {
    #[error(transparent)]
    Tool(#[from] HttpToolError),
    #[error(transparent)]
    Secret(#[from] SecretStoreError),
    #[error("tool not found: {0}")]
    NotFound(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("http request error ({state:?}): {message}")]
    Transport {
        state: RequestState,
        message: String,
    },
    #[error("secret binding required for secret://{secret} → {target}")]
    BindingRequired { secret: String, target: String },
}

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

/// Load all enabled `*.toml` HTTP tool groups from `http_tools_dir`.
pub fn load_http_groups(http_tools_dir: &Path) -> Result<Vec<HttpToolGroup>, HttpExecError> {
    if !http_tools_dir.exists() {
        return Ok(Vec::new());
    }
    let mut groups = Vec::new();
    for entry in fs::read_dir(http_tools_dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("toml") {
            continue;
        }
        let raw = fs::read_to_string(&path)?;
        let group = HttpToolGroup::parse_toml(&raw)?;
        if group.is_enabled() {
            groups.push(group);
        }
    }
    groups.sort_by(|a, b| a.group.name.cmp(&b.group.name));
    Ok(groups)
}

pub fn load_active_envs(local_dir: &Path) -> BTreeMap<String, String> {
    let path = local_dir.join("tool-envs.json");
    let Ok(raw) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_active_env(
    local_dir: &Path,
    group_name: &str,
    env_name: &str,
) -> Result<(), HttpExecError> {
    let mut map = load_active_envs(local_dir);
    map.insert(group_name.to_owned(), env_name.to_owned());
    fs::create_dir_all(local_dir)?;
    let encoded = serde_json::to_vec_pretty(&map)
        .map_err(|e| HttpExecError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e)))?;
    fs::write(local_dir.join("tool-envs.json"), encoded)?;
    Ok(())
}

/// Flatten loaded groups into searchable tool entries using saved or default environments.
pub fn resolve_catalog(
    http_tools_dir: &Path,
    local_dir: &Path,
) -> Result<Vec<LoadedHttpTool>, HttpExecError> {
    let groups = load_http_groups(http_tools_dir)?;
    let active_envs = load_active_envs(local_dir);
    let mut tools = Vec::new();

    for group in groups {
        let requested_env = active_envs.get(&group.group.name).map(String::as_str);
        let (env_name, env_cfg) = group.resolve_env(requested_env)?;
        let available_envs: Vec<String> = if group.env.is_empty() {
            vec![env_name.clone()]
        } else {
            group.env.keys().cloned().collect()
        };

        for def in &group.tool {
            let risk = effective_tool_risk(def, &env_cfg);
            tools.push(LoadedHttpTool {
                uid: format!("{}:{}", group.group.name, def.name),
                group: group.clone(),
                def: def.clone(),
                active_env: env_name.clone(),
                available_envs: available_envs.clone(),
                base_url: env_cfg.base_url.clone(),
                auth: env_cfg.auth.clone(),
                risk,
            });
        }
    }
    Ok(tools)
}

#[must_use]
pub fn summarize_tool(tool: &LoadedHttpTool, include_schema: bool) -> ToolSummary {
    ToolSummary {
        name: tool.uid.clone(),
        group: tool.group.group.name.clone(),
        active_env: tool.active_env.clone(),
        available_envs: tool.available_envs.clone(),
        risk: tool.risk,
        description: tool.def.description.clone(),
        input_schema: if include_schema {
            tool.def.input_schema.clone()
        } else {
            None
        },
    }
}

/// Rank catalog tools with CJK BM25 (returns Top-K with schemas unless `brief == true`).
#[must_use]
pub fn search_catalog(
    catalog: &[LoadedHttpTool],
    query: &str,
    limit: usize,
    brief: bool,
) -> Vec<ToolSummary> {
    let unified = crate::tool_catalog::unified_from_http(catalog);
    crate::tool_catalog::search_unified(&unified, query, limit, brief)
}

fn join_url(base_url: &str, target: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if target.starts_with('/') {
        format!("{base}{target}")
    } else {
        format!("{base}/{target}")
    }
}

fn upsert_header(headers: &mut Vec<(String, String)>, name: &str, value: String) {
    if let Some(existing) = headers
        .iter_mut()
        .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
    {
        existing.1 = value;
    } else {
        headers.push((name.to_owned(), value));
    }
}

struct PreparedHttp {
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
}

fn prepare_http(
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
                    .map_err(|e| HttpToolError::InvalidBodyTemplate(e.to_string()))?,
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
) -> Result<(String, DryRunPreview), HttpExecError> {
    let (env_name, env_cfg) = tool
        .group
        .resolve_env(override_env.or(Some(tool.active_env.as_str())))?;
    let prepared = prepare_http(tool, &env_cfg, args)?;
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

/// Execute an HTTP tool call with in-memory secret injection and honest `RequestState`.
pub async fn execute_http_tool(
    tool: &LoadedHttpTool,
    override_env: Option<&str>,
    args: &Value,
    secrets: &SecretStore,
    bindings: &BindingsStore,
) -> Result<(String, u16, Value), HttpExecError> {
    let (env_name, env_cfg) = tool
        .group
        .resolve_env(override_env.or(Some(tool.active_env.as_str())))?;
    let target = http_tool_target(&tool.group.group.name, &env_name, &env_cfg.base_url);
    let mut secret_names = Vec::new();
    if let Some(auth) = &env_cfg.auth {
        secret_names.push(
            auth.secret_ref()
                .map_err(HttpToolError::from)?
                .name()
                .to_owned(),
        );
    }
    for secret in env_cfg.secret_headers.values() {
        let secret_ref = coffer_domain::SecretRef::parse(secret).map_err(HttpToolError::from)?;
        secret_names.push(secret_ref.name().to_owned());
    }
    for secret_name in secret_names {
        if !bindings.is_bound(&secret_name, &target) {
            return Err(HttpExecError::BindingRequired {
                secret: secret_name,
                target: target.clone(),
            });
        }
    }
    let prepared = prepare_http(tool, &env_cfg, args)?;
    let mut headers = prepared.headers;
    if let Some(auth) = &env_cfg.auth {
        let secret_ref = auth.secret_ref().map_err(HttpToolError::from)?;
        let secret_bytes = secrets.get(secret_ref.name())?;
        let secret_str = String::from_utf8_lossy(&secret_bytes);
        match auth {
            HttpAuthConfig::Bearer { .. } => upsert_header(
                &mut headers,
                "Authorization",
                format!("Bearer {secret_str}"),
            ),
            HttpAuthConfig::Header { header, .. } => {
                upsert_header(&mut headers, header, secret_str.into_owned());
            }
        }
    }
    for (header, secret) in &env_cfg.secret_headers {
        let secret_ref = coffer_domain::SecretRef::parse(secret).map_err(HttpToolError::from)?;
        let secret_bytes = secrets.get(secret_ref.name())?;
        let secret_str = String::from_utf8_lossy(&secret_bytes);
        let prefix = env_cfg
            .auth_prefixes
            .get(header)
            .map(|p| format!("{p} "))
            .unwrap_or_default();
        upsert_header(&mut headers, header, format!("{prefix}{secret_str}"));
    }
    if prepared.body.is_some()
        && !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-type"))
    {
        headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
    }

    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(tool.group.timeout_seconds()))
        .build()
        .map_err(|e| HttpExecError::Transport {
            state: RequestState::NotSent,
            message: e.to_string(),
        })?;
    let method = match tool.def.method {
        HttpMethod::Get => reqwest::Method::GET,
        HttpMethod::Head => reqwest::Method::HEAD,
        HttpMethod::Post => reqwest::Method::POST,
        HttpMethod::Put => reqwest::Method::PUT,
        HttpMethod::Patch => reqwest::Method::PATCH,
        HttpMethod::Delete => reqwest::Method::DELETE,
    };
    let mut header_map = reqwest::header::HeaderMap::new();
    for (name, value) in headers {
        let header_name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|e| HttpToolError::InvalidHeader(format!("{name}: {e}")))?;
        let header_value = reqwest::header::HeaderValue::from_str(&value)
            .map_err(|e| HttpToolError::InvalidHeader(format!("{name}: {e}")))?;
        header_map.insert(header_name, header_value);
    }
    let mut req = client.request(method, &prepared.url).headers(header_map);
    if let Some(body) = prepared.body {
        req = req.body(body);
    }
    let resp = req.send().await.map_err(|e| {
        let state = if e.is_connect() || e.is_builder() {
            RequestState::NotSent
        } else {
            RequestState::SentUnknown
        };
        HttpExecError::Transport {
            state,
            message: e.to_string(),
        }
    })?;
    let status = resp.status().as_u16();
    let text = resp.text().await.map_err(|e| HttpExecError::Transport {
        state: RequestState::SentUnknown,
        message: e.to_string(),
    })?;
    let parsed = serde_json::from_str(&text).unwrap_or(Value::String(text));
    Ok((env_name, status, parsed))
}
