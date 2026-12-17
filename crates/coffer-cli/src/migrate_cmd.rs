//! CLI handler for `coffer migrate from-v1`.

use std::path::PathBuf;

use clap::Subcommand;
use coffer_domain::RequestState;
use coffer_infra::CofferPaths;
use coffer_ipc::AgentErrorEnvelope;

#[derive(Subcommand)]
pub enum MigrateCommand {
    /// Import a v1 `~/.coffer` directory into a fresh v2 target (read-only source)
    FromV1 {
        /// Source v1 Coffer home (e.g. ~/.coffer)
        #[arg(long)]
        source: PathBuf,
        /// Target v2 Coffer home (must not overlap source)
        #[arg(long)]
        target: PathBuf,
        /// Override v1 Fernet master key path (default: <source>/master.key)
        #[arg(long)]
        source_key_file: Option<PathBuf>,
        /// Target master key mode: `file` (debug CLI) or `keychain` (signed Coffer.app)
        #[arg(long, default_value = "file")]
        target_key_mode: String,
        /// Optional 64-hex target master key file
        #[arg(long)]
        target_key_file: Option<PathBuf>,
        /// Import active channel thread/session bindings from v1 runs.db (default on)
        #[arg(long)]
        import_active_threads: bool,
        /// Disable active thread import
        #[arg(long, conflicts_with = "import_active_threads")]
        no_import_active_threads: bool,
        /// Analyze and print the migration plan without writing target bytes
        #[arg(long)]
        dry_run: bool,
        /// Allow clearing an existing empty/staging target directory
        #[arg(long)]
        force_empty_target: bool,
    },
}

pub fn run_migrate_cmd(
    action: MigrateCommand,
    _paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    match action {
        MigrateCommand::FromV1 {
            source,
            target,
            source_key_file,
            target_key_mode,
            target_key_file,
            import_active_threads,
            no_import_active_threads,
            dry_run,
            force_empty_target,
        } => {
            if !matches!(target_key_mode.as_str(), "file" | "keychain") {
                return Err(envelope(
                    "invalid_target_key_mode",
                    format!("unsupported --target-key-mode: {target_key_mode}"),
                    "Use `--target-key-mode file` or `keychain`",
                ));
            }
            let opts = coffer_infra::migrate_v1::MigrateOptions {
                source,
                target,
                source_key_file,
                target_key_mode,
                import_active_threads: import_active_threads || !no_import_active_threads,
                dry_run,
                force_empty_target,
                target_key_file,
                allow_keychain: false,
            };
            let report = coffer_infra::migrate_v1::run_migration(&opts).map_err(|err| {
                envelope(
                    err.code(),
                    err.to_string(),
                    "Review `coffer migrate from-v1 --dry-run --json` and fix the source/target arguments",
                )
            })?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&report).unwrap_or_else(|_| "{}".to_owned())
                );
            } else if report.dry_run {
                println!(
                    "dry-run: {} secrets, {} providers, {} MCP servers, {} channels, {} skills, {} knowledge docs",
                    report.counts.secrets,
                    report.counts.providers,
                    report.counts.mcp_servers,
                    report.counts.channels,
                    report.counts.skills,
                    report.counts.knowledge_docs
                );
                println!("target: {}", report.target);
            } else {
                println!(
                    "migrated {} secrets, {} providers, {} MCP servers, {} channels, {} skills, {} knowledge docs, {} active threads -> {}",
                    report.counts.secrets,
                    report.counts.providers,
                    report.counts.mcp_servers,
                    report.counts.channels,
                    report.counts.skills,
                    report.counts.knowledge_docs,
                    report.counts.active_threads_imported,
                    report.target
                );
            }
            Ok(())
        }
    }
}

fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next.to_owned(),
    }
}
