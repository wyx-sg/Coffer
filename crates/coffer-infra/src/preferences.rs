//! Machine-local desktop preferences (`local/preferences.toml`, 0600, never synced).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use coffer_ipc::PreferencesResponse;

use coffer_app::preferences::{DEFAULT_EDITOR, DEFAULT_TERMINAL};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
    #[serde(default = "default_editor")]
    pub editor: String,
    #[serde(default = "default_terminal")]
    pub terminal: String,
}

fn default_editor() -> String {
    DEFAULT_EDITOR.to_owned()
}

fn default_terminal() -> String {
    DEFAULT_TERMINAL.to_owned()
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            editor: default_editor(),
            terminal: default_terminal(),
        }
    }
}

impl From<Preferences> for PreferencesResponse {
    fn from(value: Preferences) -> Self {
        Self {
            editor: value.editor,
            terminal: value.terminal,
        }
    }
}

pub fn validate(prefs: Preferences) -> Result<Preferences, String> {
    let applied = coffer_app::preferences::apply_update(
        coffer_app::preferences::PreferencesValues {
            editor: prefs.editor.clone(),
            terminal: prefs.terminal.clone(),
        },
        &coffer_ipc::PreferencesUpdateRequest {
            editor: Some(prefs.editor),
            terminal: Some(prefs.terminal),
        },
    )?;
    Ok(Preferences {
        editor: applied.editor,
        terminal: applied.terminal,
    })
}

fn path(local_dir: &Path) -> PathBuf {
    local_dir.join("preferences.toml")
}

pub fn read_preferences(local_dir: &Path) -> Preferences {
    fs::read_to_string(path(local_dir))
        .ok()
        .and_then(|raw| toml::from_str::<Preferences>(&raw).ok())
        .and_then(|prefs| validate(prefs).ok())
        .unwrap_or_default()
}

pub fn write_preferences(local_dir: &Path, prefs: Preferences) -> Result<Preferences, String> {
    let prefs = validate(prefs)?;
    fs::create_dir_all(local_dir).map_err(|err| err.to_string())?;
    let text = toml::to_string_pretty(&prefs).map_err(|err| err.to_string())?;
    let target = path(local_dir);
    let temp = target.with_extension("toml.tmp");
    fs::write(&temp, text).map_err(|err| err.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&temp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&temp, &target).map_err(|err| err.to_string())?;
    Ok(prefs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_default_roundtrip_and_validate() {
        let dir = std::env::temp_dir().join(format!("coffer-prefs-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let defaults = read_preferences(&dir);
        assert_eq!(defaults.editor, "system");
        assert_eq!(defaults.terminal, "Terminal");
        let saved = write_preferences(
            &dir,
            Preferences {
                editor: " Zed ".to_owned(),
                terminal: "iTerm2".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(saved.editor, "Zed");
        let loaded = read_preferences(&dir);
        assert_eq!(loaded.editor, "Zed");
        assert_eq!(loaded.terminal, "iTerm2");
        assert!(
            write_preferences(
                &dir,
                Preferences {
                    editor: "bad\nvalue".to_owned(),
                    terminal: "Terminal".to_owned(),
                }
            )
            .is_err()
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
