//! Atomic host config file IO with SHA-256 fingerprints, backup-before-modify,
//! concurrency conflict detection and multi-file rollback (`Priors`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn content_fingerprint(content: &str) -> String {
    let digest = Sha256::digest(content.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[derive(Debug, Clone)]
pub struct ConfigSnapshot {
    pub path: PathBuf,
    pub content: String,
    pub fingerprint: String,
    pub existed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigIoError {
    Stale { path: String },
    Io(String),
}

impl std::fmt::Display for ConfigIoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Stale { path } => write!(f, "config file changed concurrently: {path}"),
            Self::Io(message) => write!(f, "config io error: {message}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConfigFileStore {
    backup_dir: PathBuf,
}

#[derive(Debug, Clone)]
struct PriorEntry {
    path: PathBuf,
    existed: bool,
    content: String,
}

/// Records original file contents so a multi-file projection can roll back mid-way.
#[derive(Debug, Default)]
pub struct Priors {
    entries: Vec<PriorEntry>,
}

impl ConfigFileStore {
    #[must_use]
    pub fn new(backup_dir: PathBuf) -> Self {
        Self { backup_dir }
    }

    pub fn read(&self, path: &Path) -> Result<ConfigSnapshot, ConfigIoError> {
        match fs::read_to_string(path) {
            Ok(content) => Ok(ConfigSnapshot {
                path: path.to_path_buf(),
                fingerprint: content_fingerprint(&content),
                content,
                existed: true,
            }),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(ConfigSnapshot {
                path: path.to_path_buf(),
                fingerprint: content_fingerprint(""),
                content: String::new(),
                existed: false,
            }),
            Err(err) => Err(ConfigIoError::Io(err.to_string())),
        }
    }

    /// Atomically write `new_content` if it differs. `expected_fingerprint` must match
    /// the current content to detect concurrent user edits.
    pub fn write_if_changed(
        &self,
        snapshot: &ConfigSnapshot,
        new_content: &str,
        priors: &mut Priors,
    ) -> Result<bool, ConfigIoError> {
        if new_content == snapshot.content {
            return Ok(false);
        }
        let current = self.read(&snapshot.path)?;
        if current.fingerprint != snapshot.fingerprint {
            return Err(ConfigIoError::Stale {
                path: snapshot.path.display().to_string(),
            });
        }
        if snapshot.existed {
            let _ = self.backup(snapshot);
        }
        priors.entries.push(PriorEntry {
            path: snapshot.path.clone(),
            existed: snapshot.existed,
            content: snapshot.content.clone(),
        });
        self.atomic_write(&snapshot.path, new_content)?;
        Ok(true)
    }

    pub fn delete_if_exists(
        &self,
        snapshot: &ConfigSnapshot,
        priors: &mut Priors,
    ) -> Result<bool, ConfigIoError> {
        if !snapshot.existed {
            return Ok(false);
        }
        let current = self.read(&snapshot.path)?;
        if current.fingerprint != snapshot.fingerprint {
            return Err(ConfigIoError::Stale {
                path: snapshot.path.display().to_string(),
            });
        }
        let _ = self.backup(snapshot);
        priors.entries.push(PriorEntry {
            path: snapshot.path.clone(),
            existed: true,
            content: snapshot.content.clone(),
        });
        fs::remove_file(&snapshot.path).map_err(|e| ConfigIoError::Io(e.to_string()))?;
        Ok(true)
    }

    fn backup(&self, snapshot: &ConfigSnapshot) -> Result<(), ConfigIoError> {
        if !self.backup_dir.exists() {
            fs::create_dir_all(&self.backup_dir).map_err(|e| ConfigIoError::Io(e.to_string()))?;
        }
        let name = snapshot
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config");
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let target = self
            .backup_dir
            .join(format!("{name}.{}.{seq}.bak", std::process::id()));
        fs::write(&target, &snapshot.content).map_err(|e| ConfigIoError::Io(e.to_string()))?;
        set_mode_0600(&target);
        Ok(())
    }

    fn atomic_write(&self, path: &Path, content: &str) -> Result<(), ConfigIoError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| ConfigIoError::Io(e.to_string()))?;
        }
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config");
        let tmp = path.with_file_name(format!(
            ".{file_name}.coffer-tmp-{}-{seq}",
            std::process::id()
        ));
        fs::write(&tmp, content).map_err(|e| ConfigIoError::Io(e.to_string()))?;
        set_mode_0600(&tmp);
        fs::rename(&tmp, path).map_err(|e| ConfigIoError::Io(e.to_string()))?;
        Ok(())
    }
}

/// Best-effort rollback of every prior write if a later step fails.
pub fn rollback_priors(store: &ConfigFileStore, priors: &Priors) {
    for entry in priors.entries.iter().rev() {
        if entry.existed {
            let snapshot = ConfigSnapshot {
                path: entry.path.clone(),
                content: entry.content.clone(),
                fingerprint: content_fingerprint(&entry.content),
                existed: true,
            };
            let _ = store.atomic_write(&entry.path, &snapshot.content);
        } else {
            let _ = fs::remove_file(&entry.path);
        }
    }
}

fn set_mode_0600(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_detects_stale_and_does_not_touch_unchanged() {
        let dir = std::env::temp_dir().join(format!("coffer-cio-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("settings.json");
        let store = ConfigFileStore::new(dir.join("backups"));
        let snap = store.read(&path).unwrap();
        assert!(!snap.existed);
        let mut priors = Priors::default();
        assert!(
            store
                .write_if_changed(&snap, "{\"a\":1}\n", &mut priors)
                .unwrap()
        );
        let snap_after = store.read(&path).unwrap();
        assert!(
            !store
                .write_if_changed(&snap_after, "{\"a\":1}\n", &mut priors)
                .unwrap()
        );
        let snap2 = store.read(&path).unwrap();
        // Simulate concurrent user edit.
        fs::write(&path, "{\"user\":true}\n").unwrap();
        assert!(matches!(
            store.write_if_changed(&snap2, "{}\n", &mut priors),
            Err(ConfigIoError::Stale { .. })
        ));
        // Rollback restores original (missing) state.
        rollback_priors(&store, &priors);
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
