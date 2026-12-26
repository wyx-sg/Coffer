//! Declarative `~/.axrel/vault/providers.toml` loader for Anthropic, OpenAI, and Gemini.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::Mutex;

use axrel_domain::SecretRef;
use serde::{Deserialize, Serialize};
use thiserror::Error;

static PROVIDERS_LOCK: Mutex<()> = Mutex::new(());

use crate::proxy::{ProviderAuthMode, ProviderRoute};
use crate::secret_store::{SecretStore, SecretStoreError};

#[derive(Debug, Error)]
pub enum ProviderConfigError {
    #[error("failed to parse providers.toml: {0}")]
    Parse(String),
    #[error("secret error: {0}")]
    Secret(#[from] SecretStoreError),
    #[error("invalid secret ref: {0}")]
    SecretRef(#[from] axrel_domain::SecretRefError),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("outbound provider URL blocked: {0}")]
    BlockedUrl(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Anthropic,
    Openai,
    Gemini,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderEntry {
    pub name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    pub secret: String,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default)]
    pub model_windows: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_insecure_http: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProvidersFile {
    #[serde(default)]
    pub provider: Vec<ProviderEntry>,
}

pub fn load_all_providers(vault_dir: &Path) -> Result<Vec<ProviderEntry>, ProviderConfigError> {
    let path = vault_dir.join("providers.toml");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path)?;
    let parsed: ProvidersFile =
        toml::from_str(&raw).map_err(|e| ProviderConfigError::Parse(e.to_string()))?;
    Ok(parsed.provider)
}

pub fn save_providers(
    vault_dir: &Path,
    providers: &[ProviderEntry],
) -> Result<(), ProviderConfigError> {
    let _guard = PROVIDERS_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let doc = ProvidersFile {
        provider: providers.to_vec(),
    };
    let rendered =
        toml::to_string_pretty(&doc).map_err(|e| ProviderConfigError::Parse(e.to_string()))?;
    crate::fs_atomic::write_0600_atomic(&vault_dir.join("providers.toml"), rendered.as_bytes())?;
    Ok(())
}

/// Atomically read-modify-write `vault/providers.toml` under `PROVIDERS_LOCK`.
pub fn update_providers<T, F>(vault_dir: &Path, mutate: F) -> Result<T, ProviderConfigError>
where
    F: FnOnce(&mut Vec<ProviderEntry>) -> Result<T, ProviderConfigError>,
{
    let _guard = PROVIDERS_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut providers = load_all_providers(vault_dir)?;
    let out = mutate(&mut providers)?;
    let doc = ProvidersFile {
        provider: providers,
    };
    let rendered =
        toml::to_string_pretty(&doc).map_err(|e| ProviderConfigError::Parse(e.to_string()))?;
    crate::fs_atomic::write_0600_atomic(&vault_dir.join("providers.toml"), rendered.as_bytes())?;
    Ok(out)
}

pub fn load_provider_routes(
    vault_dir: &Path,
    secrets: &SecretStore,
) -> Result<HashMap<String, ProviderRoute>, ProviderConfigError> {
    let entries = load_all_providers(vault_dir)?;
    let mut routes = HashMap::new();
    for entry in entries {
        if !entry.enabled.unwrap_or(true) {
            continue;
        }
        axrel_app::secret_policy::validate_outbound_url(
            &entry.base_url,
            true,
            entry.allow_insecure_http,
            None,
        )
        .map_err(|e| ProviderConfigError::BlockedUrl(e.to_string()))?;
        let secret_ref = SecretRef::parse(&entry.secret)?;
        let bytes = secrets.get(secret_ref.name())?;
        let api_key = zeroize::Zeroizing::new(String::from_utf8_lossy(&bytes).into_owned());
        let auth_mode = match entry.kind {
            ProviderKind::Anthropic => ProviderAuthMode::AnthropicApiKey,
            ProviderKind::Openai => ProviderAuthMode::OpenAiBearer,
            ProviderKind::Gemini => ProviderAuthMode::GeminiApiKey,
        };
        routes.insert(
            entry.name.clone(),
            ProviderRoute {
                name: entry.name,
                upstream_base: entry.base_url,
                api_key,
                auth_mode,
            },
        );
    }
    Ok(routes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_provider_routes_and_resolves_encrypted_keys() {
        let dir = std::env::temp_dir().join(format!("axrel-prov-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let store =
            SecretStore::new(dir.join("secrets"), b"provider-test-key-32-bytes-long!").unwrap();
        store.set("anthropic-key", b"sk-ant-real").unwrap();
        fs::write(
            dir.join("providers.toml"),
            r#"
[[provider]]
name = "anthropic"
kind = "anthropic"
base_url = "https://api.anthropic.com"
secret = "secret://anthropic-key"
"#,
        )
        .unwrap();

        let routes = load_provider_routes(&dir, &store).unwrap();
        assert_eq!(
            routes.get("anthropic").unwrap().api_key.as_str(),
            "sk-ant-real"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
