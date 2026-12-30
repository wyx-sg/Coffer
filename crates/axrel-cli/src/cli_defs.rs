//! Clap command and argument definitions for `axrel`.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

#[derive(Parser)]
#[command(
    name = "axrel",
    version,
    about = "Local-first AI agent control plane & secret vault"
)]
pub(crate) struct Cli {
    /// Emit machine-readable JSON output
    #[arg(long, global = true)]
    pub(crate) json: bool,

    #[command(subcommand)]
    pub(crate) command: Option<Command>,
}

#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
pub(crate) enum Command {
    /// Show daemon status and active security tier
    Status,
    /// Run environment and security boundary diagnostics (`--fix` repairs safe issues)
    Doctor {
        /// Safely repair permissions, stale sockets, and broken agent symlinks
        #[arg(long)]
        fix: bool,
        /// Preview `--fix` actions without modifying the filesystem
        #[arg(long, requires = "fix")]
        dry_run: bool,
    },
    /// Generate shell completion scripts (`zsh`, `bash`, `fish`)
    Completions {
        #[arg(value_enum)]
        shell: CompletionShell,
    },
    /// Export a redacted diagnostic `.tar.gz` bundle (strips secrets & anonymizes `$HOME`)
    SupportBundle {
        /// Destination `.tar.gz` archive path
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Run the local UDS daemon (`axrel daemon status` maps to `axrel status`)
    Daemon {
        #[cfg(debug_assertions)]
        #[arg(long)]
        dev_http: Option<String>,
        /// E2E-only loopback TCP control plane port (requires feature `e2e`)
        #[cfg(feature = "e2e")]
        #[arg(long)]
        e2e_tcp_port: Option<u16>,
        #[command(subcommand)]
        action: Option<DaemonSubcommand>,
    },
    /// Search and invoke tools (`axrel tool search|call`)
    Tool {
        #[command(subcommand)]
        action: crate::tool_cmd::ToolCommand,
    },
    /// Inspect tool groups and switch active environments (`axrel tools list|env`)
    Tools {
        #[command(subcommand)]
        action: crate::tool_cmd::ToolsAdminCommand,
    },
    /// Manage encrypted `secret://<name>` credential references
    Secret {
        #[command(subcommand)]
        action: SecretCommand,
    },
    /// Manage model providers, projections and health
    Provider {
        #[command(subcommand)]
        action: crate::provider_cmd::ProviderCommand,
    },
    /// Local proxy helpers (zero-Keychain bearer token for apiKeyHelper)
    Proxy {
        #[command(subcommand)]
        action: crate::provider_cmd::ProxyCommand,
    },
    /// Run one child process with controlled `secret://` injection and stream masking
    Run {
        #[arg(long = "secret")]
        secrets: Vec<String>,
        #[arg(long = "env-file")]
        env_file: Option<String>,
        #[arg(long = "no-masking")]
        no_masking: bool,
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Tool session leases (`axrel session start`)
    Session {
        #[command(subcommand)]
        action: crate::session_cmd::SessionCommand,
    },
    /// Manage upstream MCP servers (`list|add|rm|enable|disable|refresh`)
    Mcp {
        #[command(subcommand)]
        action: crate::mcp_cmd::McpCommand,
    },
    /// Optional thin stdio MCP bridge (`axrel mcp-shim`)
    McpShim {
        /// Host agent id forwarded for per-tool agent reach checks
        #[arg(long)]
        agent: Option<String>,
    },
    /// Show raw token & cache-hit proxy usage telemetry
    Usage {
        /// Group usage by task ID
        #[arg(long)]
        by_task: bool,
        /// Filter a single task ID (implies --by-task)
        #[arg(long)]
        task: Option<String>,
        /// Relative window (`24h`, `7d`) or RFC3339 timestamp
        #[arg(long)]
        since: Option<String>,
    },
    /// Query audit logs, daemon NDJSON logs or MCP invocation logs
    Log {
        /// Query daemon structured logs instead of audit log
        #[arg(long, conflicts_with = "mcp")]
        daemon: bool,
        /// Query MCP invocation records (or upstream stderr with --stderr)
        #[arg(long, conflicts_with = "daemon")]
        mcp: bool,
        /// Read upstream MCP stderr log file directly (requires --mcp --server)
        #[arg(long, requires = "mcp")]
        stderr: bool,
        /// Filter MCP server name
        #[arg(long)]
        server: Option<String>,
        /// Filter daemon log level (info/warn/error)
        #[arg(long)]
        level: Option<String>,
        /// Filter by X-Axrel-Trace ID
        #[arg(long)]
        trace: Option<String>,
        /// Maximum entries (1..=500)
        #[arg(long, default_value_t = 30)]
        limit: i64,
        /// Relative window (`15m`, `2h`, `7d`) or RFC3339 timestamp
        #[arg(long)]
        since: Option<String>,
    },
    /// Manage shared skills under `~/.axrel/vault/skills/`
    Skill {
        #[command(subcommand)]
        action: crate::skill_cmd::SkillCommand,
    },
    /// Knowledge collections, lint and four-signal search
    Kb {
        #[command(subcommand)]
        action: crate::kb_cmd::KbCommand,
    },
    /// Manage local agent hosts (status/sync/unsync/enable/disable)
    Agents {
        #[command(subcommand)]
        action: crate::agents_cmd::AgentsCommand,
    },
    /// List or hand off recent remote channel sessions to your native terminal
    Resume {
        session_id: Option<String>,
        #[arg(long)]
        channel: Option<String>,
    },
    /// Multi-machine vault sync (status, conflicts, holds, setup, join, history)
    Sync {
        #[command(subcommand)]
        action: crate::sync_cmd::SyncCommand,
    },
    /// Submit, query and verify out-of-band R3 approvals (no approve/reject)
    Approval {
        #[command(subcommand)]
        action: crate::approval_cmd::ApprovalCommand,
    },
    /// Manage chat channels (Telegram / SeaTalk / external bridge)
    Channel {
        #[command(subcommand)]
        action: crate::channel_cmd::ChannelCommand,
    },
    /// Inspect and back up `runs.db` (Schema version, WAL, backups/)
    Db {
        #[command(subcommand)]
        action: crate::ops_cmd::DbCommand,
    },
    /// Manage local configuration (experiment flags)
    Config {
        #[command(subcommand)]
        action: crate::ops_cmd::ConfigCommand,
    },
    /// Manage the macOS LaunchAgent login service
    Service {
        #[command(subcommand)]
        action: crate::ops_cmd::ServiceCommand,
    },
    /// Check for signed application updates
    Update {
        #[command(subcommand)]
        action: crate::update_cmd::UpdateCommand,
    },
    /// Clean uninstall (preserves vault unless --purge-vault)
    Uninstall {
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        purge_vault: bool,
        #[arg(long)]
        yes: bool,
    },
    /// Non-destructive v1 → v2 data migration
    Migrate {
        #[command(subcommand)]
        action: crate::migrate_cmd::MigrateCommand,
    },
    /// Send a deduplicated system notification via the daemon
    Notify {
        #[arg(long)]
        system: bool,
        #[arg(long)]
        title: String,
        #[arg(long)]
        text: String,
        #[arg(long)]
        key: Option<String>,
        #[arg(long)]
        resolved: bool,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum CompletionShell {
    Zsh,
    Bash,
    Fish,
}

#[derive(Subcommand)]
pub(crate) enum DaemonSubcommand {
    /// Compatibility alias for `axrel status`
    Status,
}

#[derive(Subcommand)]
pub(crate) enum SecretCommand {
    /// List stored `secret://<name>` references
    List,
    /// Encrypt and store a secret (reads value from `--stdin` or `--value`)
    Set {
        name: String,
        #[arg(long)]
        value: Option<String>,
        #[arg(long)]
        stdin: bool,
    },
    /// Delete a stored secret reference
    Rm { name: String },
    /// Show secret metadata, destinations and bindings (never the value)
    Show { name: String },
    /// List destinations and bindings for one secret
    Bindings { name: String },
    /// Revoke one secret destination binding
    Revoke { name: String, binding_id: String },
    /// Master key fingerprint and encrypted `.cfk` backup/import
    Key {
        #[command(subcommand)]
        action: crate::secret_key_cmd::SecretKeyCommand,
    },
    /// Recover an interrupted master-key rotation using the preserved previous backup key
    RecoverRotation,
}
