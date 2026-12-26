# Agent Reconciler

## Requirements

### Requirement: Declarative manifest for first-class local agents
Axrel SHALL support `claude`, `codex` (`~/.agents/skills`), `antigravity` (`~/.gemini/config`), and `opencode` through one declarative manifest shared with provider/config IO and `ProviderProjector`. Host delivery uses per-host enabled toggles and global resource switches without a global per-agent Scope/Reach matrix (per-tool agent reach lives in the tool gateway policy).

### Requirement: Non-invasive skill symlinks and knowledge index
Reconciliation SHALL symlink enabled `vault/skills/` entries and deterministic `axrel-guide` into each installed enabled host (deduplicating shared skill directories), inject the `axrel` MCP gateway entry while preserving other config/comments, clean legacy Axrel links safely, run `sync`/`status`/`unsync`, and leave all four hosts functional after unsync.

### Requirement: Agent-Propose, Human-Approve onboarding
Agents MAY draft new HTTP tool TOML files, MCP entries, or skill files in the vault, but any newly introduced `secret://` destination binding or non-read risk override SHALL remain `Pending` until explicitly approved by the human via Touch ID in `Axrel.app`.

### Requirement: Non-invasive global instructions delivery
Axrel SHALL deliver `<vault>/instructions/global.md` (warning above 80 lines) via byte-preserving `<!-- axrel:global:start/end -->` blocks: Claude Code uses a single `@~/<vault>/instructions/global.md` reference line derived from the vault path, while Codex, Antigravity, and OpenCode receive inline copies. Malformed markers refuse overwrite; unsync removes only managed bytes.

### Requirement: Safe skill onboarding and dependency checks
Axrel SHALL import skills from folders, bounded `.zip`/`.tar.gz` archives (rejecting traversal, symlinks, oversize, and credential/`ext::` Git URLs), and Git URLs; scan host skills for non-destructive adopt; and check `requires.commands|secrets|tools` without executing commands or decrypting secrets.

### Requirement: Per-skill Git history, drift repair, and rollback
Axrel SHALL provide per-skill vault Git history, drift detection/repair against host skill directories, and dirty-protected path-scoped rollback to a previous commit.
