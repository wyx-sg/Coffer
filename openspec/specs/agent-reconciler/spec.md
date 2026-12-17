# Agent Reconciler

## Requirements

### Requirement: Declarative manifest for first-class local agents
Coffer SHALL support `claude`, `codex` (`~/.agents/skills`), `antigravity` (`~/.gemini/config`), `cursor`, and `opencode` through one declarative manifest shared with c2 provider/config IO and `ProviderProjector`, with global enabled toggles and no per-agent Scope/Reach matrix.

### Requirement: Non-invasive skill symlinks and knowledge index
Reconciliation SHALL symlink enabled `vault/skills/` entries and deterministic `coffer-guide` into each installed enabled host (same-directory shared links deduped), inject the `coffer` MCP gateway entry preserving other config/comments, clean legacy Coffer links safely, run `sync`/`status`/`unsync`, and leave agents functional after unsync.

### Requirement: Agent-Propose, Human-Approve onboarding
Agents MAY draft new HTTP tool TOML files, MCP entries, or skill files in the vault, but any newly introduced `secret://` destination binding or non-read risk override SHALL remain `Pending` until explicitly approved by the human.

### Requirement: Non-invasive global instructions delivery
Coffer SHALL deliver `<vault>/instructions/global.md` (warning above 80 lines) via byte-preserving `<!-- coffer:global:start/end -->` blocks: Claude Code uses a single `@~/<vault>/instructions/global.md` reference line derived from the vault path, Codex/Antigravity/OpenCode inline copies, Cursor `unsupported`. Malformed markers refuse overwrite; unsync removes only managed bytes.

### Requirement: Safe skill onboarding, dependency checks, and rollback
Coffer SHALL import skills from folders, bounded `.zip`/`.tar.gz` archives (rejecting traversal, symlinks, oversize and credential/ext Git URLs) and Git URLs, scan host skills for non-destructive adopt, check `requires.commands|secrets|tools` without executing/decrypting, and provide per-skill vault Git history plus dirty-protected path-scoped rollback and drift repair.
