//! Declarative TOML HTTP tool loader, environment selector, and reqwest executor.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use coffer_domain::http_tool::effective_tool_risk;
use coffer_domain::{
    HttpAuthConfig, HttpMethod, HttpToolDef, HttpToolError, HttpToolGroup, RequestState, RiskLevel,
    render_json_template, render_path_template, render_plain_template,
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

/// Build a redacted dry-run preview without touching network or exposing secret plaintext.
pub fn build_dry_run_preview(
    tool: &LoadedHttpTool,
    override_env: Option<&str>,
    args: &Value,
) -> Result<(String, DryRunPreview), HttpExecError> {
    let (env_name, env_cfg) = tool
        .group
        .resolve_env(override_env.or(Some(tool.active_env.as_str())))?;
    let rendered_path = render_path_template(&tool.def.path, args)?;
    let url = format!(
        "{}/{}",
        env_cfg.base_url.trim_end_matches('/'),
        rendered_path.trim_start_matches('/')
    );
    let mut headers = Vec::new();
    for (name, value) in &env_cfg.headers {
        headers.push((name.clone(), render_plain_template(value, args)));
    }
    for (name, value) in &tool.def.headers {
        headers.push((name.clone(), render_plain_template(value, args)));
    }
    if let Some(auth) = &env_cfg.auth {
        match auth {
            HttpAuthConfig::Bearer { secret } => {
                headers.push((
                    "Authorization".to_owned(),
                    format!("Bearer [REDACTED {secret}]"),
                ));
            }
            HttpAuthConfig::Header { header, secret } => {
                headers.push((header.clone(), format!("[REDACTED {secret}]")));
            }
        }
    }
    for (name, secret) in &env_cfg.secret_headers {
        headers.push((name.clone(), format!("[REDACTED {secret}]")));
    }
    let body = match tool.def.method {
        HttpMethod::Get | HttpMethod::Head => None,
        _ => {
            if let Some(template) = &tool.def.body_template {
                serde_json::from_str(&render_json_template(template, args))
                    .ok()
                    .or_else(|| Some(Value::String(render_json_template(template, args))))
            } else {
                Some(args.clone())
            }
        }
    };
    Ok((
        env_name,
        DryRunPreview {
            method: tool.def.method.as_str().to_owned(),
            url,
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
    let rendered_path = render_path_template(&tool.def.path, args)?;
    let url = format!(
        "{}/{}",
        env_cfg.base_url.trim_end_matches('/'),
        rendered_path.trim_start_matches('/')
    );

    let client =
        reqwest::Client::builder()
            .no_proxy()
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

    let mut req = client.request(method, &url);
    if let Some(auth) = &env_cfg.auth {
        let secret_ref = auth.secret_ref().map_err(HttpToolError::from)?;
        let secret_bytes = secrets.get(secret_ref.name())?;
        let secret_str = String::from_utf8_lossy(&secret_bytes);
        req = match auth {
            HttpAuthConfig::Bearer { .. } => req.bearer_auth(secret_str.as_ref()),
            HttpAuthConfig::Header { header, .. } => req.header(header, secret_str.as_ref()),
        };
    }
    for (header, value) in &env_cfg.headers {
        req = req.header(header, render_plain_template(value, args));
    }
    for (header, value) in &tool.def.headers {
        req = req.header(header, render_plain_template(value, args));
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
        req = req.header(header, format!("{prefix}{secret_str}"));
    }
    if !matches!(tool.def.method, HttpMethod::Get | HttpMethod::Head) {
        if let Some(template) = &tool.def.body_template {
            req = req
                .header("content-type", "application/json")
                .body(render_json_template(template, args));
        } else {
            req = req.json(args);
        }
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
