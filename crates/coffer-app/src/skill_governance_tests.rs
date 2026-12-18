use super::*;
use coffer_domain::skill_frontmatter::parse_skill_frontmatter;

struct FakeProbe {
    commands: BTreeSet<String>,
    secrets: BTreeSet<String>,
    tools: BTreeSet<String>,
}

impl SkillRequirementProbe for FakeProbe {
    fn find_command(&mut self, command: &str) -> Option<String> {
        self.commands
            .contains(command)
            .then(|| format!("/usr/bin/{command}"))
    }

    fn secret_present(&mut self, secret: &str) -> bool {
        self.secrets.contains(secret)
    }

    fn tool_available(&mut self, tool: &str) -> bool {
        self.tools.contains(tool)
    }
}

#[test]
fn archive_paths_reject_traversal_and_bad_names() {
    assert!(is_archive_path(Path::new("skill.zip")));
    assert!(is_archive_path(Path::new("skill.TAR.GZ")));
    assert!(!is_archive_path(Path::new("skill.md")));
    assert!(safe_archive_entry_path("a/../../b").is_err());
    assert!(safe_archive_entry_path("C:/x").is_err());
    assert!(safe_archive_entry_path("/etc/passwd").is_err());
    assert_eq!(safe_archive_entry_path("__MACOSX/._x").unwrap(), None);
    assert_eq!(
        safe_archive_entry_path("a/b.txt").unwrap(),
        Some(PathBuf::from("a/b.txt"))
    );
}

#[test]
fn names_follow_slug_and_reserved_rules() {
    assert_eq!(resolve_adopt_name("demo", None), Ok("demo".to_owned()));
    assert_eq!(
        resolve_adopt_name("demo", Some("renamed")),
        Ok("renamed".to_owned())
    );
    assert_eq!(
        resolve_adopt_name("demo", Some("bad name")),
        Err(SkillNameError::Invalid)
    );
    assert_eq!(
        resolve_adopt_name("demo", Some("coffer-guide")),
        Err(SkillNameError::Reserved)
    );
    assert_eq!(
        resolve_import_name("demo", Some("renamed"), true),
        Ok("renamed".to_owned())
    );
    assert_eq!(
        resolve_import_name("demo", Some("renamed"), false),
        Ok("demo".to_owned())
    );
    assert_eq!(
        resolve_import_name("coffer-guide", None, false),
        Err(SkillNameError::Reserved)
    );
}

#[test]
fn link_target_classification_uses_vault_skills() {
    let vault = Path::new("/tmp/home/.coffer/vault");
    let link = Path::new("/tmp/home/.claude/skills/demo");
    assert!(link_points_into_vault(
        link,
        Path::new("../../.coffer/vault/skills/demo"),
        vault
    ));
    assert!(!link_points_into_vault(
        link,
        Path::new("/tmp/elsewhere/demo"),
        vault
    ));
    assert_eq!(
        coffer_skill_name_for_target(&vault.join("skills/demo/SKILL.md"), vault),
        Some("demo".to_owned())
    );
}

#[test]
fn requirements_evaluate_with_injected_probe_and_summarize() {
    let front = parse_skill_frontmatter(
        "---\nname: demo\ndescription: demo\nrequires:\n  commands: [sh, nope]\n  secrets: [present, missing]\n  tools: [configured, gap]\n---\n",
    )
    .unwrap();
    let mut probe = FakeProbe {
        commands: ["sh".to_owned()].into_iter().collect(),
        secrets: ["present".to_owned()].into_iter().collect(),
        tools: ["configured".to_owned()].into_iter().collect(),
    };
    let item = evaluate_skill_requirements("demo", &front, &mut probe);
    assert!(item.valid);
    let response = summarize_skill_checks(vec![item]);
    assert_eq!(response.missing_commands, vec!["nope"]);
    assert_eq!(response.missing_secrets, vec!["missing"]);
    assert_eq!(response.missing_tools, vec!["gap"]);
}
