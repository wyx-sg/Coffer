//! `SKILL.md` YAML frontmatter parsing, `requires:` checks metadata and slug validation.

use std::collections::BTreeMap;

use thiserror::Error;

use crate::mini_yaml::{YamlValue, parse_yaml, split_frontmatter};

pub const RESERVED_SKILL_GUIDE: &str = "coffer-guide";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SkillParseError {
    #[error("SKILL.md is missing YAML frontmatter")]
    MissingFrontmatter,
    #[error("malformed YAML frontmatter: {0}")]
    Malformed(String),
    #[error("missing or invalid skill name")]
    InvalidName,
    #[error("skill description must not be empty")]
    EmptyDescription,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillCommandRequirement {
    pub command: String,
    pub title: Option<String>,
    pub why: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillRequires {
    pub declared: bool,
    pub commands: Vec<SkillCommandRequirement>,
    pub secrets: Vec<String>,
    pub tools: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillFrontmatter {
    pub name: String,
    pub description: String,
    pub requires: SkillRequires,
    pub metadata: BTreeMap<String, YamlValue>,
    pub layer: Option<String>,
    pub phase: Option<String>,
    pub warnings: Vec<String>,
}

/// Valid slug: `^[a-z0-9][a-z0-9_-]{0,63}$`.
#[must_use]
pub fn is_valid_slug(raw: &str) -> bool {
    let chars: Vec<char> = raw.chars().collect();
    if chars.is_empty() || chars.len() > 64 {
        return false;
    }
    let Some(first) = chars.first() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    chars
        .iter()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
}

pub fn parse_skill_frontmatter(content: &str) -> Result<SkillFrontmatter, SkillParseError> {
    let Some((front, _body)) = split_frontmatter(content).map_err(SkillParseError::Malformed)?
    else {
        return Err(SkillParseError::MissingFrontmatter);
    };
    let root = parse_yaml(front).map_err(SkillParseError::Malformed)?;
    let name = root
        .get("name")
        .and_then(YamlValue::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_owned();
    if !is_valid_slug(&name) {
        return Err(SkillParseError::InvalidName);
    }
    let description = root
        .get("description")
        .and_then(YamlValue::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_owned();
    if description.is_empty() {
        return Err(SkillParseError::EmptyDescription);
    }
    let mut warnings = Vec::new();
    let requires = root
        .get("requires")
        .map(|value| parse_requires(value, &mut warnings))
        .unwrap_or_default();
    warnings.extend(requires.warnings.clone());
    let metadata = root
        .get("metadata")
        .and_then(YamlValue::as_map)
        .cloned()
        .unwrap_or_default();
    let layer = metadata
        .get("layer")
        .and_then(YamlValue::as_str)
        .map(str::to_owned);
    let phase = metadata
        .get("phase")
        .and_then(YamlValue::as_str)
        .map(str::to_owned);
    if let Some(map) = root.as_map() {
        let known = ["name", "description", "requires", "metadata"];
        for key in map.keys() {
            if !known.contains(&key.as_str()) {
                warnings.push(format!("unknown frontmatter key: {key}"));
            }
        }
    }
    Ok(SkillFrontmatter {
        name,
        description,
        requires,
        metadata,
        layer,
        phase,
        warnings,
    })
}

fn parse_requires(value: &YamlValue, warnings: &mut Vec<String>) -> SkillRequires {
    let mut req = SkillRequires {
        declared: true,
        ..Default::default()
    };
    match value {
        YamlValue::List(items) => {
            // v1 shorthand: list of commands or command objects.
            for item in items {
                if let Some(cmd) = parse_command_item(item) {
                    req.commands.push(cmd);
                } else {
                    warnings.push(format!("ignored requires item: {item:?}"));
                }
            }
        }
        YamlValue::Map(map) => {
            for (key, item) in map {
                match key.as_str() {
                    "commands" => {
                        if let Some(list) = item.as_list() {
                            for entry in list {
                                if let Some(cmd) = parse_command_item(entry) {
                                    req.commands.push(cmd);
                                } else if let Some(s) = entry.as_str() {
                                    req.commands.push(SkillCommandRequirement {
                                        command: s.to_owned(),
                                        title: None,
                                        why: None,
                                    });
                                }
                            }
                        } else if let Some(s) = item.as_str() {
                            req.commands.push(SkillCommandRequirement {
                                command: s.to_owned(),
                                title: None,
                                why: None,
                            });
                        }
                    }
                    "secrets" => {
                        for secret in item.as_string_list() {
                            if crate::SecretRef::from_name(&secret).is_ok() {
                                req.secrets.push(secret);
                            } else {
                                warnings.push(format!("invalid secret requirement: {secret}"));
                            }
                        }
                    }
                    "tools" => {
                        req.tools.extend(item.as_string_list());
                    }
                    "min_version" | "version" | "login_check" | "login" => {}
                    other => warnings.push(format!("unknown requires key: {other}")),
                }
            }
        }
        YamlValue::Null => {}
        other => {
            warnings.push(format!("invalid requires value ignored: {other:?}"));
        }
    }
    req
}

fn parse_command_item(item: &YamlValue) -> Option<SkillCommandRequirement> {
    if let Some(raw) = item.as_str() {
        if raw.trim().is_empty() {
            return None;
        }
        return Some(SkillCommandRequirement {
            command: raw.trim().to_owned(),
            title: None,
            why: None,
        });
    }
    let map = item.as_map()?;
    let command = map
        .get("command")
        .or_else(|| map.get("name"))
        .and_then(YamlValue::as_str)?
        .trim()
        .to_owned();
    if command.is_empty() {
        return None;
    }
    Some(SkillCommandRequirement {
        command,
        title: map
            .get("title")
            .and_then(YamlValue::as_str)
            .map(str::to_owned),
        why: map
            .get("why")
            .and_then(YamlValue::as_str)
            .map(str::to_owned),
    })
}

/// Rewrite the top-level `name:` value inside the frontmatter while preserving everything else.
pub fn rename_skill_frontmatter(content: &str, new_name: &str) -> Result<String, String> {
    if !is_valid_slug(new_name) {
        return Err("invalid new skill name slug".to_owned());
    }
    let Some((front, body)) = split_frontmatter(content)? else {
        return Err("missing frontmatter".to_owned());
    };
    let mut out_lines = Vec::new();
    let mut replaced = false;
    for line in front.lines() {
        if !replaced && line.starts_with("name:") {
            out_lines.push(format!("name: {new_name}"));
            replaced = true;
        } else {
            out_lines.push(line.to_owned());
        }
    }
    if !replaced {
        out_lines.insert(0, format!("name: {new_name}"));
    }
    Ok(format!("---\n{}\n---\n{}", out_lines.join("\n"), body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_and_v1_requires_with_warnings() {
        let standard = "---\nname: code-review\ndescription: review changes\nrequires:\n  commands: [git, {command: jq, why: parse}]\n  secrets: [api-token]\nmetadata:\n  layer: domain\n  phase: P1\n---\nbody";
        let parsed = parse_skill_frontmatter(standard).unwrap();
        assert_eq!(parsed.name, "code-review");
        assert_eq!(parsed.layer.as_deref(), Some("domain"));
        assert_eq!(parsed.requires.commands.len(), 2);
        assert_eq!(parsed.requires.secrets, vec!["api-token"]);
        assert!(parsed.requires.declared);

        let v1 = "---\nname: legacy\ndescription: old style\nrequires: [gh, {command: jq, why: x}]\nunknown_field: 1\n---\n";
        let parsed = parse_skill_frontmatter(v1).unwrap();
        assert_eq!(parsed.requires.commands.len(), 2);
        assert!(
            parsed
                .warnings
                .iter()
                .any(|w| w.contains("unknown frontmatter key"))
        );

        let undeclared = "---\nname: simple\ndescription: x\n---\n";
        assert!(
            !parse_skill_frontmatter(undeclared)
                .unwrap()
                .requires
                .declared
        );
        assert!(!is_valid_slug("Bad Name"));
        assert!(!is_valid_slug(""));
    }

    #[test]
    fn rename_updates_only_name_line() {
        let content = "---\nname: old-name\ndescription: keep me\n---\nbody\n";
        let renamed = rename_skill_frontmatter(content, "new-name").unwrap();
        assert!(renamed.contains("name: new-name"));
        assert!(renamed.contains("description: keep me"));
        assert!(renamed.ends_with("body\n"));
    }
}
