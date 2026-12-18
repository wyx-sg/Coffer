# Writing Agent-Native Config Safely

**Status**: Accepted
**Date**: 2026-12-18
**Deciders**: Yuxing Wu
**Related**: [Per-Agent Behaviour Lives in One Descriptor Record per Agent](agent-descriptor-manifest.md), [Provider Connections Projected Into Agent Config](provider-connections-projected-into-agent-config.md), [API-Key Providers Are Reached Through a Separate Local Model Proxy That Relays Bytes Unchanged](api-key-providers-are-reached-through-a-separate-local-model-proxy.md), [Audit and Retention](audit-and-retention.md), spec agent-registry "Define a curated config-file allowlist per type", spec agent-registry "Back up and compare-and-swap every write Coffer makes to an agent's config", spec agent-registry "Degrade a facet to a parse-error state when its config file is unparseable", spec agent-registry/codex "Install Coffer's MCP entry into config.toml preserving its layout", spec agent-registry/codex "Keep Codex's credential file out of the allowlist and report its MCP entries' enabled flag", PR #60, PR #337, PR #386

## Context

Coffer writes into files that belong to someone else: Claude Code's
`settings.json` and `.claude.json`, Codex's `config.toml`, OpenCode's
`opencode.json`, and Antigravity's `mcp_config.json` (plus the hook files it
only reads to remove Coffer's retired memory hook). The writers are now
Coffer's own: MCP install and uninstall, repair of Coffer's MCP entry, adoption
and removal of the agent's own MCP entries, provider projection, and the
one-time cleanup of the retired `memory session-start` hook. Coffer has no
config-file editor, no plugin toggle or uninstall and installs no hook or
memory layer; the person reads and edits an agent's files with their own tools.

Three other parties touch the same files: the user in their own editor, the
agent itself (Claude Code rewrites `.claude.json` constantly), and other tools
such as dotfile managers. A Coffer write that goes wrong destroys the user's
configuration of a tool Coffer does not own, and the user may not notice until
the agent misbehaves. So every write path needs answers to: which files may be
touched, what a write must preserve, what happens when the write fails halfway,
how a bad write is undone, and what happens when someone else changed the file
first.

## Options Considered

### Option A — Unconditional read-modify-write of whole files

Read the file, parse it, change the object, serialise it, write it back with a
plain `open(..., "w")`.

Pros: the least code. Cons: a crash mid-write truncates the user's file; a
serialiser that does not preserve layout drops TOML comments and reorders keys
the user arranged; there is no way back from a bad write; and any change the
user or the agent saved between Coffer's read and write is silently lost. It
was never shipped; it is the baseline every guard below answers.

### Option B — Layered guards on every write path (chosen)

Each write goes through the same stack, most of it in
`infrastructure/agent/config_file_store.py` (`ConfigFileStore`), which the
composition root injects into every writer:

1. **Address by key, never by path.** Files are named by an allowlist key from
   the agent's [descriptor](agent-descriptor-manifest.md);
   `domain/agent/config_files.spec_for()` raises `ConfigFileNotAllowed` (404)
   for an unknown key before any filesystem call, so a caller cannot supply a
   path. The allowlist is the security boundary for Coffer's writers and for
   the retired-hook cleanup. Files the agent treats as secret or internal are
   simply absent from the allowlist; Codex's `auth.json` is never listed, read
   or parsed.
2. **Validate before touching disk.** The structural writers parse the current
   file first, and a file that does not parse raises `ConfigFileFormatInvalid`
   or `AgentConfigParseError` instead of being overwritten; the affected facet
   shows a parse-error state until the user fixes the file.
3. **Change only the part Coffer owns, preserving the rest.** MCP install,
   direct MCP entry adoption/removal, retired-hook removal and provider
   projection edit one entry or table. TOML goes through `tomlkit`, which keeps
   comments, ordering and unrelated keys. JSON keeps key order and every
   unrelated key, but is re-serialised with a two-space indent, so a JSON
   file's whitespace is normalised on the first Coffer write.
4. **Atomic replace.** The new content goes to a temp file in the same
   directory, is `fsync`ed, and replaces the target with `os.replace`. A crash
   leaves either the old file or the new one, never a truncated one.
5. **Backups in Coffer's folder.** Before the replace, the existing file is
   copied to `~/.coffer/config-backups/<file>-<hash>/<name>.coffer-backup-<UTC time>`, a
   machine-local folder outside the vault; nothing is written next to the
   agent's file. Every write keeps its own copy, and the `config_backups`
   retention policy (30 days by default) deletes old ones while always keeping
   each file's newest. Deletes of directory children back up the same way.
   A copy rather than a move, so the original stays in place until the replace
   succeeds.
6. **Audit.** Every MCP install and uninstall, MCP entry adoption and removal,
   Coffer MCP repair and provider projection records an audit entry with its
   actor.
7. **Leave internal state to its owner.** Coffer does not write into files a
   product treats as internal state; for example Codex's own session and
   credential state is never touched, and OpenCode session deletion runs
   through OpenCode's own command.

Pros: each guard answers one failure (arbitrary path, malformed input, lost
formatting, torn write, unrecoverable mistake, unaccountable change, corrupted
internal state), and all but the first two live in one store the writers share.
Cons: backup files accumulate under `~/.coffer/config-backups/` (three per
file that Coffer has ever written); JSON reformatting is visible in a diff. It
wins because a user's agent configuration is the one thing Coffer can break
that the user did not hand to Coffer.

### Option C — Optimistic concurrency on every write

Carry a fingerprint of the content read and refuse the write if the file
changed since, on every write path.

`ConfigFileStore.fingerprint()` is the SHA-256 of the file's text (`""` for an
absent file), and `write_text_atomic(..., expected_fingerprint=...)` refuses
with `ConfigFileStale` (409) on a mismatch. Coffer applies it where a lost
update is likely, not everywhere:

- **Provider projection** (`application/provider/projector.py`) always passes
  the fingerprint of the text it read to the store, so a projection refuses to
  overwrite an edit the user saved in between. It also skips the write when
  the new text equals the old.
- **The reconciler's repair of Coffer's own MCP entry**
  (`application/agent/mcp_reconcile.py`) passes the fingerprint of the text it
  read, for the same reason as the projector: it runs on a timer, not at a
  person's click.
- **The retired-memory-hook cleanup** (`infrastructure/agent/retired_memory_hook.py`)
  passes the fingerprint of the text it read before removing Coffer's old hook.
- **Every other structural writer** — Coffer MCP install and uninstall
  (`application/agent/mcp_service.py`) and direct MCP entry removal and adoption
  (`application/agent/mcp_entry_service.py`) — reads, transforms and writes with
  no fingerprint.

Pros of applying it everywhere: no Coffer write could discard a concurrent
edit. Cons: a check is a read-compare-replace without a lock, so it narrows the
window rather than closing it — the agents take no lock Coffer could share, and
the check in the store and the one in the service both leave a gap between the
compare and `os.replace`; the structural writers finish in milliseconds after
their own read, so the window they leave is far smaller than an editor session
measured in minutes; and a 409 on a one-click action such as MCP install would
only make the user click again. Full coverage lost for that reason: the
fingerprint is required where Coffer rewrites a file the user actively edits
(the provider block in `settings.json`) or runs unattended (repair and retired
hook cleanup), and the rotating backups cover the rest.

### Option D — Own a separate file and ask the agent to include it

Write Coffer's settings into a file Coffer owns and have the agent's config
reference it, so Coffer never edits the user's file.

Pros: no concurrent-edit problem at all. Cons: neither Claude Code's settings
files nor Codex's `config.toml` has an include mechanism for the parts Coffer
needs (MCP servers, the model provider), so the agent would never read the
file. It lost on that platform limit.

## Decision

Every write into an agent's native config addresses the file by allowlist key,
refuses malformed input and unparseable targets, edits only the entry Coffer
owns while preserving the rest, replaces the file atomically, keeps three
rotating backups, and records an audit entry. The content fingerprint is
required on every provider projection, on the reconciler's repair of Coffer's
MCP entry and on the retired-hook cleanup, and absent from the other structural
writers. Coffer no longer edits or lists config files for a person, and it
neither toggles nor uninstalls plugins or lists hooks; agents' own tools own
those.

## Consequences

- A bad Coffer write is recoverable from the newest backup under
  `~/.coffer/config-backups/`, and a run of them from the older ones until the
  retention window passes; the newest backup of each file is never deleted.
- An MCP install or MCP entry change that lands between the user's save and the
  agent's next read can overwrite that save; the prior content survives only
  in its backup. Extending the fingerprint to those writers means passing the
  fingerprint of the text each one already reads to `write_text_atomic`, as the
  projector does.
- The first Coffer write to a JSON file normalises its indentation. TOML files
  keep their layout.
- A new agent's safety depends on its allowlist builder: a file left off the
  list cannot be touched by any Coffer writer, and a file put on it can be
  written through REST and the CLI.
