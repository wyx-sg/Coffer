# Agent Reconciler

## Requirements

### Requirement: Declarative manifest for first-class local agents
Coffer SHALL support Claude Code, Codex, and Gemini (Gemini CLI / Antigravity) through a declarative agent manifest table so additional agents can be added without ad-hoc branching across the codebase.

### Requirement: Non-invasive skill symlinks and knowledge index
Reconciliation SHALL symlink `~/.coffer/vault/skills/` into each enabled agent's native skills directory and maintain the generated `coffer-guide` skill containing `coffer tool` usage and a compact table of contents for `~/.coffer/vault/knowledge/*.md`. Uninstalling Coffer SHALL leave all agents functional.

### Requirement: Agent-Propose, Human-Approve onboarding
Agents MAY draft new HTTP tool TOML files, MCP entries, or skill files in the vault, but any newly introduced `secret://` destination binding or non-read risk override SHALL remain `Pending` until explicitly approved by the human.
