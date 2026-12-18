//! `requires.commands|secrets|tools` dependency checks without executing commands
//! or decrypting secrets.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use coffer_app::skill_governance::{
    SkillRequirementProbe, evaluate_skill_requirements, summarize_skill_checks,
};
use coffer_domain::skill_frontmatter::parse_skill_frontmatter;
use coffer_ipc::{SkillCheckItem, SkillCheckResponse, SkillRequiresSummary};

use crate::http_tools::load_http_groups;
use crate::mcp_config::load_mcp_servers;
use crate::paths::CofferPaths;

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

struct LocalProbe {
    path_var: Option<OsString>,
    secrets_dir: PathBuf,
    tools: BTreeSet<String>,
}

impl SkillRequirementProbe for LocalProbe {
    fn find_command(&mut self, command: &str) -> Option<String> {
        if command.contains('/') {
            let path = Path::new(command);
            return is_executable_file(path).then(|| path.display().to_string());
        }
        let path_var = self.path_var.as_ref()?;
        for dir in std::env::split_paths(path_var) {
            let candidate = dir.join(command);
            if is_executable_file(&candidate) {
                return Some(candidate.display().to_string());
            }
        }
        None
    }

    fn secret_present(&mut self, secret: &str) -> bool {
        self.secrets_dir.join(format!("{secret}.enc")).is_file()
    }

    fn tool_available(&mut self, tool: &str) -> bool {
        self.tools.contains(tool)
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
    let mut probe = LocalProbe {
        path_var: std::env::var_os("PATH"),
        secrets_dir: paths.secrets_dir(),
        tools: available_tools(paths),
    };
    let mut items: Vec<SkillCheckItem> = Vec::new();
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
                items.push(evaluate_skill_requirements(&name, &front, &mut probe));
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
                    warnings: vec![err],
                });
            }
        }
    }
    summarize_skill_checks(items)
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
