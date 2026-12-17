use super::*;

#[test]
fn validates_discovery_and_imports_folder_and_replace() {
    let base = std::env::temp_dir().join(format!("coffer-import-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let vault = base.join("vault");
    let src = base.join("src");
    let skill = src.join("demo");
    fs::create_dir_all(&skill).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\nname: demo\ndescription: Demo skill\n---\nbody\n",
    )
    .unwrap();
    let res =
        import_skill_source(&vault, &src.to_string_lossy(), &ImportOptions::default()).unwrap();
    assert_eq!(res.skills.len(), 1);
    assert!(vault.join("skills/demo/SKILL.md").exists());
    let again = import_skill_source(&vault, &src.to_string_lossy(), &ImportOptions::default());
    assert!(matches!(again, Err(SkillImportError::AlreadyExists(_))));
    let replace = ImportOptions {
        replace: true,
        ..ImportOptions::default()
    };
    assert!(import_skill_source(&vault, &src.to_string_lossy(), &replace).is_ok());
    let renamed = ImportOptions {
        name: Some("renamed-demo".to_owned()),
        ..ImportOptions::default()
    };
    assert!(import_skill_source(&vault, &src.to_string_lossy(), &renamed).is_ok());
    assert!(vault.join("skills/renamed-demo/SKILL.md").exists());
    let _ = fs::remove_dir_all(&base);
}
