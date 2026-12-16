//! Declarative `~/.coffer/vault/mcp.toml` configuration for upstream MCP servers
//! (stdio subprocesses and Streamable HTTP endpoints).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum McpConfigError {
    #[error("failed to parse mcp.toml: {0}")]
    Parse(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "transport", rename_all = "snake_case")]
pub enum McpTransportConfig {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    Http {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub name: String,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(flatten)]
    pub transport: McpTransportConfig,
}

impl McpServerConfig {
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled.unwrap_or(true)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpConfigFile {
    #[serde(default)]
    pub server: Vec<McpServerConfig>,
}

pub fn load_all_mcp_servers(vault_dir: &Path) -> Result<Vec<McpServerConfig>, McpConfigError> {
    let path = vault_dir.join("mcp.toml");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path)?;
    let parsed: McpConfigFile =
        toml::from_str(&raw).map_err(|e| McpConfigError::Parse(e.to_string()))?;
    Ok(parsed.server)
}

pub fn save_mcp_servers(
    vault_dir: &Path,
    servers: &[McpServerConfig],
) -> Result<(), McpConfigError> {
    fs::create_dir_all(vault_dir)?;
    let doc = McpConfigFile {
        server: servers.to_vec(),
    };
    let rendered =
        toml::to_string_pretty(&doc).map_err(|e| McpConfigError::Parse(e.to_string()))?;
    fs::write(vault_dir.join("mcp.toml"), rendered)?;
    Ok(())
}

pub fn load_mcp_servers(vault_dir: &Path) -> Result<Vec<McpServerConfig>, McpConfigError> {
    Ok(load_all_mcp_servers(vault_dir)?
        .into_iter()
        .filter(McpServerConfig::is_enabled)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stdio_and_http_mcp_servers() {
        let raw = r#"
[[server]]
name = "playwright"
transport = "stdio"
command = "npx"
args = ["@playwright/mcp@latest"]

[[server]]
name = "linear"
transport = "http"
url = "https://mcp.linear.app/mcp"
"#;
        let parsed: McpConfigFile = toml::from_str(raw).unwrap();
        assert_eq!(parsed.server.len(), 2);
        assert!(parsed.server[0].is_enabled());
    }
}
