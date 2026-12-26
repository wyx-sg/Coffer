//! Pure MCP configuration types and TOML parsing/rendering.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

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
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        allow_insecure_http: bool,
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

pub fn parse_mcp_config(raw: &str) -> Result<McpConfigFile, String> {
    toml::from_str::<McpConfigFile>(raw).map_err(|error| error.to_string())
}

pub fn render_mcp_config(servers: &[McpServerConfig]) -> Result<String, String> {
    let doc = McpConfigFile {
        server: servers.to_vec(),
    };
    toml::to_string_pretty(&doc).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_renders_stdio_and_http_servers() {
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
enabled = false
"#;
        let parsed = parse_mcp_config(raw).unwrap();
        assert_eq!(parsed.server.len(), 2);
        assert!(parsed.server[0].is_enabled());
        assert!(!parsed.server[1].is_enabled());
        let rendered = render_mcp_config(&parsed.server).unwrap();
        let reparsed = parse_mcp_config(&rendered).unwrap();
        assert_eq!(reparsed, parsed);
        assert!(parse_mcp_config("[[server]]\nname = ").is_err());
    }
}
