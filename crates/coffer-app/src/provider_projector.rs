//! Host provider projection port (implemented by `coffer-infra`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentProviderBinding {
    pub provider: String,
    pub model: String,
    #[serde(default)]
    pub tiers: BTreeMap<String, String>,
    #[serde(default)]
    pub replace_builtin_picker: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentProviderStore {
    #[serde(flatten)]
    pub agents: BTreeMap<String, AgentProviderBinding>,
}

#[derive(Debug, Clone)]
pub struct ProviderProjectionSource {
    pub provider_name: String,
    pub models: Vec<String>,
    pub model_windows: BTreeMap<String, u64>,
    pub proxy_addr: String,
    pub coffer_bin: String,
    pub opencode_token_file: Option<String>,
    pub opencode_token: Option<String>,
    pub last_models: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectionOutcome {
    pub agent_id: String,
    pub changed: bool,
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionFailure {
    Unsupported(String),
    Stale { path: String },
    Io(String),
    InvalidConfig { path: String, message: String },
}

impl std::fmt::Display for ProjectionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(agent) => {
                write!(f, "provider projection unsupported for agent '{agent}'")
            }
            Self::Stale { path } => write!(f, "config file changed concurrently: {path}"),
            Self::Io(msg) => write!(f, "config io error: {msg}"),
            Self::InvalidConfig { path, message } => {
                write!(f, "invalid host config {path}: {message}")
            }
        }
    }
}

/// Non-invasive projector trait shared by C2 provider binding and C3/C4 orchestration.
pub trait ProviderProjector {
    fn reconcile(
        &self,
        agent_id: &str,
        binding: &AgentProviderBinding,
        source: &ProviderProjectionSource,
    ) -> Result<ProjectionOutcome, ProjectionFailure>;

    fn remove(&self, agent_id: &str) -> Result<ProjectionOutcome, ProjectionFailure>;

    fn deproject_all(&self) -> Result<Vec<ProjectionOutcome>, ProjectionFailure>;
}
