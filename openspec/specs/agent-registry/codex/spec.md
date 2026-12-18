# Agent Registry — Codex

## Purpose
This child of [`agent-registry`](../spec.md) says how the `codex` agent type realises each facet its parent defines: where its config directory is, which of its files Coffer may read and write and which it must never touch, the shape of the MCP entry Coffer installs, how its model catalogue is read back, and how its native sessions are renamed and deleted through the app-server. It is the prose reading of that type's one `AGENT_DESCRIPTORS` record — default config dir `~/.codex/`, its allowlist and secret exclusion, its injection spec and its catalogue sources. Everything the supported types share, and everything the parent assumes, lives in the parent and is not restated here.

"Codex" is the product: its CLI and its IDE form together, because they read one shared config directory. `config.toml` holds its MCP entries, configured models and internal-state tables; Coffer reads only the allowlisted files and writes only the entries and projections it manages, preserving the user's comments and key ordering. Skills are delivered into the shared `~/.agents/skills/` folder ([skill-manager](../../skill-manager/spec.md) "Deliver a skill as a directory link"); Codex also reads its older `<config_dir>/skills` location for backward compatibility, and Coffer scans both for unmanaged skills.

## Requirements

### Requirement: Locate Codex at ~/.codex
The `codex` type's standard config directory MUST be `~/.codex/`, which is the value `config_dir` defaults to under [agent-registry](../spec.md) "Validate agent configuration against the agent schema". That directory and the `codex` program on the agent's `PATH` MUST be the two signals of [agent-registry](../spec.md) "Detect an agent by its program and its config directory" — the version is what `codex --version` prints (`codex-cli 0.155.1`) — and [agent-registry](../spec.md) "Allow one agent per name and per config directory"'s one-agent-per-config-directory rule follows from it, and [agent-registry](../spec.md) "Keep one agent per type, named by it" makes Codex registrable once, at this directory unless the user chooses another. An overridden `config_dir` is the directory Codex is run against through its `CODEX_HOME` environment variable — the only way Codex reads a home other than `~/.codex`, and the root of its `config.toml`, `auth.json`, sessions and memories. Every Codex process Coffer itself starts for such an agent — a chat or channel turn, per [chat](../../chat/spec.md) "Run Claude Code and Codex as subprocess providers on the type's one agent", and the `model/list` probe of "Read Codex models from model/list and config.toml" — MUST carry `CODEX_HOME=<config_dir>`; for the default `~/.codex` the variable is left unset.

#### Scenario: discover Codex by its config directory
- **GIVEN** a home directory containing `~/.codex/`, the `codex` program on the agent's `PATH`, and no agent registered
- **WHEN** the user runs discovery
- **THEN** a `codex` candidate is reported in state `installed_active` whose `config_dir` is `~/.codex`
- **AND** a `codex` agent registered without a `config_dir` resolves to `~/.codex`

### Requirement: Keep Codex's credential file out of the allowlist and report its MCP entries' enabled flag
The curated allowlist ([agent-registry](../spec.md) "Define a curated config-file allowlist per type") for `codex` MUST be exactly: `config.toml` (format `toml`), `AGENTS.md` under the key `instructions`, and `hooks.json`. This type has no directory entry. `AGENTS.md` is human-authored instructions and its key says so; the agent's own written memory is memory's domain, not this file. `<config_dir>/auth.json` MUST never enter the allowlist or any facet's parse: it is a credential file, and neither the MCP-entry reader nor any other Coffer reader opens it. No surface lists or previews these files: the allowlist is the internal security boundary for the MCP entries Coffer reads and removes and for Coffer's own writes.

The entries [agent-registry](../spec.md) "List the MCP entries in the agent's own config files" lists MUST be parsed from `config.toml` `[mcp_servers.*]`, the one source file for this type. This format defines a per-entry `enabled` flag, so `enabled` MUST be reported for these entries — and MUST NOT be written: flipping it duplicates a switch Codex's own UI already owns, and the parent's refusal to toggle an entry's `enabled` flag is the rule this obeys.

#### Scenario: report the enabled flag of Codex MCP entries
- **GIVEN** a registered `codex` agent whose `config.toml` has one `[mcp_servers.*]` entry with `enabled = false` and one without the key
- **WHEN** the user lists the agent's MCP entries
- **THEN** both entries are labelled with `config.toml` as their source
- **AND** the first reports `enabled=false` and the second `enabled=true`

### Requirement: Install Coffer's MCP entry into config.toml preserving its layout
The `McpInjectionSpec` [agent-registry](../spec.md) "Install Coffer's MCP server into an agent in one action" installs through MUST write `[mcp_servers.coffer]` in `config.toml`, whose `command` is the resolved absolute shim path and whose `args` are `["--agent-uid", "<uid>"]` — the same command-map shape Claude Code's entry uses — together with the turn-token pass-through and long tool timeout the gateway requires. Edits to this file MUST preserve the user's comments and key ordering, which is why it is edited as TOML rather than reserialized.

#### Scenario: install Coffer's MCP into config.toml keeping the user's comments
- **GIVEN** a registered `codex` agent whose `config.toml` carries comments and other tables
- **WHEN** the user installs Coffer's MCP
- **THEN** `[mcp_servers.coffer]` is written with `command` set to the absolute shim path and `args` set to `--agent-uid` and the agent's uid
- **AND** the user's comments and the other tables are preserved

### Requirement: Read Codex models from model/list and config.toml
The catalogue sources of [agent-registry](../spec.md) "Read the model catalogue back from the installed agent" for this type MUST be Codex's own `model/list` app-server RPC, plus the models configured in `config.toml` as the native-config contribution of [agent-registry](../spec.md) "Contribute models from the type's native config read-only". The RPC is reachable only when the CLI is installed and authenticated, so it is one degradable source, never a precondition of the response: an unauthenticated or wedged agent answers nothing over RPC and costs exactly those entries. The RPC is asked of the Codex whose home is the agent's config directory ("Locate Codex at ~/.codex"), and its answer is held per config directory, never shared between two: two homes can be two logins.

#### Scenario: fall back to configured models when model/list answers nothing
- **GIVEN** a `codex` config directory whose `config.toml` names a model, and a Codex CLI whose `model/list` RPC cannot be reached
- **WHEN** the Codex catalogue sources are read in order
- **THEN** the configured model is offered
- **AND** no RPC entry appears and the read does not fail

#### Scenario: ask model/list of the agent's own Codex home
- **GIVEN** a `codex` agent registered with a `config_dir` other than `~/.codex`
- **WHEN** the Codex catalogue sources are read for it
- **THEN** the `model/list` app-server is started with `CODEX_HOME` set to that `config_dir`, the rest of the daemon's environment intact
- **AND** a probe for the default `~/.codex` starts with the environment untouched, and neither directory's answer is served for the other

### Requirement: Leave Codex's internal-state tables untouched
The internal-state tables this type keeps in `config.toml` — `[marketplaces.*]`, `[hooks.state.*]` and `[projects.*]` — are the Codex side of the parent's "internal state files are read as inputs and never written". Every write Coffer makes to that file MUST leave those tables byte-identical and preserve the user's comments and key ordering.

#### Scenario: keep internal-state tables byte-identical across every write
- **GIVEN** a registered `codex` agent whose `config.toml` carries `[marketplaces.*]`, `[hooks.state.*]` and `[projects.*]` tables beside a direct MCP entry
- **WHEN** Coffer installs its MCP and removes the MCP entry
- **THEN** after each write the text of those three tables is byte-identical to the original

### Requirement: Rename and delete Codex sessions through the app-server
The native session source of [agent-registry](../spec.md) "Rename and delete a native session through the agent" for this type MUST change a session (thread) only through a short-lived `codex app-server` — the transport the turns use — over JSON-RPC: `thread/name/set` for a rename and `thread/delete` for a delete. The listing comes from the channel conversation index
([agent-registry](../spec.md) "List an agent's channel conversations with title and search"), not from `thread/list`, and Coffer never edits a file under `sessions/`. Like every Codex process Coffer starts for an agent whose config directory is not `~/.codex`, the app-server MUST carry `CODEX_HOME=<config_dir>`; for the default directory the environment is left as the daemon's own. An RPC refusal about a missing thread maps to `NATIVE_SESSION_NOT_FOUND` (404), one about a thread another process is writing to maps to `NATIVE_SESSION_BUSY` (409), and a missing binary or timeout maps to an unavailable upstream.

#### Scenario: ask the app-server of the agent's own Codex home
- **GIVEN** a `codex` agent registered with a `config_dir` other than `~/.codex`
- **WHEN** its session is renamed through the agent
- **THEN** the app-server is started with `CODEX_HOME` set to that `config_dir`, and a rename for the default `~/.codex` starts with the environment untouched

#### Scenario: rename and delete go through the app-server
- **GIVEN** a registered `codex` agent with a session
- **WHEN** the session is renamed and then deleted
- **THEN** `thread/name/set` and `thread/delete` are called with the thread id, and no file under `sessions/` is edited by Coffer
