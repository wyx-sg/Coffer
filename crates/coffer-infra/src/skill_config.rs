//! Skill metadata/enabled switches (`vault/skills.toml`), local host switches
//! (`local/agents.toml`) and vault skill listing helpers.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

use coffer_domain::skill_frontmatter::{SkillFrontmatter, is_valid_slug, parse_skill_frontmatter};
use coffer_ipc::{SkillRequiresSummary, SkillSummary};
use serde::{Deserialize, Serialize};
use thiserror::Error;

static SKILL_CONFIG_LOCK: Mutex<()> = Mutex::new(());
static AGENTS_CONFIG_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Error)]
pub enum SkillConfigError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid config: {0}")]
    Parse(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillConfigEntry {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub source_kind: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default, alias = "ref")]
    pub ref_name: Option<String>,
    #[serde(default)]
    pub subpath: Option<String>,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub original_path: Option<String>,
}

fn default_true() -> bool {
    true
}

impl SkillConfigEntry {
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            enabled: true,
            source_kind: None,
            source: None,
            url: None,
            ref_name: None,
            subpath: None,
            commit: None,
            original_path: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SkillsConfigFile {
    #[serde(default)]
    pub skill: Vec<SkillConfigEntry>,
}

pub fn load_skills_config(vault_dir: &Path) -> Result<SkillsConfigFile, SkillConfigError> {
    let path = vault_dir.join("skills.toml");
    if !path.exists() {
        return Ok(SkillsConfigFile::default());
    }
    let raw = fs::read_to_string(&path)?;
    toml::from_str(&raw).map_err(|e| SkillConfigError::Parse(e.to_string()))
}

pub fn save_skills_config(
    vault_dir: &Path,
    config: &SkillsConfigFile,
) -> Result<(), SkillConfigError> {
    let _guard = SKILL_CONFIG_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    save_skills_config_unlocked(vault_dir, config)
}

fn save_skills_config_unlocked(
    vault_dir: &Path,
    config: &SkillsConfigFile,
) -> Result<(), SkillConfigError> {
    let rendered =
        toml::to_string_pretty(config).map_err(|e| SkillConfigError::Parse(e.to_string()))?;
    crate::fs_atomic::write_0600_atomic(&vault_dir.join("skills.toml"), rendered.as_bytes())?;
    Ok(())
}

#[must_use]
pub fn skill_enabled_map(vault_dir: &Path) -> BTreeMap<String, bool> {
    load_skills_config(vault_dir)
        .map(|cfg| {
            cfg.skill
                .into_iter()
                .map(|entry| (entry.name, entry.enabled))
                .collect()
        })
        .unwrap_or_default()
}

#[must_use]
pub fn is_skill_enabled(vault_dir: &Path, name: &str) -> bool {
    skill_enabled_map(vault_dir)
        .get(name)
        .copied()
        .unwrap_or(true)
}

pub fn set_skill_enabled(
    vault_dir: &Path,
    name: &str,
    enabled: bool,
) -> Result<(), SkillConfigError> {
    let _guard = SKILL_CONFIG_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut cfg = load_skills_config(vault_dir)?;
    if let Some(entry) = cfg.skill.iter_mut().find(|e| e.name == name) {
        entry.enabled = enabled;
    } else {
        let mut entry = SkillConfigEntry::new(name);
        entry.enabled = enabled;
        cfg.skill.push(entry);
    }
    save_skills_config_unlocked(vault_dir, &cfg)
}

pub fn record_skill_entry(
    vault_dir: &Path,
    entry: SkillConfigEntry,
) -> Result<(), SkillConfigError> {
    let _guard = SKILL_CONFIG_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut cfg = load_skills_config(vault_dir)?;
    if let Some(existing) = cfg.skill.iter_mut().find(|e| e.name == entry.name) {
        *existing = entry;
    } else {
        cfg.skill.push(entry);
    }
    save_skills_config_unlocked(vault_dir, &cfg)
}

pub fn parse_skill_dir(dir: &Path) -> Result<SkillFrontmatter, String> {
    let content =
        fs::read_to_string(dir.join("SKILL.md")).map_err(|e| format!("missing SKILL.md: {e}"))?;
    parse_skill_frontmatter(&content).map_err(|e| e.to_string())
}

#[must_use]
pub fn requires_summary(front: &SkillFrontmatter) -> SkillRequiresSummary {
    SkillRequiresSummary {
        commands: front
            .requires
            .commands
            .iter()
            .map(|c| c.command.clone())
            .collect(),
        secrets: front.requires.secrets.clone(),
        tools: front.requires.tools.clone(),
    }
}

/// List vault skills with metadata and enabled flags.
pub fn list_vault_skills(vault_dir: &Path) -> Result<Vec<SkillSummary>, SkillConfigError> {
    let skills_dir = vault_dir.join("skills");
    let enabled_map = skill_enabled_map(vault_dir);
    let mut out = Vec::new();
    if skills_dir.exists() {
        for entry in fs::read_dir(&skills_dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy().into_owned();
            if dir_name.starts_with('.') {
                continue;
            }
            let dir = entry.path();
            let enabled = enabled_map.get(&dir_name).copied().unwrap_or(true);
            match parse_skill_dir(&dir) {
                Ok(front) => {
                    let requires = requires_summary(&front);
                    out.push(SkillSummary {
                        name: dir_name,
                        description: front.description,
                        enabled,
                        layer: front.layer,
                        phase: front.phase,
                        requires,
                        valid: true,
                        warnings: front.warnings,
                    });
                }
                Err(reason) => out.push(SkillSummary {
                    name: dir_name,
                    description: String::new(),
                    enabled,
                    layer: None,
                    phase: None,
                    requires: SkillRequiresSummary::default(),
                    valid: false,
                    warnings: vec![reason],
                }),
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Slugs of vault skills that are enabled (and not hidden temp dirs).
#[must_use]
pub fn enabled_skill_names(vault_dir: &Path) -> Vec<String> {
    let skills_dir = vault_dir.join("skills");
    let map = skill_enabled_map(vault_dir);
    let mut names = Vec::new();
    if let Ok(entries) = fs::read_dir(&skills_dir) {
        for entry in entries.flatten() {
            if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || !is_valid_slug(&name) {
                continue;
            }
            if map.get(&name).copied().unwrap_or(true) {
                names.push(name);
            }
        }
    }
    names.sort();
    names
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct AgentsConfigFile {
    #[serde(default)]
    agent: Vec<AgentToggleEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AgentToggleEntry {
    id: String,
    #[serde(default = "default_true")]
    enabled: bool,
}

#[must_use]
pub fn is_agent_enabled(local_dir: &Path, id: &str) -> bool {
    let path = local_dir.join("agents.toml");
    let Ok(raw) = fs::read_to_string(path) else {
        return true;
    };
    let Ok(cfg) = toml::from_str::<AgentsConfigFile>(&raw) else {
        return true;
    };
    cfg.agent
        .iter()
        .find(|a| a.id == id)
        .map(|a| a.enabled)
        .unwrap_or(true)
}

pub fn set_agent_enabled(
    local_dir: &Path,
    id: &str,
    enabled: bool,
) -> Result<(), SkillConfigError> {
    let _guard = AGENTS_CONFIG_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let path = local_dir.join("agents.toml");
    let mut cfg = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| toml::from_str::<AgentsConfigFile>(&raw).ok())
        .unwrap_or_default();
    if let Some(existing) = cfg.agent.iter_mut().find(|a| a.id == id) {
        existing.enabled = enabled;
    } else {
        cfg.agent.push(AgentToggleEntry {
            id: id.to_owned(),
            enabled,
        });
    }
    let rendered =
        toml::to_string_pretty(&cfg).map_err(|e| SkillConfigError::Parse(e.to_string()))?;
    crate::fs_atomic::write_0600_atomic(&path, rendered.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_skills_and_persists_toggles_and_metadata() {
        let base = std::env::temp_dir().join(format!("coffer-scfg-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let skill_dir = base.join("skills").join("demo");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: demo\ndescription: Demo skill\nrequires:\n  commands: [git]\n---\n",
        )
        .unwrap();
        let list = list_vault_skills(&base).unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].enabled && list[0].valid);
        set_skill_enabled(&base, "demo", false).unwrap();
        assert!(!is_skill_enabled(&base, "demo"));
        assert!(enabled_skill_names(&base).is_empty());
        record_skill_entry(
            &base,
            SkillConfigEntry {
                name: "demo".to_owned(),
                enabled: true,
                source_kind: Some("local".to_owned()),
                source: Some("/tmp/x".to_owned()),
                ..SkillConfigEntry::new("demo")
            },
        )
        .unwrap();
        assert!(enabled_skill_names(&base) == vec!["demo"]);
        set_agent_enabled(&base, "claude", false).unwrap();
        assert!(!is_agent_enabled(&base, "claude"));
        assert!(is_agent_enabled(&base, "codex"));
        let _ = fs::remove_dir_all(&base);
    }
}
