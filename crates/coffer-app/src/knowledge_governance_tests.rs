use super::*;

#[test]
fn validates_names_paths_folders_and_vault_relative() {
    assert_eq!(
        validate_collection_name(" team-notes ").unwrap(),
        "team-notes"
    );
    assert_eq!(
        validate_collection_name(".hidden").unwrap_err().code,
        "invalid_collection_name"
    );
    assert_eq!(
        validate_relative_md_path("runbooks/deploy.md").unwrap(),
        "runbooks/deploy.md"
    );
    assert!(validate_relative_md_path("../escape.md").is_err());
    assert!(validate_relative_md_path("runbooks/note.txt").is_err());
    assert_eq!(normalize_file_name("My Note.md").unwrap(), "My-Note.md");
    assert_eq!(
        validate_folder(Some("/pages/case/")).unwrap(),
        Some("pages/case".to_owned())
    );
    assert!(validate_folder(Some("pages/../x")).is_err());
    assert_eq!(
        sanitize_vault_relative("instructions/global.md"),
        Some(PathBuf::from("instructions/global.md"))
    );
    assert_eq!(sanitize_vault_relative("../secret"), None);
}

#[test]
fn renders_document_and_collection_skeletons() {
    let doc = render_document_skeleton("Login Flow", Some("how-to"), "2026-12-18");
    assert!(doc.contains("title: \"Login Flow\""));
    assert!(doc.contains("verified_at: 2026-12-18"));
    assert!(doc.contains("type: \"how-to\""));
    assert!(doc.ends_with("# Login Flow\n\n"));
    let private = render_collection_readme("Team", false);
    assert!(private.contains("allow_group_chat: false"));
    assert!(private.contains("visibility: private"));
    let public = render_collection_readme("Team", true);
    assert!(public.contains("allow_group_chat: true"));
    assert!(!public.contains("visibility: private"));
    assert_eq!(clean_title(" \n ", "fallback"), "fallback");
}

#[test]
fn rewrites_only_frontmatter_legacy_verified_key() {
    let content = "---\ntitle: X\nverified: 2026-12-01\n---\nverified: body\n";
    let rewritten = rewrite_legacy_verified_content(content).unwrap();
    assert!(rewritten.contains("verified_at: 2026-12-01"));
    assert!(rewritten.ends_with("verified: body\n"));
    assert_eq!(
        rewrite_legacy_verified_content("no frontmatter\nverified: x\n"),
        None
    );
    assert_eq!(
        rewrite_legacy_verified_content("---\ntitle: X\n---\nbody\n"),
        None
    );
}
