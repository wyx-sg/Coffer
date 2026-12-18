use crate::paths::CofferPaths;
use crate::sync::git;
use crate::sync::tests_support::{TempDir, run_git, write_file};
use crate::sync::{identity, round_merge};

fn init_signed_repo(temp: &TempDir) -> (CofferPaths, std::path::PathBuf) {
    let paths = CofferPaths::new(temp.path().join("home"));
    let vault = paths.vault_dir();
    git::init_repo(&vault).unwrap();
    let identity = identity::ensure_identity(&paths).unwrap();
    identity::configure_git_signing(&vault, &identity).unwrap();
    (paths, vault)
}

fn commit_all(vault: &std::path::Path, message: &str) {
    run_git(vault, &["add", "."]);
    run_git(
        vault,
        &[
            "-c",
            "user.name=Coffer",
            "-c",
            "user.email=coffer@local",
            "commit",
            "-S",
            "--no-verify",
            "-m",
            message,
        ],
    );
}

const BASE_MCP: &str =
    "[[server]]\nname = \"base\"\ntransport = \"http\"\nurl = \"https://base.invalid/mcp\"\n";

#[test]
fn structured_merge_combines_dual_edits_without_textual_conflict() {
    let temp = TempDir::new("merge-structured");
    let (_paths, vault) = init_signed_repo(&temp);
    write_file(&vault.join("mcp.toml"), BASE_MCP.as_bytes());
    commit_all(&vault, "base");
    let base_sha = run_git(&vault, &["rev-parse", "HEAD"]);

    let local = format!(
        "[[server]]\nname = \"local\"\ntransport = \"http\"\nurl = \"https://local.invalid/mcp\"\n\n{BASE_MCP}"
    );
    write_file(&vault.join("mcp.toml"), local.as_bytes());
    commit_all(&vault, "local adds server");
    let left_sha = run_git(&vault, &["rev-parse", "HEAD"]);

    run_git(&vault, &["checkout", "-q", "-b", "remote", &base_sha]);
    let remote = format!(
        "{BASE_MCP}\n[[server]]\nname = \"remote\"\ntransport = \"http\"\nurl = \"https://remote.invalid/mcp\"\n"
    );
    write_file(&vault.join("mcp.toml"), remote.as_bytes());
    commit_all(&vault, "remote adds server");
    let right_sha = run_git(&vault, &["rev-parse", "HEAD"]);

    let outcome =
        round_merge::merge_with_remote(&vault, &left_sha, &right_sha, "r1", "m_self", "ui")
            .unwrap();
    assert!(outcome.conflicts.is_empty());
    let merged = git::run_ok(
        &vault,
        &["show", &format!("{}:mcp.toml", outcome.result_commit)],
    )
    .unwrap();
    assert!(merged.contains("name = \"base\""));
    assert!(merged.contains("name = \"local\""));
    assert!(merged.contains("name = \"remote\""));
    assert!(coffer_app::mcp_config::parse_mcp_config(&merged).is_ok());
}

#[test]
fn duplicate_entry_added_on_both_sides_creates_conflict_record() {
    let temp = TempDir::new("merge-duplicate");
    let (paths, vault) = init_signed_repo(&temp);
    write_file(&vault.join("mcp.toml"), BASE_MCP.as_bytes());
    commit_all(&vault, "base");
    let base_sha = run_git(&vault, &["rev-parse", "HEAD"]);

    let local = format!(
        "[[server]]\nname = \"shared\"\ntransport = \"http\"\nurl = \"https://local.invalid/mcp\"\n\n{BASE_MCP}"
    );
    write_file(&vault.join("mcp.toml"), local.as_bytes());
    commit_all(&vault, "local duplicate");
    let left_sha = run_git(&vault, &["rev-parse", "HEAD"]);

    run_git(&vault, &["checkout", "-q", "-b", "remote", &base_sha]);
    let remote = format!(
        "{BASE_MCP}\n[[server]]\nname = \"shared\"\ntransport = \"http\"\nurl = \"https://remote.invalid/mcp\"\n"
    );
    write_file(&vault.join("mcp.toml"), remote.as_bytes());
    commit_all(&vault, "remote duplicate");
    let right_sha = run_git(&vault, &["rev-parse", "HEAD"]);

    let outcome =
        round_merge::merge_with_remote(&vault, &left_sha, &right_sha, "r2", "m_self", "ui")
            .unwrap();
    assert!(
        outcome
            .conflicts
            .iter()
            .any(|record| record.path == "mcp.toml")
    );
    assert!(!paths.vault_dir().join(".coffer/conflicts").exists());
    let kept = git::run_ok(
        &vault,
        &["show", &format!("{}:mcp.toml", outcome.result_commit)],
    )
    .unwrap();
    assert!(coffer_app::mcp_config::parse_mcp_config(&kept).is_ok());
}
