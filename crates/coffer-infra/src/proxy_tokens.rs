//! Per-agent local proxy bearer tokens (`local/proxy-tokens.json`, `0600`) and
//! runtime proxy state (`local/proxy.json`) with zero upstream key material.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rand::RngCore;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TokenFile {
    #[serde(default)]
    tokens: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProxyRuntimeState {
    #[serde(default)]
    pub pid: u32,
    #[serde(default)]
    pub bound_addr: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub degraded_reason: Option<String>,
}

fn tokens_path(local_dir: &Path) -> PathBuf {
    local_dir.join("proxy-tokens.json")
}

pub fn load_agent_tokens(local_dir: &Path) -> BTreeMap<String, String> {
    fs::read_to_string(tokens_path(local_dir))
        .ok()
        .and_then(|raw| serde_json::from_str::<TokenFile>(&raw).ok())
        .map(|f| f.tokens)
        .unwrap_or_default()
}

fn save_agent_tokens(local_dir: &Path, tokens: &BTreeMap<String, String>) -> io::Result<()> {
    fs::create_dir_all(local_dir)?;
    let encoded = serde_json::to_vec_pretty(&TokenFile {
        tokens: tokens.clone(),
    })
    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let path = tokens_path(local_dir);
    write_private_atomic_file(&path, &encoded)
}

/// Rotate every stored agent proxy token, seeding the three projectable agents if none exist.
pub fn rotate_agent_tokens(local_dir: &Path) -> io::Result<BTreeMap<String, String>> {
    let mut tokens = load_agent_tokens(local_dir);
    if tokens.is_empty() {
        for agent in ["claude", "codex", "opencode"] {
            tokens.insert(agent.to_owned(), random_token_hex());
        }
    } else {
        for value in tokens.values_mut() {
            *value = random_token_hex();
        }
    }
    save_agent_tokens(local_dir, &tokens)?;
    Ok(tokens)
}

/// Return the existing agent token or mint a fresh random 32-byte hex token.
pub fn ensure_agent_token(local_dir: &Path, agent_id: &str) -> io::Result<String> {
    let mut tokens = load_agent_tokens(local_dir);
    if let Some(existing) = tokens.get(agent_id)
        && !existing.is_empty()
    {
        return Ok(existing.clone());
    }
    let token = random_token_hex();
    tokens.insert(agent_id.to_owned(), token.clone());
    save_agent_tokens(local_dir, &tokens)?;
    Ok(token)
}

#[must_use]
pub fn random_token_hex() -> String {
    let mut bytes = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let mut out = String::with_capacity(48);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn write_proxy_state(local_dir: &Path, state: &ProxyRuntimeState) -> io::Result<()> {
    fs::create_dir_all(local_dir)?;
    let encoded = serde_json::to_vec_pretty(state)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let path = local_dir.join("proxy.json");
    write_private_atomic_file(&path, &encoded)
}

pub fn clear_proxy_state(local_dir: &Path) {
    let _ = fs::remove_file(local_dir.join("proxy.json"));
}

pub fn load_proxy_port_override() -> Option<u16> {
    std::env::var("COFFER_PROXY_PORT")
        .ok()
        .and_then(|v| v.trim().parse::<u16>().ok())
}

/// Default listen address: `COFFER_PROXY_PORT`/`0` -> dynamic port (tests),
/// else `127.0.0.1:38471` release / `127.0.0.1:38472` debug.
#[must_use]
pub fn default_listen_addr() -> String {
    if let Some(port) = load_proxy_port_override() {
        return format!("127.0.0.1:{port}");
    }
    if cfg!(debug_assertions) {
        "127.0.0.1:38472".to_owned()
    } else {
        "127.0.0.1:38471".to_owned()
    }
}

/// Atomically write a `0600` private file via `create_new` + random temp rename.
pub fn write_private_atomic_file(path: &Path, content: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let tmp = path.with_file_name(format!("{file_name}.{}.tmp", random_token_hex()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    if let Err(err) = file.write_all(content) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    drop(file);
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensures_stable_agent_tokens() {
        let dir = std::env::temp_dir().join(format!("coffer-tok-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let a = ensure_agent_token(&dir, "claude").unwrap();
        let b = ensure_agent_token(&dir, "claude").unwrap();
        assert_eq!(a, b);
        assert_eq!(a.len(), 48);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join("proxy-tokens.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
