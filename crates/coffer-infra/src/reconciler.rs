//! Declarative agent manifest + non-invasive skill symlinker + `coffer-guide` generator
//! for Claude Code, Codex, and Gemini.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use coffer_ipc::{AgentStatusItem, AgentSyncResponse, KnowledgeDocItem};

#[derive(Debug, Clone, Copy)]
pub struct AgentManifest {
    pub id: &'static str,
    pub display_name: &'static str,
    pub root_rel: &'static str,
    pub skills_rel: &'static str,
}

/// First-class declarative manifest table (zero ad-hoc branching across the codebase).
pub const AGENT_MANIFESTS: &[AgentManifest] = &[
    AgentManifest {
        id: "claude",
        display_name: "Claude Code",
        root_rel: ".claude",
        skills_rel: ".claude/skills",
    },
    AgentManifest {
        id: "codex",
        display_name: "Codex",
        root_rel: ".codex",
        skills_rel: ".codex/skills",
    },
    AgentManifest {
        id: "gemini",
        display_name: "Gemini",
        root_rel: ".gemini",
        skills_rel: ".gemini/skills",
    },
];

/// List skill directory names under `vault/skills/`.
pub fn list_skills(skills_dir: &Path) -> io::Result<Vec<String>> {
    if !skills_dir.exists() {
        return Ok(Vec::new());
    }
    let mut skills = Vec::new();
    for entry in fs::read_dir(skills_dir)? {
        let entry = entry?;
        if entry.path().is_dir()
            && let Some(name) = entry.file_name().to_str()
            && !name.starts_with('.')
        {
            skills.push(name.to_owned());
        }
    }
    skills.sort();
    Ok(skills)
}

/// List pure Markdown docs under `vault/knowledge/` (extracting the first `# Heading` or filename).
pub fn list_knowledge_docs(knowledge_dir: &Path) -> io::Result<Vec<KnowledgeDocItem>> {
    if !knowledge_dir.exists() {
        return Ok(Vec::new());
    }
    let mut docs = Vec::new();
    collect_markdown_recursive(knowledge_dir, knowledge_dir, &mut docs)?;
    docs.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(docs)
}

fn collect_markdown_recursive(
    root: &Path,
    dir: &Path,
    out: &mut Vec<KnowledgeDocItem>,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_markdown_recursive(root, &path, out)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("md") {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            let title = extract_title(&path).unwrap_or_else(|| rel.clone());
            out.push(KnowledgeDocItem { path: rel, title });
        }
    }
    Ok(())
}

fn extract_title(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("# ") {
            let clean = heading.trim();
            if !clean.is_empty() {
                return Some(clean.to_owned());
            }
        }
    }
    None
}

/// Generate `~/.coffer/vault/skills/coffer-guide/SKILL.md` with CLI-first tool instructions
/// and a compact Pull-not-Push table of contents for `vault/knowledge/*.md`.
pub fn write_coffer_guide(skills_dir: &Path, knowledge_dir: &Path) -> io::Result<usize> {
    let docs = list_knowledge_docs(knowledge_dir)?;
    let guide_dir = skills_dir.join("coffer-guide");
    fs::create_dir_all(&guide_dir)?;

    let mut content = String::from(
        "---\nname: coffer-guide\ndescription: Discover and invoke Coffer tools and local Markdown knowledge on demand.\n---\n\n\
         # Coffer Guide\n\n\
         Use the `coffer` CLI on demand instead of loading unused schemas:\n\
         - Search tools (returns top 3 + compact schemas): `coffer tool search \"<query>\" --json`\n\
         - Invoke a tool: `printf '%s' '{\"key\":\"VALUE\"}' | coffer tool call <group:tool> --stdin --json`\n\
         - Preview without sending: `coffer tool call <group:tool> --args '{...}' --dry-run`\n\
         - Diagnostics: `coffer doctor --json`\n\n\
         Write safety: check `request_state` (`not_sent` | `sent_unknown` | `completed`). Never auto-retry writes.\n",
    );

    if !docs.is_empty() {
        content.push_str("\n## Local Knowledge (`~/.coffer/vault/knowledge/`)\n");
        for doc in &docs {
            content.push_str(&format!("- `{}` — {}\n", doc.path, doc.title));
        }
    }

    fs::write(guide_dir.join("SKILL.md"), content)?;
    Ok(docs.len())
}

#[derive(Debug, Clone)]
pub struct AgentInspection {
    pub agents: Vec<AgentStatusItem>,
    pub skill_agents: std::collections::BTreeMap<String, Vec<String>>,
}

/// Read-only inspection of installed agents and which vault skills are currently synced.
pub fn inspect_agents(user_home: &Path, skills_dir: &Path) -> io::Result<AgentInspection> {
    let skills = list_skills(skills_dir)?;
    let mut agents = Vec::with_capacity(AGENT_MANIFESTS.len());
    let mut skill_agents: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    for skill in &skills {
        skill_agents.insert(skill.clone(), Vec::new());
    }

    for manifest in AGENT_MANIFESTS {
        let agent_root = user_home.join(manifest.root_rel);
        let target_skills_dir = user_home.join(manifest.skills_rel);
        let installed = agent_root.exists();
        let mut synced = 0;

        if installed {
            for skill in &skills {
                let dst = target_skills_dir.join(skill);
                if dst.exists() || fs::symlink_metadata(&dst).is_ok() {
                    synced += 1;
                    if let Some(list) = skill_agents.get_mut(skill) {
                        list.push(manifest.id.to_owned());
                    }
                }
            }
        }

        agents.push(AgentStatusItem {
            id: manifest.id.to_owned(),
            display_name: manifest.display_name.to_owned(),
            skills_dir: target_skills_dir.display().to_string(),
            installed,
            synced_skills: synced,
        });
    }

    Ok(AgentInspection {
        agents,
        skill_agents,
    })
}

/// Non-invasively symlink every skill under `skills_dir` into each installed agent's skills dir.
pub fn reconcile_agents(
    user_home: &Path,
    skills_dir: &Path,
    knowledge_dir: &Path,
) -> io::Result<AgentSyncResponse> {
    let knowledge_docs = write_coffer_guide(skills_dir, knowledge_dir)?;
    let skills = list_skills(skills_dir)?;
    let mut agents = Vec::with_capacity(AGENT_MANIFESTS.len());

    for manifest in AGENT_MANIFESTS {
        let agent_root = user_home.join(manifest.root_rel);
        let target_skills_dir = user_home.join(manifest.skills_rel);
        let installed = agent_root.exists();
        let mut synced = 0;

        if installed {
            fs::create_dir_all(&target_skills_dir)?;
            for skill in &skills {
                let src = skills_dir.join(skill);
                let dst = target_skills_dir.join(skill);
                if ensure_symlink(&src, &dst).is_ok() {
                    synced += 1;
                }
            }
        }

        agents.push(AgentStatusItem {
            id: manifest.id.to_owned(),
            display_name: manifest.display_name.to_owned(),
            skills_dir: target_skills_dir.display().to_string(),
            installed,
            synced_skills: synced,
        });
    }

    Ok(AgentSyncResponse {
        agents,
        knowledge_docs,
        guide_updated: true,
    })
}

fn ensure_symlink(src: &Path, dst: &Path) -> io::Result<()> {
    if let Ok(existing) = fs::read_link(dst) {
        if existing == src {
            return Ok(());
        }
        fs::remove_file(dst)?;
    } else if dst.exists() {
        // Non-invasive rule: never overwrite a user's real hand-authored skill directory.
        return Ok(());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(src, dst)?;
    }
    #[cfg(not(unix))]
    {
        let _ = (src, dst);
    }
    Ok(())
}

/// Resolve the OS user home directory for agent skill discovery.
#[must_use]
pub fn user_home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconciler_generates_guide_and_symlinks_only_installed_agents() {
        let base = std::env::temp_dir().join(format!("coffer-rec-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let user_home = base.join("home");
        let skills_dir = base.join("vault/skills");
        let kb_dir = base.join("vault/knowledge");
        fs::create_dir_all(user_home.join(".claude")).unwrap();
        fs::create_dir_all(user_home.join(".gemini")).unwrap();
        fs::create_dir_all(&skills_dir).unwrap();
        fs::create_dir_all(&kb_dir).unwrap();
        fs::write(kb_dir.join("deploy.md"), "# Production Deploy Checklist\n").unwrap();

        let res = reconcile_agents(&user_home, &skills_dir, &kb_dir).unwrap();
        assert_eq!(res.knowledge_docs, 1);
        assert!(res.guide_updated);
        assert!(user_home.join(".claude/skills/coffer-guide").is_symlink());
        assert!(user_home.join(".gemini/skills/coffer-guide").is_symlink());
        assert!(!user_home.join(".codex/skills").exists());

        let guide = fs::read_to_string(skills_dir.join("coffer-guide/SKILL.md")).unwrap();
        assert!(guide.contains("Production Deploy Checklist"));

        let _ = fs::remove_dir_all(&base);
    }
}
