//! Filesystem adapter for `~/.coffer/vault/mcp.toml` server configuration.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

pub use coffer_app::mcp_config::{McpConfigFile, McpServerConfig, McpTransportConfig};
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
    let parsed = coffer_app::mcp_config::parse_mcp_config(&raw).map_err(McpConfigError::Parse)?;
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
        coffer_app::mcp_config::render_mcp_config(servers).map_err(McpConfigError::Parse)?;
    crate::fs_atomic::write_0600_atomic(&vault_dir.join("mcp.toml"), rendered.as_bytes())?;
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
        let parsed = coffer_app::mcp_config::parse_mcp_config(raw).unwrap();
        assert_eq!(parsed.server.len(), 2);
        assert!(parsed.server[0].is_enabled());
    }
}
