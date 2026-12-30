//! Declarative TOML Custom HTTP Tool group definitions (with named `test`/`live` environments).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::{RiskLevel, SecretRef, SecretRefError};

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HttpToolError {
    #[error("invalid TOML tool definition: {0}")]
    ParseToml(String),
    #[error("invalid secret reference in auth config: {0}")]
    InvalidSecretRef(#[from] SecretRefError),
    #[error("environment '{0}' not found in group '{1}'")]
    UnknownEnv(String, String),
    #[error("missing required path parameter(s): {0}")]
    MissingPathParam(String),
    #[error("environment defines no variable '{0}'")]
    MissingEnvVariable(String),
    #[error("the body template did not produce valid JSON: {0}")]
    InvalidBodyTemplate(String),
    #[error("the arguments do not match the tool's schema: {0}")]
    InvalidArguments(String),
    #[error("invalid HTTP header: {0}")]
    InvalidHeader(String),
    #[error("tool group '{0}' has no base_url and no environments configured")]
    MissingBaseUrl(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpMethod {
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
}

impl HttpMethod {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Head => "HEAD",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }

    #[must_use]
    pub const fn default_risk(self) -> RiskLevel {
        match self {
            Self::Get | Self::Head => RiskLevel::Read,
            Self::Post | Self::Put | Self::Patch => RiskLevel::Write,
            Self::Delete => RiskLevel::Destructive,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HttpAuthConfig {
    Bearer { secret: String },
    Header { header: String, secret: String },
}

impl HttpAuthConfig {
    pub fn secret_ref(&self) -> Result<SecretRef, SecretRefError> {
        let raw = match self {
            Self::Bearer { secret } | Self::Header { secret, .. } => secret,
        };
        SecretRef::parse(raw)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpEnvConfig {
    pub base_url: String,
    pub auth: Option<HttpAuthConfig>,
    #[serde(default)]
    pub require_confirm: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_insecure_http: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub secret_headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub auth_prefixes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variables: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpGroupMeta {
    pub name: String,
    #[serde(default)]
    pub enabled: Option<bool>,
    pub default_env: Option<String>,
    pub base_url: Option<String>,
    pub auth: Option<HttpAuthConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HttpToolDef {
    pub name: String,
    pub method: HttpMethod,
    pub path: String,
    #[serde(default)]
    pub description: String,
    pub risk: Option<RiskLevel>,
    #[serde(default)]
    pub input_schema: Option<Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_template: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HttpToolGroup {
    pub group: HttpGroupMeta,
    #[serde(default)]
    pub env: BTreeMap<String, HttpEnvConfig>,
    #[serde(default)]
    pub tool: Vec<HttpToolDef>,
}

impl HttpToolGroup {
    pub fn parse_toml(raw: &str) -> Result<Self, HttpToolError> {
        let parsed: Self =
            toml::from_str(raw).map_err(|e| HttpToolError::ParseToml(e.to_string()))?;
        if let Some(auth) = &parsed.group.auth {
            let _ = auth.secret_ref()?;
        }
        for env_cfg in parsed.env.values() {
            if let Some(auth) = &env_cfg.auth {
                let _ = auth.secret_ref()?;
            }
            for (name, value) in &env_cfg.variables {
                let mut chars = name.chars();
                let valid_name = chars
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && name.len() <= 64;
                if !valid_name {
                    return Err(HttpToolError::ParseToml(format!(
                        "variable name '{name}' must be letters, digits and '_'"
                    )));
                }
                if value.contains(['{', '}', '\r', '\n']) || value.len() > 2000 {
                    return Err(HttpToolError::ParseToml(format!(
                        "variable '{name}' may not hold braces, line breaks or exceed 2000 chars"
                    )));
                }
            }
        }
        Ok(parsed)
    }

    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.group.enabled.unwrap_or(true)
    }

    #[must_use]
    pub fn timeout_seconds(&self) -> u64 {
        self.group.timeout_seconds.unwrap_or(30).clamp(1, 300)
    }

    pub fn resolve_env(
        &self,
        requested: Option<&str>,
    ) -> Result<(String, HttpEnvConfig), HttpToolError> {
        if let Some(env_name) = requested {
            let cfg = self.env.get(env_name).ok_or_else(|| {
                HttpToolError::UnknownEnv(env_name.to_owned(), self.group.name.clone())
            })?;
            return Ok((env_name.to_owned(), cfg.clone()));
        }
        if let Some(default_name) = &self.group.default_env
            && let Some(cfg) = self.env.get(default_name)
        {
            return Ok((default_name.clone(), cfg.clone()));
        }
        if let Some((first_name, first_cfg)) = self.env.iter().next() {
            return Ok((first_name.clone(), first_cfg.clone()));
        }
        let base_url = self
            .group
            .base_url
            .clone()
            .ok_or_else(|| HttpToolError::MissingBaseUrl(self.group.name.clone()))?;
        Ok((
            "default".to_owned(),
            HttpEnvConfig {
                base_url,
                auth: self.group.auth.clone(),
                require_confirm: false,
                allow_insecure_http: false,
                headers: BTreeMap::new(),
                secret_headers: BTreeMap::new(),
                auth_prefixes: BTreeMap::new(),
                variables: BTreeMap::new(),
            },
        ))
    }
}

/// Resolve effective risk for a tool in an environment (fail-closed):
/// - `DELETE` can never be downgraded below `Destructive` by unsealed TOML.
/// - `PUT`/`PATCH` can never be downgraded below `Write` by unsealed TOML.
/// - `POST` defaults to `Write`, allows explicit `risk = "read"` for GraphQL/RPC
///   queries on non-confirm envs, and is upgraded to `Destructive` when `env.require_confirm` is set.
#[must_use]
pub fn effective_tool_risk(tool: &HttpToolDef, env: &HttpEnvConfig) -> RiskLevel {
    let default_risk = tool.method.default_risk();
    let method_floor = match tool.method {
        HttpMethod::Delete => RiskLevel::Destructive,
        HttpMethod::Put | HttpMethod::Patch => RiskLevel::Write,
        HttpMethod::Get | HttpMethod::Head | HttpMethod::Post => RiskLevel::Read,
    };
    let declared = tool.risk.unwrap_or(default_risk);
    let base = crate::stricter_risk(declared, method_floor);
    if env.require_confirm
        && (matches!(base, RiskLevel::Write | RiskLevel::Destructive)
            || matches!(tool.method, HttpMethod::Post))
    {
        RiskLevel::Destructive
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_path_template;

    #[test]
    fn parses_multi_env_toml_and_renders_path() {
        let raw = r#"
[group]
name = "jira"
default_env = "test"

[env.test]
base_url = "https://test.jira.local"
auth = { type = "bearer", secret = "secret://jira-test" }

[env.live]
base_url = "https://jira.local"
auth = { type = "bearer", secret = "secret://jira-live" }
require_confirm = true

[[tool]]
name = "get_issue"
method = "GET"
path = "/rest/api/2/issue/{key}"
description = "Fetch Jira issue"

[[tool]]
name = "update_issue"
method = "PUT"
path = "/rest/api/2/issue/{key}"
description = "Update Jira issue"
"#;
        let group = HttpToolGroup::parse_toml(raw).unwrap();
        let (env_name, env_cfg) = group.resolve_env(Some("live")).unwrap();
        assert_eq!(env_name, "live");
        assert_eq!(
            effective_tool_risk(&group.tool[0], &env_cfg),
            RiskLevel::Read
        );
        assert_eq!(
            effective_tool_risk(&group.tool[1], &env_cfg),
            RiskLevel::Destructive
        );

        let args = serde_json::json!({"key": "PROD-402"});
        assert_eq!(
            render_path_template(&group.tool[0].path, &args).unwrap(),
            "/rest/api/2/issue/PROD-402"
        );
    }

    #[test]
    fn effective_tool_risk_never_downgrades_below_http_method_default() {
        let raw = r#"
[group]
name = "demo"
default_env = "test"

[env.test]
base_url = "https://api.example.com"

[[tool]]
name = "cleanup"
method = "DELETE"
path = "/items/{id}"
description = "delete"
risk = "read"

[[tool]]
name = "update"
method = "PUT"
path = "/items/{id}"
description = "update"
risk = "read"

[[tool]]
name = "gql_search"
method = "POST"
path = "/graphql"
description = "graphql query"
risk = "read"
"#;
        let group = HttpToolGroup::parse_toml(raw).unwrap();
        let (_, env) = group.resolve_env(Some("test")).unwrap();
        assert_eq!(
            effective_tool_risk(&group.tool[0], &env),
            RiskLevel::Destructive
        );
        assert_eq!(effective_tool_risk(&group.tool[1], &env), RiskLevel::Write);
        assert_eq!(effective_tool_risk(&group.tool[2], &env), RiskLevel::Read);
        let mut live_env = env;
        live_env.require_confirm = true;
        assert_eq!(
            effective_tool_risk(&group.tool[2], &live_env),
            RiskLevel::Destructive
        );
    }
}
