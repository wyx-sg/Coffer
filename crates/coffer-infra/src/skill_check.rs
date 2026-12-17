//! `requires.commands|secrets|tools` dependency checks without executing commands
//! or decrypting secrets.

use std::collections::BTreeSet;
use std::path::Path;

use coffer_domain::skill_frontmatter::{SkillFrontmatter, parse_skill_frontmatter};
use coffer_ipc::{RequirementCheck, SkillCheckItem, SkillCheckResponse, SkillRequiresSummary};

use crate::http_tools::load_http_groups;
use crate::mcp_config::load_mcp_servers;
use crate::paths::CofferPaths;

fn find_on_path(command: &str) -> Option<String> {
    if command.contains('/') {
        let path = Path::new(command);
        return is_executable_file(path).then(|| path.display().to_string());
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(command);
        if is_executable_file(&candidate) {
            return Some(candidate.display().to_string());
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn available_tools(paths: &CofferPaths) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    if let Ok(servers) = load_mcp_servers(&paths.vault_dir()) {
        for server in servers {
            names.insert(server.name);
        }
    }
    if let Ok(groups) = load_http_groups(&paths.http_tools_dir()) {
        for group in groups {
            names.insert(group.group.name);
        }
    }
    names
}

/// Check dependencies for all vault skills (or a single named skill).
pub fn check_skill_requirements(paths: &CofferPaths, filter: Option<&str>) -> SkillCheckResponse {
    let skills_dir = paths.skills_dir();
    let tools_available = available_tools(paths);
    let mut items = Vec::new();
    let mut missing_commands = BTreeSet::new();
    let mut missing_secrets = BTreeSet::new();
    let mut missing_tools = BTreeSet::new();
    let mut all_warnings = Vec::new();

    let mut skill_names = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&skills_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false)
                && !name.starts_with('.')
                && filter.is_none_or(|f| f == name)
            {
                skill_names.push(name);
            }
        }
    }
    skill_names.sort();

    for name in skill_names {
        let file = skills_dir.join(&name).join("SKILL.md");
        let parsed = std::fs::read_to_string(&file)
            .map_err(|e| e.to_string())
            .and_then(|content| parse_skill_frontmatter(&content).map_err(|e| e.to_string()));
        match parsed {
            Ok(front) => {
                items.push(check_one(paths, &name, &front, &tools_available));
            }
            Err(err) => {
                items.push(SkillCheckItem {
                    name: name.clone(),
                    valid: false,
                    description: String::new(),
                    requires: SkillRequiresSummary::default(),
                    commands: Vec::new(),
                    secrets: Vec::new(),
                    tools: Vec::new(),
                    warnings: vec![err.clone()],
                });
                all_warnings.push(format!("{name}: {err}"));
            }
        }
    }

    for item in &items {
        for check in &item.commands {
            if !check.found {
                missing_commands.insert(check.key.clone());
            }
        }
        for check in &item.secrets {
            if !check.found {
                missing_secrets.insert(check.key.clone());
            }
        }
        for check in &item.tools {
            if !check.found {
                missing_tools.insert(check.key.clone());
            }
        }
        for warning in &item.warnings {
            all_warnings.push(format!("{}: {warning}", item.name));
        }
    }
    SkillCheckResponse {
        skills: items,
        missing_commands: missing_commands.into_iter().collect(),
        missing_secrets: missing_secrets.into_iter().collect(),
        missing_tools: missing_tools.into_iter().collect(),
        warnings: all_warnings,
    }
}

fn check_one(
    paths: &CofferPaths,
    name: &str,
    front: &SkillFrontmatter,
    tools_available: &BTreeSet<String>,
) -> SkillCheckItem {
    let commands: Vec<RequirementCheck> = front
        .requires
        .commands
        .iter()
        .map(|req| {
            let found = find_on_path(&req.command);
            RequirementCheck {
                key: req.command.clone(),
                found: found.is_some(),
                detail: found,
            }
        })
        .collect();
    let secrets: Vec<RequirementCheck> = front
        .requires
        .secrets
        .iter()
        .map(|secret| {
            let present = paths.secrets_dir().join(format!("{secret}.enc")).is_file();
            RequirementCheck {
                key: secret.clone(),
                found: present,
                detail: present.then(|| "present".to_owned()),
            }
        })
        .collect();
    let tools: Vec<RequirementCheck> = front
        .requires
        .tools
        .iter()
        .map(|tool| {
            let found = tools_available.contains(tool);
            RequirementCheck {
                key: tool.clone(),
                found,
                detail: found.then(|| "configured".to_owned()),
            }
        })
        .collect();
    SkillCheckItem {
        name: name.to_owned(),
        valid: true,
        description: front.description.clone(),
        requires: SkillRequiresSummary {
            commands: front
                .requires
                .commands
                .iter()
                .map(|c| c.command.clone())
                .collect(),
            secrets: front.requires.secrets.clone(),
            tools: front.requires.tools.clone(),
        },
        commands,
        secrets,
        tools,
        warnings: front.warnings.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_commands_secrets_and_tools_without_leaking_values() {
        let base = std::env::temp_dir().join(format!("coffer-scheck-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let paths = CofferPaths::new(base.clone());
        let skill_dir = paths.skills_dir().join("demo");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: demo\ndescription: demo\nrequires:\n  commands: [sh, definitely-not-a-command-xyz]\n  secrets: [present-secret, missing-secret]\n  tools: [some-server]\n---\n",
        )
        .unwrap();
        std::fs::create_dir_all(paths.secrets_dir()).unwrap();
        std::fs::write(paths.secrets_dir().join("present-secret.enc"), "ciphertext").unwrap();
        let res = check_skill_requirements(&paths, Some("demo"));
        assert_eq!(res.skills.len(), 1);
        assert_eq!(res.missing_commands, vec!["definitely-not-a-command-xyz"]);
        assert_eq!(res.missing_secrets, vec!["missing-secret"]);
        assert_eq!(res.missing_tools, vec!["some-server"]);
        assert!(!format!("{res:?}").contains("plaintext-secret-value"));
        let _ = std::fs::remove_dir_all(&base);
    }
}
