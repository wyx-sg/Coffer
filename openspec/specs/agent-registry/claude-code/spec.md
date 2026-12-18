# Agent Registry — Claude Code

## Purpose
This child of [`agent-registry`](../spec.md) says how the `claude_code` agent type realises each facet its parent defines: where its config directory is, which of its files Coffer may read and write, the shape of the MCP entry Coffer installs, how its model catalogue is read back, and how its native sessions are renamed and deleted through the Agent SDK. It is the prose reading of that type's one `AGENT_DESCRIPTORS` record — default config dir `~/.claude/`, its allowlist, its injection spec and its catalogue sources. Everything the supported types share, and everything the parent assumes, lives in the parent and is not restated here.

"Claude Code" is the product: its CLI and its IDE/desktop form together, because they read one shared config directory. The separate **Claude Desktop** chat app has its own config directory and is not this type. `.claude.json` sits beside the default config directory (`~/.claude.json`) and inside a custom one (`<config_dir>/.claude.json`, where Claude Code keeps it when run with `CLAUDE_CONFIG_DIR`); only its `mcpServers` map is a write target, and the rest of that file is the agent's own state, read where needed and never written. Skills are delivered into `<config_dir>/skills/`.

## Requirements

### Requirement: Locate Claude Code at ~/.claude
The `claude_code` type's standard config directory MUST be `~/.claude/`, which is the value `config_dir` defaults to under [agent-registry](../spec.md) "Validate agent configuration against the agent schema". That directory and the `claude` program on the agent's `PATH` MUST be the two signals of [agent-registry](../spec.md) "Detect an agent by its program and its config directory" — the version is what `claude --version` prints (`2.1.281 (Claude Code)`) — and [agent-registry](../spec.md) "Allow one agent per name and per config directory"'s one-agent-per-config-directory rule follows from it, and [agent-registry](../spec.md) "Keep one agent per type, named by it" makes Claude Code registrable once, at this directory unless the user chooses another. An overridden `config_dir` is the directory Claude Code is run against through its `CLAUDE_CONFIG_DIR` environment variable — the only way Claude Code reads a config directory other than `~/.claude` — and that is why "Allowlist exactly the files Claude Code reads" places `.claude.json` differently for it. Every Claude Code process Coffer itself starts for such an agent — a chat or channel turn, per [chat](../../chat/spec.md) "Run Claude Code and Codex as subprocess providers on the type's one agent" — MUST carry `CLAUDE_CONFIG_DIR=<config_dir>`, so the turn reads the skills, MCP entry and settings Coffer put in that directory; for the default `~/.claude` the variable is left unset.

#### Scenario: discover Claude Code by its config directory
- **GIVEN** a home directory containing `~/.claude/`, the `claude` program on the agent's `PATH`, and no agent registered
- **WHEN** the user runs discovery
- **THEN** a `claude_code` candidate is reported in state `installed_active` whose `config_dir` is `~/.claude`
- **AND** a `claude_code` agent registered without a `config_dir` resolves to `~/.claude`

### Requirement: Allowlist exactly the files Claude Code reads
The curated allowlist ([agent-registry](../spec.md) "Define a curated config-file allowlist per type") for `claude_code` MUST be exactly: `settings.json`, `settings.local.json`, `.claude.json` under the key `global`, `CLAUDE.md` under the key `instructions`, and the `agents/` directory entry under the key `subagents`. `CLAUDE.md` is human-authored instructions and its key says so; the agent's own written memory is its own, which Coffer neither lists nor reads. No surface lists or previews these files: the allowlist is the internal security boundary for the MCP entries Coffer reads and removes and for Coffer's own writes, and a person edits the files in their own editor.

The `global` file MUST be the one Claude Code itself reads for the agent's config directory: `~/.claude.json`, beside the directory, when `config_dir` is the default `~/.claude`; `<config_dir>/.claude.json`, inside it, for any other `config_dir`. Claude Code run with `CLAUDE_CONFIG_DIR` set keeps `.claude.json` inside that directory and never reads `~/.claude.json` — observed on Claude Code 2.1.281, where `claude mcp add -s user` under `CLAUDE_CONFIG_DIR=<dir>` wrote `<dir>/.claude.json` and `claude mcp get` did not see a server kept in `$HOME/.claude.json`. Every reader of that file resolves it this one way, with no fallback to the other location: the MCP install of "Install Coffer's MCP entry into Claude Code's .claude.json", the entry listing of "Read MCP entries from both Claude Code config files" and the model source of "Read additionalModelOptionsCache without writing it".

#### Scenario: resolve .claude.json inside a custom config directory
- **GIVEN** a `claude_code` agent registered with a `config_dir` other than `~/.claude`, and a `.claude.json` both inside that directory and at `~/.claude.json`
- **WHEN** the user lists its MCP entries and installs Coffer's MCP
- **THEN** the `global` entry's path is `<config_dir>/.claude.json`, the listed `global` MCP entries are the ones in that file, and the `coffer` entry is written into that file
- **AND** `~/.claude.json` is byte-identical before and after

### Requirement: Install Coffer's MCP entry into Claude Code's .claude.json
The `McpInjectionSpec` [agent-registry](../spec.md) "Install Coffer's MCP server into an agent in one action" installs through MUST write `mcpServers.coffer` in the agent's `global` file — `~/.claude.json` for the default config directory, `<config_dir>/.claude.json` for a custom one, per "Allowlist exactly the files Claude Code reads" — a command-map entry whose `command` is the resolved absolute shim path and whose `args` carry `--agent-uid <uid>`. Because the whole JSON document is reserialized on write, the backup of [agent-registry](../spec.md) "Back up and compare-and-swap every write Coffer makes to an agent's config" is what makes that diff recoverable. The MCP-entry target of the unified reconciler MUST read and repair an agent's entry only in that agent's own `global` file: a `coffer` entry in a file the agent does not read is not the agent's entry, and the target neither moves it nor installs one on its account.

#### Scenario: install Coffer's MCP into an agent
- **GIVEN** a registered `claude_code` agent and a resolvable `coffer-mcp-shim` binary
- **WHEN** the user installs Coffer's MCP
- **THEN** a `coffer` entry is written into `~/.claude.json` `mcpServers` with `command` set to the absolute shim path, the prior file is backed up under `~/.coffer/config-backups/`, an `agent_mcp_installed` audit entry is recorded, and install status reports `installed=true`

### Requirement: Read MCP entries from both Claude Code config files
The entries [agent-registry](../spec.md) "List the MCP entries in the agent's own config files" lists MUST be parsed from BOTH the `global` file's `mcpServers` (`.claude.json`, located per "Allowlist exactly the files Claude Code reads") and `settings.json` `mcpServers`, each entry labelled with the file it came from — verified on a real machine, user-scope MCP servers live in the first and may also appear in the second. The format carries no per-entry enabled flag, so `enabled` is not reported for this type and there is nothing for Coffer to toggle.

#### Scenario: list MCP entries from both Claude Code config files
- **GIVEN** a registered `claude_code` agent with one MCP entry in `~/.claude.json` and another in `settings.json`
- **WHEN** the user lists the agent's MCP entries
- **THEN** both entries are returned, each labelled with the file it came from
- **AND** neither entry reports an `enabled` flag

### Requirement: Require the source file for a name carried by both files
A name present in both source files MUST be listed twice, once per file. A remove ([agent-registry](../spec.md) "Remove a direct MCP entry from its source file") or adopt ([agent-registry](../spec.md) "Adopt a direct MCP entry into Coffer") request MUST therefore carry the source file; a request that does not, for a name carried by both, is rejected as ambiguous rather than guessing which file to edit.

#### Scenario: reject an ambiguous MCP entry removal without a source
- **GIVEN** a registered `claude_code` agent whose `~/.claude.json` and `settings.json` both carry an MCP entry of the same name
- **WHEN** the user removes that entry without naming its source file
- **THEN** the request is rejected as ambiguous
- **AND** both files are unchanged

### Requirement: Offer the Claude Code CLI's own model aliases
The first catalogue source of [agent-registry](../spec.md) "Read the model catalogue back from the installed agent" for this type MUST be the CLI's own embedded **alias table**. The ids are the aliases the CLI itself accepts, and each label is the display name of the model that alias resolves to on a first-party account, so a release that moves an alias relabels the picker on its own. Both halves come from one embedded blob, located structurally; an anchor that stops matching MUST cost this source entirely rather than falling back to anything Coffer wrote down. The reason is entitlement: the versioned catalog is cumulative and account-blind, nothing on the machine says which of its models a given account may run, and the CLI's own picker offers the aliases and resolves each against the account at turn time. With the alias table unreachable the catalogue still answers from the remaining sources.

#### Scenario: offer the embedded aliases and nothing when the table is missing
- **GIVEN** a `claude` binary whose embedded bundle carries the alias table
- **WHEN** the alias source is read
- **THEN** each entry's id is an alias the CLI accepts, labelled with the display name of the model it resolves to
- **AND** a binary whose bundle lacks the alias table contributes no entries at all

### Requirement: Read additionalModelOptionsCache without writing it
The native-config source of [agent-registry](../spec.md) "Contribute models from the type's native config read-only" for this type MUST be `additionalModelOptionsCache` in the agent's `.claude.json` — `~/.claude.json` for the default config directory, `<config_dir>/.claude.json` for a custom one, the single location "Allowlist exactly the files Claude Code reads" resolves, with no fallback to the other — which contributes the account's own extra options. It MUST be read only. It is Claude Code's own CACHE of a field from its API response, so anything Coffer wrote into it would be clobbered, and stale entries in it are read as they are; for this type the Coffer-side surfaces stay the only places a model is chosen, because Claude Code has no catalogue file Coffer may own.

#### Scenario: read the account's extra model options from ~/.claude.json
- **GIVEN** a `~/.claude.json` whose `additionalModelOptionsCache` lists an extra model option
- **WHEN** the native-config source is read
- **THEN** that option is returned as a catalogue entry
- **AND** `~/.claude.json` is byte-identical before and after

#### Scenario: read the extra model options from a custom config directory's .claude.json
- **GIVEN** a custom Claude Code config directory whose `.claude.json` lists extra model options, and a `~/.claude.json` listing different ones
- **WHEN** the native-config source is read for that directory
- **THEN** the options returned are the ones in `<config_dir>/.claude.json`
- **AND** none of `~/.claude.json`'s options are returned

### Requirement: Rename and delete Claude Code sessions through the Agent SDK
The native session source of [agent-registry](../spec.md) "Rename and delete a native session through the agent" for this type MUST change a session only through the Claude Agent SDK — `rename_session` and `delete_session` — and never by parsing or editing session files. The listing comes from the channel conversation index
([agent-registry](../spec.md) "List an agent's channel conversations with title and search"), not from the SDK's local session listing. The SDK finds sessions through `CLAUDE_CONFIG_DIR`: when the agent's config directory is not `~/.claude`, the adapter MUST set that variable to it for the call, under a module lock, and restore it after; the calls block on disk, so each runs in a worker thread, off the request path. An SDK error maps to a malformed id (`NATIVE_SESSION_INVALID`) or an unknown session (`NATIVE_SESSION_NOT_FOUND`).

#### Scenario: rename and delete go through the SDK
- **GIVEN** a registered `claude_code` agent with a session, one registered with a custom config directory and one with the default
- **WHEN** the session is renamed and then deleted through the agent
- **THEN** `rename_session` and `delete_session` are called with the session id and no session file is edited by Coffer
- **AND** the custom directory's call runs with `CLAUDE_CONFIG_DIR` set to it and the variable is restored afterwards, while the default directory's call leaves it unset
