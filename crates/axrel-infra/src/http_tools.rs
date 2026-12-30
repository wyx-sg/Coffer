//! Declarative TOML HTTP tool loader, environment selector, and reqwest executor.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use axrel_app::http_tool_policy::{
    LoadedHttpTool, build_dry_run_preview as build_preview, loaded_tool, prepare_http_request,
    upsert_header,
};
use axrel_domain::{
    HttpAuthConfig, HttpMethod, HttpToolError, HttpToolGroup, RequestState, StreamMasker,
};
use axrel_ipc::{DryRunPreview, ToolSummary};
use serde_json::Value;
use thiserror::Error;

use crate::bindings_store::BindingsStore;
use crate::secret_store::{SecretStore, SecretStoreError};
use axrel_app::secret_policy::http_tool_target;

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
    #[error("outbound URL blocked: {0}")]
    BlockedUrl(String),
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
    static TOOL_ENVS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = TOOL_ENVS_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut map = load_active_envs(local_dir);
    map.insert(group_name.to_owned(), env_name.to_owned());
    let encoded = serde_json::to_vec_pretty(&map)
        .map_err(|e| HttpExecError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e)))?;
    crate::fs_atomic::write_0600_atomic(&local_dir.join("tool-envs.json"), &encoded)?;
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
            tools.push(loaded_tool(
                &group,
                &env_name,
                &env_cfg,
                available_envs.clone(),
                def,
            ));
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
    build_preview(tool, override_env, args).map_err(HttpExecError::from)
}

/// Execute an HTTP tool call with in-memory secret injection and honest `RequestState`.
pub async fn execute_http_tool(
    tool: &LoadedHttpTool,
    override_env: Option<&str>,
    args: &Value,
    secrets: &SecretStore,
    bindings: &BindingsStore,
) -> Result<(String, u16, Value), HttpExecError> {
    execute_http_tool_with_proxy(tool, override_env, args, secrets, bindings, None).await
}

/// Execute an HTTP tool call with optional self-proxy SSRF guard (`proxy_listen_addr`).
pub async fn execute_http_tool_with_proxy(
    tool: &LoadedHttpTool,
    override_env: Option<&str>,
    args: &Value,
    secrets: &SecretStore,
    bindings: &BindingsStore,
    proxy_listen_addr: Option<&str>,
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
        let secret_ref = axrel_domain::SecretRef::parse(secret).map_err(HttpToolError::from)?;
        secret_names.push(secret_ref.name().to_owned());
    }
    let has_secrets = !secret_names.is_empty();
    let prepared = prepare_http_request(tool, &env_cfg, args)?;
    axrel_app::secret_policy::validate_outbound_url(
        &prepared.url,
        has_secrets,
        env_cfg.allow_insecure_http,
        proxy_listen_addr,
    )
    .map_err(|e| HttpExecError::BlockedUrl(e.to_string()))?;
    for secret_name in secret_names {
        if !bindings.is_bound(&secret_name, &target) {
            return Err(HttpExecError::BindingRequired {
                secret: secret_name,
                target: target.clone(),
            });
        }
    }
    let mut headers = prepared.headers;
    let mut secret_values: Vec<Vec<u8>> = Vec::new();
    if let Some(auth) = &env_cfg.auth {
        let secret_ref = auth.secret_ref().map_err(HttpToolError::from)?;
        let secret_bytes = secrets.get(secret_ref.name())?;
        secret_values.push(secret_bytes.to_vec());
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
        let secret_ref = axrel_domain::SecretRef::parse(secret).map_err(HttpToolError::from)?;
        let secret_bytes = secrets.get(secret_ref.name())?;
        secret_values.push(secret_bytes.to_vec());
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
        .dns_resolver(crate::outbound_dns::SafeDnsResolver::for_url(
            &prepared.url,
            proxy_listen_addr,
        ))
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
        if name.eq_ignore_ascii_case("host") {
            return Err(HttpToolError::InvalidHeader(
                "Host header is not allowed in tool or environment headers".to_owned(),
            )
            .into());
        }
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
            message: mask_secrets(&e.to_string(), &secret_values),
        }
    })?;
    let status = resp.status().as_u16();
    let text = crate::outbound_dns::read_bounded_response_text(resp, 16 * 1024 * 1024)
        .await
        .map_err(|e| HttpExecError::Transport {
            state: RequestState::SentUnknown,
            message: mask_secrets(&e, &secret_values),
        })?;
    let masked = mask_secrets(&text, &secret_values);
    let mut parsed = serde_json::from_str(&masked).unwrap_or(Value::String(masked));
    if !secret_values.is_empty() {
        StreamMasker::new(&secret_values).mask_json_value(&mut parsed);
    }
    Ok((env_name, status, parsed))
}

#[derive(Debug, Clone)]
pub struct HttpToolOutcome {
    pub env: String,
    pub status_code: u16,
    pub output: Value,
    pub truncated: bool,
    pub full_output_path: Option<String>,
    pub next_action: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct ToolOutputGuard<'a> {
    pub outputs_dir: &'a Path,
    pub trace_id: &'a str,
    pub max_bytes: usize,
    pub proxy_listen_addr: Option<&'a str>,
}

/// Execute an HTTP tool call, mask secrets first, then apply output size protection.
pub async fn execute_http_tool_guarded(
    tool: &LoadedHttpTool,
    override_env: Option<&str>,
    args: &Value,
    secrets: &SecretStore,
    bindings: &BindingsStore,
    guard: ToolOutputGuard<'_>,
) -> Result<HttpToolOutcome, HttpExecError> {
    let (env, status_code, masked_output) = execute_http_tool_with_proxy(
        tool,
        override_env,
        args,
        secrets,
        bindings,
        guard.proxy_listen_addr,
    )
    .await?;
    let guarded = crate::tool_output::guard_tool_output(
        masked_output,
        guard.outputs_dir,
        guard.trace_id,
        guard.max_bytes,
    );
    Ok(HttpToolOutcome {
        env,
        status_code,
        output: guarded.output,
        truncated: guarded.truncated,
        full_output_path: guarded.full_output_path,
        next_action: guarded.next_action,
    })
}

fn mask_secrets(text: &str, secret_values: &[Vec<u8>]) -> String {
    let mut masker = StreamMasker::new(secret_values);
    let mut out = masker.feed(text.as_bytes());
    out.extend(masker.flush());
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
#[path = "http_tools_tests.rs"]
mod tests;
