//! Unified tool catalog over HTTP TOML tools and upstream MCP (stdio + Streamable HTTP)
//! with BM25 ToolSearch ranking, per-server discovery cache and schema validation.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use coffer_domain::{
    Bm25ToolDoc, PreparedToolIndex, RiskLevel, extract_schema_text, prepare_tool_index,
    rank_bm25_tools, rank_prepared_tools,
};
use coffer_ipc::ToolSummary;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::mcp_client::DiscoveredMcpTool;
use coffer_app::http_tool_policy::LoadedHttpTool;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolSource {
    Http,
    McpStdio,
    McpHttp,
}

impl ToolSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::McpStdio => "mcp_stdio",
            Self::McpHttp => "mcp_http",
        }
    }

    #[must_use]
    pub const fn mcp_dry_run_method(self) -> &'static str {
        match self {
            Self::McpStdio => "MCP_STDIO",
            Self::McpHttp => "MCP_HTTP",
            Self::Http => "HTTP",
        }
    }
}

#[derive(Debug, Clone)]
pub struct UnifiedTool {
    pub uid: String,
    pub namespace: String,
    pub bare_name: String,
    pub source: ToolSource,
    pub group_description: String,
    pub description: String,
    pub aliases: Vec<String>,
    pub input_schema: Option<Value>,
    pub declared_risk: RiskLevel,
    pub active_env: String,
    pub available_envs: Vec<String>,
    /// For MCP tools: the configured server name.
    pub server_name: Option<String>,
}

impl UnifiedTool {
    #[must_use]
    pub fn mcp_target(&self) -> String {
        match self.source {
            ToolSource::McpStdio => {
                format!("mcp-stdio:{}", self.server_name.clone().unwrap_or_default())
            }
            ToolSource::McpHttp => {
                format!("mcp-http:{}", self.server_name.clone().unwrap_or_default())
            }
            ToolSource::Http => format!("http:{}", self.namespace),
        }
    }
}

/// Convert loaded HTTP tool groups into unified catalog entries.
#[must_use]
pub fn unified_from_http(tools: &[LoadedHttpTool]) -> Vec<UnifiedTool> {
    tools
        .iter()
        .map(|t| UnifiedTool {
            uid: t.uid.clone(),
            namespace: t.group.group.name.clone(),
            bare_name: t.def.name.clone(),
            source: ToolSource::Http,
            group_description: format!("{} HTTP tool group", t.group.group.name),
            description: t.def.description.clone(),
            aliases: vec![format!("{}__{}", t.group.group.name, t.def.name)],
            input_schema: t.def.input_schema.clone(),
            declared_risk: t.risk,
            active_env: t.active_env.clone(),
            available_envs: t.available_envs.clone(),
            server_name: None,
        })
        .collect()
}

/// Convert discovered MCP tools into unified catalog entries.
#[must_use]
pub fn unified_from_mcp(
    server_name: &str,
    source: ToolSource,
    tools: &[DiscoveredMcpTool],
) -> Vec<UnifiedTool> {
    tools
        .iter()
        .map(|t| UnifiedTool {
            uid: format!("{}:{}", server_name, t.name),
            namespace: server_name.to_owned(),
            bare_name: t.name.clone(),
            source,
            group_description: format!("{server_name} MCP server"),
            description: t.description.clone(),
            aliases: vec![format!("{}__{}", server_name, t.name)],
            input_schema: t.input_schema.clone(),
            declared_risk: t.risk,
            active_env: "default".to_owned(),
            available_envs: vec!["default".to_owned()],
            server_name: Some(server_name.to_owned()),
        })
        .collect()
}

/// Resolve a requested tool name against the catalog, accepting `ns__tool` aliases.
#[must_use]
pub fn resolve_tool<'a>(catalog: &'a [UnifiedTool], requested: &str) -> Option<&'a UnifiedTool> {
    if let Some(found) = catalog.iter().find(|t| t.uid == requested) {
        return Some(found);
    }
    if !requested.contains(':') {
        let normalized = requested.replace("__", ":");
        if let Some(found) = catalog.iter().find(|t| t.uid == normalized) {
            return Some(found);
        }
    }
    catalog
        .iter()
        .find(|t| t.aliases.iter().any(|alias| alias == requested))
}

#[must_use]
pub fn summarize_unified(tool: &UnifiedTool, include_schema: bool) -> ToolSummary {
    ToolSummary {
        name: tool.uid.clone(),
        group: tool.namespace.clone(),
        active_env: tool.active_env.clone(),
        available_envs: tool.available_envs.clone(),
        risk: tool.declared_risk,
        description: tool.description.clone(),
        input_schema: if include_schema {
            tool.input_schema.clone()
        } else {
            None
        },
    }
}

#[must_use]
pub fn build_tool_doc(tool: &UnifiedTool) -> Bm25ToolDoc {
    let param_text = tool
        .input_schema
        .as_ref()
        .map(extract_schema_text)
        .unwrap_or_default();
    Bm25ToolDoc {
        id: tool.uid.clone(),
        namespace: tool.namespace.clone(),
        name: tool.bare_name.clone(),
        aliases: tool.aliases.clone(),
        group_desc: tool.group_description.clone(),
        description: tool.description.clone(),
        param_text,
    }
}

/// Pre-tokenized unified catalog reused across searches in the long-lived daemon.
pub struct PreparedUnifiedCatalog {
    tools: Vec<UnifiedTool>,
    index: PreparedToolIndex,
}

impl PreparedUnifiedCatalog {
    #[must_use]
    pub fn build(tools: Vec<UnifiedTool>) -> Self {
        let docs: Vec<Bm25ToolDoc> = tools.iter().map(build_tool_doc).collect();
        let index = prepare_tool_index(&docs);
        Self { tools, index }
    }

    #[must_use]
    pub fn tools(&self) -> &[UnifiedTool] {
        &self.tools
    }

    #[must_use]
    pub fn search(&self, query: &str, limit: usize, brief: bool) -> Vec<ToolSummary> {
        let hits = rank_prepared_tools(&self.index, query, limit);
        hits.into_iter()
            .filter_map(|hit| self.tools.iter().find(|t| t.uid == hit.id))
            .map(|tool| summarize_unified(tool, !brief))
            .collect()
    }
}

/// Rank unified tools (HTTP + MCP) using `TokenizerMode::ToolSearch` BM25F-lite.
#[must_use]
pub fn search_unified(
    catalog: &[UnifiedTool],
    query: &str,
    limit: usize,
    brief: bool,
) -> Vec<ToolSummary> {
    let docs: Vec<Bm25ToolDoc> = catalog.iter().map(build_tool_doc).collect();
    let hits = rank_bm25_tools(&docs, query, limit);
    hits.into_iter()
        .filter_map(|hit| catalog.iter().find(|t| t.uid == hit.id))
        .map(|tool| summarize_unified(tool, !brief))
        .collect()
}

/// Validate required JSON-schema object fields before any network/child traffic.
pub fn validate_required_args(tool: &UnifiedTool, args: &Value) -> Result<(), String> {
    let Some(required) = tool
        .input_schema
        .as_ref()
        .and_then(|s| s.get("required"))
        .and_then(Value::as_array)
    else {
        return Ok(());
    };
    let obj = args.as_object();
    for field in required {
        let Some(name) = field.as_str() else {
            continue;
        };
        let present = obj
            .and_then(|map| map.get(name))
            .is_some_and(|value| !value.is_null());
        if !present {
            return Err(format!("missing required argument '{name}'"));
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct CachedServerTools {
    pub tools: Vec<DiscoveredMcpTool>,
    pub fetched_at: Instant,
    pub last_error: Option<String>,
}

/// Per-server MCP catalog cache with TTL; failures on one server never block others.
pub struct McpCatalogCache {
    inner: std::sync::Mutex<HashMap<String, CachedServerTools>>,
    ttl: Duration,
}

impl McpCatalogCache {
    #[must_use]
    pub fn new(ttl: Duration) -> Self {
        Self {
            inner: std::sync::Mutex::new(HashMap::new()),
            ttl,
        }
    }

    pub fn get_fresh(&self, server: &str) -> Option<Vec<DiscoveredMcpTool>> {
        let guard = self.inner.lock().ok()?;
        let entry = guard.get(server)?;
        if entry.fetched_at.elapsed() <= self.ttl {
            Some(entry.tools.clone())
        } else {
            None
        }
    }

    pub fn get_any(&self, server: &str) -> Option<Vec<DiscoveredMcpTool>> {
        let guard = self.inner.lock().ok()?;
        guard.get(server).map(|entry| entry.tools.clone())
    }

    pub fn put(&self, server: &str, tools: Vec<DiscoveredMcpTool>) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.insert(
                server.to_owned(),
                CachedServerTools {
                    tools,
                    fetched_at: Instant::now(),
                    last_error: None,
                },
            );
        }
    }

    pub fn set_error(&self, server: &str, message: String) {
        if let Ok(mut guard) = self.inner.lock() {
            let now = Instant::now();
            let entry = guard
                .entry(server.to_owned())
                .or_insert_with(|| CachedServerTools {
                    tools: Vec::new(),
                    fetched_at: now,
                    last_error: None,
                });
            entry.fetched_at = now;
            entry.last_error = Some(message);
        }
    }

    pub fn get_error(&self, server: &str) -> Option<String> {
        let guard = self.inner.lock().ok()?;
        guard.get(server).and_then(|e| e.last_error.clone())
    }

    pub fn invalidate(&self, server: &str) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.remove(server);
        }
    }

    pub fn invalidate_all(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool(uid: &str, desc: &str, schema: Option<Value>) -> UnifiedTool {
        let (ns, name) = uid.split_once(':').unwrap_or(("ns", uid));
        UnifiedTool {
            uid: uid.to_owned(),
            namespace: ns.to_owned(),
            bare_name: name.to_owned(),
            source: ToolSource::Http,
            group_description: String::new(),
            description: desc.to_owned(),
            aliases: vec![format!("{ns}__{name}")],
            input_schema: schema,
            declared_risk: RiskLevel::Read,
            active_env: "default".to_owned(),
            available_envs: vec!["default".to_owned()],
            server_name: None,
        }
    }

    #[test]
    fn schema_validation_aliases_and_search_work() {
        let catalog = vec![
            tool(
                "user:lookup",
                "find user",
                Some(
                    json!({"type":"object","properties":{"phone_number":{"type":"string","description":"手机号"}},"required":["phone_number"]}),
                ),
            ),
            tool("jira:create_issue", "create an issue", None),
        ];
        assert!(resolve_tool(&catalog, "user__lookup").is_some());
        assert!(validate_required_args(&catalog[0], &json!({})).is_err());
        assert!(validate_required_args(&catalog[0], &json!({"phone_number":"123"})).is_ok());
        let hits = search_unified(&catalog, "手机号查用户", 3, true);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].name, "user:lookup");
        let shared = McpCatalogCache::new(Duration::from_secs(60));
        shared.put("srv", Vec::new());
        assert!(shared.get_fresh("srv").is_some());
        shared.invalidate("srv");
        assert!(shared.get_fresh("srv").is_none());
    }
}
