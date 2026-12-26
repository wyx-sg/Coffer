//! Filesystem adapter for `~/.axrel/vault/mcp.toml` server configuration.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

pub use axrel_app::mcp_config::{McpConfigFile, McpServerConfig, McpTransportConfig};
use thiserror::Error;

static MCP_CONFIG_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Error)]
pub enum McpConfigError {
    #[error("failed to parse mcp.toml: {0}")]
    Parse(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

pub fn load_all_mcp_servers(vault_dir: &Path) -> Result<Vec<McpServerConfig>, McpConfigError> {
    let path = vault_dir.join("mcp.toml");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path)?;
    let parsed = axrel_app::mcp_config::parse_mcp_config(&raw).map_err(McpConfigError::Parse)?;
    Ok(parsed.server)
}

pub fn save_mcp_servers(
    vault_dir: &Path,
    servers: &[McpServerConfig],
) -> Result<(), McpConfigError> {
    let _guard = MCP_CONFIG_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let rendered =
        axrel_app::mcp_config::render_mcp_config(servers).map_err(McpConfigError::Parse)?;
    crate::fs_atomic::write_0600_atomic(&vault_dir.join("mcp.toml"), rendered.as_bytes())?;
    Ok(())
}

/// Atomically read-modify-write `vault/mcp.toml` under `MCP_CONFIG_LOCK`.
pub fn update_mcp_servers<T, F>(vault_dir: &Path, mutate: F) -> Result<T, McpConfigError>
where
    F: FnOnce(&mut Vec<McpServerConfig>) -> Result<T, McpConfigError>,
{
    let _guard = MCP_CONFIG_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut servers = load_all_mcp_servers(vault_dir)?;
    let out = mutate(&mut servers)?;
    let rendered =
        axrel_app::mcp_config::render_mcp_config(&servers).map_err(McpConfigError::Parse)?;
    crate::fs_atomic::write_0600_atomic(&vault_dir.join("mcp.toml"), rendered.as_bytes())?;
    Ok(out)
}

pub fn load_mcp_servers(vault_dir: &Path) -> Result<Vec<McpServerConfig>, McpConfigError> {
    Ok(load_all_mcp_servers(vault_dir)?
        .into_iter()
        .filter(McpServerConfig::is_enabled)
        .collect())
}

#[cfg(test)]
mod tests {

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
        let parsed = axrel_app::mcp_config::parse_mcp_config(raw).unwrap();
        assert_eq!(parsed.server.len(), 2);
        assert!(parsed.server[0].is_enabled());
    }
}
