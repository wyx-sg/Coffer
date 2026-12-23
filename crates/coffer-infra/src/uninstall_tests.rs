use super::*;

#[test]
fn dry_run_has_no_side_effects_and_preserves_vault_by_default() {
    let base = std::env::temp_dir().join(format!("coffer-uninst-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let home = base.join("home");
    let paths = CofferPaths::new(home.join(".coffer-v2"));
    paths.ensure_layout().unwrap();
    fs::write(paths.vault_dir().join("keep.md"), "vault\n").unwrap();
    fs::write(paths.local_dir().join("master.key"), "key").unwrap();
    let opts = UninstallOptions {
        dry_run: true,
        purge_vault: false,
    };
    let report = execute(&paths, &home, &opts).unwrap();
    assert!(!report.actions.is_empty());
    assert!(!report.preserved.is_empty());
    assert!(paths.vault_dir().join("keep.md").exists());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn path_cleanup_only_removes_its_own_marker_pair() {
    let base = std::env::temp_dir().join(format!("coffer-path-clean-{}", std::process::id()));
    fs::create_dir_all(&base).unwrap();
    let profile = base.join(".zshrc");
    fs::write(
        &profile,
        "export KEEP_ME=1\n\
         export PATH=\"$HOME/.coffer-v2/bin:$PATH\" # Added by Coffer installer\n\
         export PATH=\"$HOME/.coffer/bin:$PATH\"\n",
    )
    .unwrap();
    assert!(remove_shell_path_lines(&profile));
    let text = fs::read_to_string(&profile).unwrap();
    assert!(text.contains("KEEP_ME=1"));
    assert!(text.contains(".coffer/bin"), "{text}");
    assert!(!text.contains(".coffer-v2/bin"), "{text}");
    assert!(!text.contains(PATH_MARKER), "{text}");
    let _ = fs::remove_dir_all(&base);
}
