# Data Model — Agent Registry

Entities, fields, relationships, and storage notes for the agent registry.
Builds on the kind-agnostic Resource framework from spec resource-framework — an agent is a
resource file, so spec agent-registry adds no table of its own. The `agent`
kind's storage class is `local` (`Kind.storage`): an agent names a config
directory on this disk, so its file is `~/.coffer/local/resources/agent/<name>.json`,
never committed and never synced.

## Domain entities (`backend/coffer/domain/agent/`)

### `AgentType` + the capability manifest (`domain/agent/types.py`, `domain/agent/descriptor.py`)

`AgentType` is a string-valued enum (`StrEnum`) — the stable identity (persisted
value + API contract + registration whitelist). Each value covers both the CLI
and the app/IDE form of that product, which share one config directory.

All _per-type behaviour_ lives in the **capability manifest**
(`domain/agent/descriptor.py`): `AGENT_DESCRIPTORS: dict[AgentType,
AgentDescriptor]`, one record per agent. `types.py` methods, `config_files_for`,
the MCP services, and auto-detect read this table (the enum's methods delegate
via a lazy import to keep the graph acyclic). **Adding an agent = adding one
enum value + one descriptor record** (plus a novel MCP entry renderer only when
the agent introduces a genuinely new shape).

| Value         | Display name | Default `config_dir` | MCP file / container / shape               |
| ------------- | ------------ | -------------------- | ------------------------------------------ |
| `claude_code` | Claude Code  | `~/.claude`          | `.claude.json` · `mcpServers` · map        |
| `codex`       | OpenAI Codex | `~/.codex`           | `config.toml` · `mcp_servers` · map        |
| `antigravity` | Antigravity  | `~/.gemini/config`   | `mcp_config.json` · `mcpServers` · map     |
| `opencode`    | OpenCode     | `~/.config/opencode` | `opencode.json` · `mcp` · command array    |

Skills are delivered to each type's resolved skill directory: `<config_dir>/skills` for Claude Code and Antigravity, and `~/.agents/skills` for Codex and OpenCode (Codex's older `<config_dir>/skills` is only scanned for compatibility, and OpenCode also reads `~/.claude/skills` on its own). `claude_desktop` (the separate Claude chat app) remains out of scope.

`AgentDescriptor` carries the per-type values: `type`, `display_name`,
`config_subpath`, `config_files` (allowlist builder), `mcp`
(`McpInjectionSpec | None`), `mcp_source_keys`, `skill_subpath`,
`skill_home_subpath` (`~/.agents/skills` for Codex and OpenCode),
`skill_also_reads` (`~/.claude/skills` for OpenCode), `home_env_var`
(`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `OPENCODE_CONFIG_DIR`), `hook_source_keys`
(the allowlist keys of the files used only by the one-time cleanup of Coffer's
retired memory hook: `settings` and `settings_local` for Claude Code, `hooks`
for Codex), `program` (`claude`, `codex`, `agy`, `opencode`), `app_bundle`
(`Antigravity.app`), `install_url`, `curated_list_replaces_builtin` (Codex), plus
`default_config_dir()`, `default_skill_dir()`, `skill_dirs_read()`,
`skill_dir_for(config_dir)` and `resolved_mcp_source_keys()`. It also names three
optional mechanism facets — `projection`, `driver`, `dependency_probe` — which
are `None` in the pure table and bound to their implementations at the composition
root into an `AgentCatalog` (`domain/agent/facets.py`; ADR
agent-mechanisms-are-optional-facets-on-the-descriptor). The projection facet
is a registry of `ProjectionEntry(asset, landing, config_key | subpath)` rows —
assets `mcp_server`, `skill`, `provider`; landings `user`,
`project`, `shared` — and the provider projections of Claude Code, Codex and
OpenCode all land at `user`; Antigravity has none. There is no per-type `enabled`
flag: discovery looks at every `AgentType`, and withdrawing a type means removing
it from the enum and the manifest. Each enum value still exposes:

- `display_name: str`
- `default_name() -> str` (the name of the type's one agent — underscores become hyphens, e.g. `claude_code` → `claude-code`; there is no other name an agent may carry)
- `config_dir() -> Path` (the type's standard config directory, computed per host platform — `~/.claude`, `~/.codex`, `~/.gemini/config` or `~/.config/opencode`; used when the user registers without an explicit `config_dir`)
- `default_skill_dir() -> Path` (the type's delivery directory: `<config_dir()>/skills` or `~/.agents/skills`)

### Detection (`domain/agent/detection.py`)

`DetectionState` is `installed_active` | `installed_never_run` | `config_only` |
`missing`, from `classify(ProgramInfo, config_dir_exists)`; `ProgramInfo` is
`{path | None, version | None}`, what the dependency probe found. Neither is
stored: candidates and the agent read model compute them per request.

The config-file allowlist resolves against the agent's resolved `config_dir`; the skills-delivery target does too for Claude Code and Antigravity, and is the shared `~/.agents/skills` for Codex and OpenCode.

### `AgentConfig` (`domain/agent/config.py`)

Pydantic v2 `BaseModel`. The kind-specific config schema registered with `ResourceService`.

| Field               | Type           | Notes                                                                                                                               |
| ------------------- | -------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `type`              | `AgentType`    | required; enum value                                                                                                                |
| `config_dir`        | `str \| None`  | optional absolute-path override, stored as a string (`~` expanded before the absolute-path check); `resolved_config_dir()` returns the `Path`, defaulting to `type.config_dir()` |
| `model`             | `str \| None`  | the model this agent runs on; `None` = the agent's own default (see "Carry the model binding on the agent record")                                                              |
| `tier_models`       | `dict \| None` | Claude Code only: `opus` / `sonnet` / `haiku` / `fable` → model id; an explicit null unbinds it                            |
| `connection_uid`    | `str \| None`  | the uid of the provider connection this agent runs on; `None` = the agent's own built-in login. Machine-local like the record (agents are filed under `local/`), so it never syncs. Written only by the provider switch operations, never by `PATCH /api/v1/agents/{uid}`; `AgentOut` reports it (see "Carry the connection an agent runs on on the agent record") |

Those are the whole schema — the model is `extra="forbid"` and declares nothing
else (no `wire_api`: Codex's `responses` is a fixed value the projection writes). The two model fields are the agent's own binding (see "Carry the model
binding on the agent record"): they live here because the model is chosen at the
point of use. Projecting them into an agent's native config is [spec
provider-switching](../provider-switching/spec.md)'s.

Skills are delivered to the type's resolved skill directory (`<config_dir>/skills`, or `~/.agents/skills` for Codex and OpenCode); the config-file allowlist resolves against `config_dir`. Only one agent may exist per resolved `config_dir`.

The `agent` kind has no on/off switch: it declares `toggleable=False`, so the generic enable/disable routes refuse it (`RESOURCE_NOT_TOGGLEABLE`) and an `enabled: false` left in `local/reach.json` by an earlier build reads as enabled. The agent record carries no skill-delivery policy of its own: which skills reach it is decided entirely by each skill's `enabled` flag and its agent scope (spec skill-manager, [ADR per-agent-resource-scope](../../../docs/decisions/per-agent-resource-scope.md)).

Validators:

- `config_dir` (when set) must be an absolute path; at registration the type's resolved skill delivery directory is auto-created, then the resolved `config_dir` must be an existing, writable directory.
- `config_dir` must not point inside a privileged location (checked by `assert_skill_dir_usable` in `application/agent/service.py`): `/etc`, `/bin`, `/sbin`, `/usr`, `/var`, `/sys`, `/proc`, `/root`, `/boot`, `/dev`, `/System`, `/Library/Application Support/Apple` (POSIX; matched at a path-component boundary on both the expanded and the resolved path, with macOS's `/private` prefix stripped, and `/var/folders/` carved out as usable) or `C:\Windows`, `C:\Program Files`, `C:\Program Files (x86)` (Windows).
- `model_config = ConfigDict(extra="forbid")` so unknown fields are rejected. The one exception is the retired `effort` key: a `mode="before"` validator drops it, so a vault file written before reasoning effort was removed still loads and loses the key on its next write.

### `ConfigFileFormat` + config-file allowlist (`domain/agent/config_files.py`)

Pure domain module (no I/O beyond `os.environ`-based path construction, same
pattern as `types.py`). Defines the curated set of config files each agent type
may expose to Coffer's own readers and writers. No surface lists, previews or
edits these files: the allowlist is the security boundary for the MCP-entry
handling (`spec_for` addresses a file by its stable key, never a caller-supplied
path) and for Coffer's own writers, which go through the store ("Back up and
compare-and-swap every write Coffer makes to an agent's config"). A person reads
and edits the files with their own tools.

`ConfigFileFormat` — `StrEnum` of `json`, `toml`, `markdown`.
Parsing helpers validate `json` with `json.loads`, `toml` with `tomllib.loads`.

`ConfigFileKind` — `StrEnum` of `file`, `directory`. A `directory` entry names a
directory of files rather than a single file; its `format` describes the CHILD
files.

`ConfigFileSpec` — frozen dataclass describing one allowlisted file:

| Field          | Type               | Notes                                                                    |
| -------------- | ------------------ | ------------------------------------------------------------------------ |
| `key`          | `str`              | stable identifier addressed by API/CLI (e.g. `settings`, `instructions`) |
| `display_name` | `str`              | human label (e.g. "User settings")                                       |
| `path`         | `Path`             | resolved absolute path (computed per host)                               |
| `format`       | `ConfigFileFormat` | format of the file (child-file format for directory entries)             |
| `kind`         | `ConfigFileKind`   | `file` (default) or `directory`                                          |

`config_files_for(agent_type, config_dir=None) -> tuple[ConfigFileSpec, ...]`
returns the curated allowlist, resolved against the agent's effective config
dir. Current set (the former `memory` key is renamed `instructions` — these
files are human-authored instructions, distinct from agent-written memory,
which is spec knowledge's domain):

| Agent         | `key`            | Path                               | Format     | Kind        |
| ------------- | ---------------- | ---------------------------------- | ---------- | ----------- |
| `claude_code` | `settings`       | `~/.claude/settings.json`          | `json`     | `file`      |
| `claude_code` | `settings_local` | `~/.claude/settings.local.json`    | `json`     | `file`      |
| `claude_code` | `global`         | `~/.claude.json`                   | `json`     | `file`      |
| `claude_code` | `instructions`   | `~/.claude/CLAUDE.md`              | `markdown` | `file`      |
| `claude_code` | `subagents`      | `~/.claude/agents/`                | `markdown` | `directory` |
| `codex`       | `config`         | `~/.codex/config.toml`             | `toml`     | `file`      |
| `codex`       | `instructions`   | `~/.codex/AGENTS.md`               | `markdown` | `file`      |
| `codex`       | `hooks`          | `~/.codex/hooks.json`              | `json`     | `file`      |
| `antigravity` | `mcp`            | `~/.gemini/config/mcp_config.json` | `json`     | `file`      |
| `antigravity` | `config`         | `~/.gemini/config/config.json`     | `json`     | `file`      |
| `antigravity` | `instructions`   | `~/.gemini/config/AGENTS.md`       | `markdown` | `file`      |
| `antigravity` | `rules`          | `~/.gemini/config/rules/`          | `markdown` | `directory` |
| `antigravity` | `hooks`          | `~/.gemini/config/hooks.json`      | `json`     | `file`      |
| `opencode`    | `config`         | `~/.config/opencode/opencode.json` | `json`     | `file`      |
| `opencode`    | `instructions`   | `~/.config/opencode/AGENTS.md`     | `markdown` | `file`      |

(Paths are shown for the default config dir. `global` is `~/.claude.json` for the default `~/.claude` and `<config_dir>/.claude.json` for any other `config_dir` — Claude Code run with `CLAUDE_CONFIG_DIR` keeps the file inside that directory and never reads the home one; spec agent-registry/claude-code "Allowlist exactly the files Claude Code reads". OpenCode's `config` entry resolves to `opencode.jsonc` when only that file exists.)

`~/.codex/auth.json` is deliberately excluded (secret/state, not a
hand-edited config). `~/.claude.json` is included (per product decision) and
protected by a timestamped backup under `~/.coffer/config-backups/` on every write.

`spec_for(agent_type, key) -> ConfigFileSpec` raises `ConfigFileNotAllowed`
when `key` is not in the type's allowlist.

### Directory Config Entry

An allowlisted entry with `kind=directory` names a directory of files (Claude
Code `subagents` at `~/.claude/agents/`, Antigravity `rules` at
`~/.gemini/config/rules/`); the directory on disk is the source of truth and is
never stored. `DirEntryInfo` is the frozen value object for one child file
(`relpath`, `path`, `size`, `modified_at`); the store retains its directory
listing helper, and no surface lists or opens config entries through it.

### MCP injection — orthogonal axes (`domain/agent/mcp_injection.py`, `mcp_install.py`)

MCP configuration varies across agents along **two independent axes**, captured
by `McpInjectionSpec` (held per agent in the manifest):

- **format** — `json` / `toml` — selects the parser/serializer (`json` stdlib, `toml` `tomlkit`).
- **shape** — `container_key` (the top-level table: `mcpServers`, `mcp_servers`, or OpenCode's `mcp` with its 2.x `mcp.servers` listing) + `entry_style` (`McpEntryStyle`): `COMMAND_MAP` (`{"command": shim, "args": ["--agent-uid", uid]}` — Claude Code, Codex and Antigravity; `entry_extras` add Antigravity's `timeoutSeconds` and Codex's turn-token/timeout fields) and `COMMAND_ARRAY` (`{"type": "local", "command": [shim, "--agent-uid", uid]}` — OpenCode).

`mcp_install.py` builds / detects / removes the `coffer` entry as pure text
transforms (no filesystem):

- `COFFER_SERVER_KEY = "coffer"`.
- `apply_install(fmt, text, shim_path, *, container_key=None, entry_style=COMMAND_MAP, agent_uid=None) -> str`
  — inserts/updates the `coffer` entry. `container_key` defaults per format
  (`default_container_key`); `agent_uid` is written as `--agent-uid <uid>` in the
  entry's `args` so the gateway can attribute the session. Idempotent.
- `apply_uninstall(fmt, text, *, container_key=None) -> str` — removes the
  `coffer` entry (no-op if absent).
- `is_installed` / `installed_command` (`*, container_key=None`) — presence /
  shim path (the latter handles both command-map and command-array shapes).

The MCP config file for each type is itself an allowlisted config file
(`global` for Claude Code, `config` for Codex and OpenCode, `mcp` for
Antigravity). The Coffer connection's `mcp` part writes to it via the
atomic-write/backup path described under `AgentMcpService`; its writes go
through the store's atomic-write + backup machinery with the fingerprint of what
was read, and no surface edits the file on the person's behalf.

## Storage

**No table of its own.** An agent is one resource file,
`~/.coffer/local/resources/agent/<name>.json` (spec resource-framework), with
its reach in `local/reach.json`. Both are machine-local: another machine's
agents are its own, discovered there. Discovery is read-only, with no
suppression list to persist.

**Config files and Coffer connection state are NOT persisted by Coffer** — the
agent's on-disk config files are the source of truth. Connection status is
derived by reading the relevant config files on demand.

**The agent inventory travels in the machine descriptor.** This machine's
descriptor (`vault/machines/<machine id>.json`, spec vault-sync) lists every
agent registered here by its type and name (`{type, name}`,
`AgentInventoryService` in `application/sync/inventory.py`). An inventory, not
a replicator: nothing on any machine writes an agent's configuration from it.

### Also written

- resource files with `kind: agent`, under `local/`.
- `audit_log` in `runs.db`: new event types (see below). No schema change.

## Audit event types added

Add to `AuditEventType` (`domain/audit.py`):

| Value                       | When emitted                                                                                        |
| --------------------------- | --------------------------------------------------------------------------------------------------- |
| `agent_mcp_installed`       | Coffer's MCP server entry was written into an agent's MCP config                                    |
| `agent_mcp_uninstalled`     | Coffer's MCP server entry was removed from an agent's MCP config                                    |

The workspace amendment adds:

| Value                       | When emitted                                                                    |
| --------------------------- | ------------------------------------------------------------------------------- |
| `agent_mcp_entry_removed`    | A direct MCP entry was removed from the agent's own config                      |
| `agent_mcp_entry_adopted`    | A direct MCP entry was adopted into a registered `mcp_server` resource          |

The lifecycle steps required by "Audit every agent lifecycle event" — registration, update, and removal — are emitted as the existing kind-agnostic `resource_created`, `resource_updated`, and `resource_deleted` events (each carrying the affected agent's `uid`). No `agent_*` duplicates are added for these; surfaces filter by `kind='agent'` plus the kind-agnostic event type. The enum values `agent_config_file_written`, `agent_config_file_deleted`, `agent_plugin_toggled` and `agent_plugin_uninstalled` stay so recorded historical rows still read, but nothing emits them any more: Coffer no longer exposes config-file editing or plugin management, and no surface writes or deletes a config file on the person's behalf. Disabling or re-enabling an agent through the kind-agnostic `POST /api/v1/resources/{uid}/disable|enable` is recorded as the kind-agnostic `resource_disabled` / `resource_enabled`; discovery is read-only and registers nothing, so it emits no audit event.

## Application service contracts (`backend/coffer/application/agent/`)

### `AgentService`

Every method is keyword-only and addresses an agent by its immutable `uid`
([A Resource's Identity Is the `uid` Inside Its File; Path and Name Are Location and Label](../../../docs/decisions/identity-is-the-uid-inside-the-file.md)).

| Method | Purpose |
| ------ | ------- |
| `register(*, agent_type, config_dir=None, create_config_dir=False, actor) -> Resource` | Build and validate `AgentConfig`; reject a second agent of the type with `AgentTypeRegistered` (→ 409 `AGENT_TYPE_REGISTERED`) and a second agent on the same resolved config dir with `AgentConfigDirRegistered` (→ 409 `AGENT_CONFIG_DIR_REGISTERED`); when `create_config_dir` (the route's finding that the type is `installed_never_run` and the directory is its standard one) create the missing directory after the privileged-path check; auto-create the type's resolved skill directory and validate it (`assert_skill_dir_usable`); then delegate to `ResourceService.register(kind='agent', name=agent_type.default_name(), ...)`. |
| `find_by_type(agent_type) -> Resource \| None` | The type's one agent, found by its name. |
| `resolve(ref) -> Resource` | The agent `ref` names: its type (`claude-code` or `claude_code`) or its uid; `ResourceNotFound` otherwise. The routers' `resolve_agent_path` dependency does the same for the `{uid}` path segment. |
| `list() -> list[Resource]` | Delegate to `ResourceService.list(kind='agent')`. |
| `get(uid) -> Resource` | Delegate to `ResourceService.get`. |
| `update_config_dir(*, uid, new_config_dir, actor) -> Resource` | Re-validate the merged config; only when the effective dir changes, check it is free, auto-create and check its resolved skill directory. Then `ResourceService.update_config` and, on a dir change, the config-dir-changed hook that re-delivers skills to the new location. |
| `set_model_binding(*, uid, model=None, tier_models=None, clear_tiers=False, actor) -> Resource` | The sole writer of the model binding ("Carry the model binding on the agent record"): `None` leaves a field unchanged, `clear_tiers` unbinds; the merged config is re-validated. |
| `remove(*, uid, actor) -> None` | Delete via `ResourceService.delete`. Removal is not permanent — there is no suppression list, so the agent re-appears as a discovery candidate on the next scan. |

### `AutoDetectService`

| Method | Purpose |
| --- | --- |
| `types() -> list[AgentTypeDetection]` | Read-only, one row per type in the bound catalogue: ask its dependency probe for the program and version, and look at its standard config directory plus the directory its environment variable (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `OPENCODE_CONFIG_DIR`) names in the daemon's environment. A registered type reports its agent's directory; any other reports the standard one unless only the environment's exists, with the other existing directory as `other_config_dir`. Registers nothing and writes nothing. Served by `GET /api/v1/agents/types`. |
| `discover() -> list[AgentTypeDetection]` | The rows of `types()` with no agent registered and either signal present — at most one candidate per type. NOT called on daemon startup; invoked on demand by `GET /api/v1/agents/candidates`. |
| `detect(agent_type, config_dir) -> AgentDetection` | The detection state and version of one agent at one directory — what the agent read model carries. |

`AgentTypeDetection` is a derived value object (not a stored entity, never
stored): what this machine holds of one supported type. Fields: `type`
(`AgentType`), `display_name`, `config_dir` (as a string), `standard_config_dir`,
`default_skill_dir` (`<config_dir>/skills`), `state` (`DetectionState`),
`version`, `uid` (the registered agent's, or `None`) and `other_config_dir`;
properties `name` (the type's `default_name()`), `addable` (not registered and
the program installed — `installed_never_run` included, `config_only` not) and
`is_candidate` (not registered and not `missing`).

A removed agent re-appears as a candidate on the next scan — there is no
suppression list.

### The folder picker's backend (spec daemon)

The picker of "Offer a folder picker for a custom config directory" is a
CONSUMER of the daemon's filesystem routes, not an owner of them. `POST
/api/v1/fs/pick-folder` opens the host's native directory dialog and `GET
/api/v1/fs/browse` is the in-app fallback when the host has no such tool; both,
with `POST /api/v1/fs/open`, `POST /api/v1/fs/reveal` and the installed-editor
enumeration behind the open-in-editor preference, are specified and implemented
by spec daemon. This spec models only what it does with the absolute path they
return: validate it per "Validate the config directory at registration" and
store it as `config_dir`. The `FolderPicker.tsx` frontend component is the
surface that calls them.

Coffer's own writers (connect, repair, MCP install and remove, provider projection, the reconciler and the retired-hook cleanup) call `ConfigFileStorePort.write_text_atomic` directly, passing the fingerprint of the text they read where they need the check, and each records its own audit event; a mismatch raises `ConfigFileStale` (409 `CONFIG_FILE_STALE`) ("Back up and compare-and-swap every write Coffer makes to an agent's config"). There is no config-file listing, preview or editing service.

### `AgentMcpService` (`application/agent/mcp_service.py`)

Installs/uninstalls Coffer's MCP entry by editing the agent's MCP config file
through the same store. Reuses `domain/agent/mcp_install.py`.

| Method                   | Purpose                                                                                                                                                                                                                                         |
| ------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `status(uid) -> McpInstallStatus`   | Read the agent's MCP config file; return `McpInstallStatus(installed, command)` from `is_installed` / `installed_command`.                                                                                                                       |
| `install(uid, *, actor) -> McpInstallStatus`   | Resolve the shim path (`COFFER_MCP_SHIM_PATH` → `shutil.which("coffer-mcp-shim")` → interpreter scripts dir → bundled fallback; raise `ShimNotFound` if none). `apply_install` with the agent's uid; atomic write + backup; audit `agent_mcp_installed`. Idempotent. |
| `uninstall(uid, *, actor) -> McpInstallStatus` | `apply_uninstall`; atomic write + backup; audit `agent_mcp_uninstalled`. No-op when absent (no write, no audit).                                                                                                                    |

`McpInstallStatus` is `(installed: bool, command: str | None)`. A type whose
descriptor declares no `McpInjectionSpec` raises `McpInstallUnsupported`
(→ 422). The service is not exposed on its own route: it is the `mcp` part of
the agent's Coffer connection, below.

### `AgentConnectionService` (`application/agent/connection_service.py`)

Connects an agent to Coffer, or disconnects it, by installing or removing each
**part** Coffer writes into the agent's own configuration ("Connect an agent to
Coffer in one action", "Report an agent's Coffer connection part by part",
"Disconnect an agent from Coffer"). A part is a `ConnectionPart` — a key,
`supports(agent_type)`, and `status` / `install` / `remove` by
agent uid — and owns its own atomic write, backup and audit event; the service
writes nothing itself and records no audit event of its own.

| Part          | Owner                                         | Applies when                          | Audit events                                            |
| ------------- | --------------------------------------------- | ------------------------------------- | ------------------------------------------------------- |
| `mcp`         | `AgentMcpService` (via `McpConnectionPart`)   | always (every type declares one)      | `agent_mcp_installed` / `agent_mcp_uninstalled`         |

| Method                                   | Purpose |
| ---------------------------------------- | ------- |
| `status(uid) -> ConnectionStatus`        | Each applicable part's `PartStatus(key, installed, detail)`, and a `state`: `connected` (all installed), `partial`, or `disconnected` (none). Read on demand, never stored. |
| `connect(uid, *, actor)`                 | (Re)install every applicable part, the `mcp` part first so a missing shim refuses before anything is written. |
| `disconnect(uid, *, actor)`              | Remove every part the type supports. |
| `connected_agents() -> list[str]`        | The uids of agents carrying the `mcp` entry — the ones Coffer treats as connected. Best-effort: an agent whose config file cannot be read is left out. |

Today the connection has one part, `mcp`, and Coffer installs no hook into an
agent. The service still takes a list of parts — the `mcp` part first, which the
constructor enforces — and `surfaces/http/agent_connection_wiring.py`
(`wire_agent_connection`) builds it over that one part. The HTTP shape is
`CofferConnectionOut` (`state`, `parts[]` of
`CofferConnectionPartOut(key, installed, detail)`).

## Workspace amendment — derived entities (never stored)

The MCP-entry facet operates on the agent's own config files; the files on disk
stay the source of truth and Coffer keeps no copy. The entity below is a
read-time projection, and the only writes it performs are the source-entry
removal and the adoption ("Adopt a direct MCP entry into Coffer") that owns it.

### Agent MCP Entry (`domain/agent/mcp_entries.py` — `McpEntry`)

One MCP server entry as configured in the agent's own file. Parsed from
Claude Code's `~/.claude.json` + `settings.json` `mcpServers` maps, Codex's
`config.toml` `[mcp_servers.*]` tables, Antigravity's `mcp_config.json`
`mcpServers` map and OpenCode's `opencode.json` `mcp` (1.x) or `mcp.servers`
(2.x) maps (pure text transforms; `tomlkit` preserves the user's TOML layout).

| Field              | Type             | Notes                                                                                                                                                            |
| ------------------ | ---------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`             | `str`            | entry key in the config file                                                                                                                                     |
| `source`           | `str`            | allowlist key of the file it came from (`global`/`settings`/`config`/`mcp`)                                                                                      |
| `source_path`      | `str`            | absolute path of the source file; filled by `AgentMcpEntryService.list_entries` and exposed as `source_path` on `McpEntryOut`                                    |
| `transport`        | `str`            | `stdio` or `http` (derived: `url` present or explicit remote type → `http`)                                                                                     |
| `command` / `args` | `str?` / `tuple` | stdio launch spec                                                                                                                                                |
| `env` / `headers`  | `dict[str,str]`  | `repr=False` — values may carry secrets; over HTTP only KEY NAMES leave the daemon (`env_keys`, `header_keys`, plus `secret_keys` flagging secret-looking names) |
| `url`              | `str \| None`    | http transport target                                                                                                                                            |
| `enabled`          | `bool \| None`   | per-entry flag where the format defines one (Codex TOML); `None` for JSON formats (Claude Code, Antigravity, OpenCode)                                         |
| `is_coffer`        | `bool`           | Coffer's own gateway entry — never adoptable                                                                                                                     |
| `matches_resource` | `str \| None`    | equivalent registered `mcp_server` resource, filled by the application layer                                                                                     |
| `legacy_sse`       | `bool`           | `"type": "sse"` — listed but neither adopted nor imported (fails `MCP_SSE_NOT_SUPPORTED`)                                                                       |
| `cwd`, `extra`, `raw` | values        | working directory, other entry keys, and the raw JSON-shaped entry whose secret values only leave through `redacted_config`                                     |

Companion helpers: `parse_entries`, `remove_entry` (retained solely for the
removal step of an adoption), `secret_env_keys`
(TOKEN/SECRET/PASSWORD/PASSWD/API_KEY/APIKEY/CREDENTIAL/AUTHORIZATION patterns,
applied to the entry's env and HTTP headers alike on adoption), and
`to_transport_config` (entry → `mcp_server` transport config with secret keys
moved to `secret_refs` for adoption). Malformed files raise
`AgentConfigParseError`, which the listing degrades to a `parse_errors` item
instead of failing the view (see "Degrade a facet to a parse-error state when
its config file is unparseable").

### `AgentMcpEntryService` (`application/agent/mcp_entry_service.py`)

| Method                                                                | Purpose                                                                                                                                                                                                                                                                     |
| --------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `list_entries(uid)`                                                  | Parse all MCP-bearing files of the agent's type (`resolved_mcp_source_keys`), fill each entry's `source_path`, mark `is_coffer` and `matches_resource`; collect per-file `parse_errors`.                                                                                  |
| `get_entry(uid, entry, source=None)`                                 | Read one direct entry in full (`McpEntryDetail(entry, path)`), addressed like remove/adopt; Coffer's own entry is refused.                                                                                                                                                 |
| `remove_entry(uid, entry, source=None, actor)`                       | Removal: edit only the entry's source file (`source` disambiguates when claude_code carries the name in both, else `McpEntrySourceAmbiguous`), atomic write + backup, drop any secret refs it owned, audit `agent_mcp_entry_removed`. Coffer's own entry is refused. |
| `adopt(uid, entry, source=None, new_name=None, secrets=None, actor)` | Adoption: secret-looking keys MUST map to secret refs (`AdoptSecretUnresolved` lists unresolved keys); register the `mcp_server` resource → verify it reads back → remove the source entry (atomic + backup; `source` disambiguates when claude_code carries the name in both files, else `McpEntrySourceAmbiguous`), with rollback on any later failure; audits `agent_mcp_entry_adopted`. Native YAML/Cordis rows do not exist: every supported type's entries are JSON or TOML. |

There is no `set_enabled`: a per-entry enable toggle was removed (see the note
in spec "List the MCP entries in the agent's own config files") because
claude_code's format has no such flag and codex's duplicates a switch its own UI
owns. Removal and adoption stay, because each is a write Coffer alone has a
reason to make. Both are exposed as `DELETE
/api/v1/agents/{uid}/mcp-entries/{entry}` and (adoption) `POST
/api/v1/agents/{uid}/mcp-entries/{entry}/adopt`, and from the agent's page.

### Sessions (`application/agent/agent_sessions_listing.py`, `application/agent/native_session_service.py`)

The listing is the channel conversation index: `AgentSessionsListing` delegates
`GET /api/v1/agent-sessions` and `GET /api/v1/agents/{uid}/sessions` to a
`ChannelConversationIndex` port (satisfied at the composition root by the chat
kind's `ChatChannelIndex` over `page_conversations`), returning `ListedSession`
rows (agent key, nullable `session_id`, title, cwd, created/activity times and a
`SessionConversation` carrying `conversation_id`, `running` and `SessionChannel`
binding). There is no local-session source, snapshot, fallback or unavailable
list. `NativeSessionService` only renames and deletes: it resolves the registered
agent to its type and config dir and calls the type's `NativeSessionSource`
(`ClaudeNativeSessions`, `CodexNativeSessions`, `OpenCodeNativeSessions`;
Antigravity has none and raises `UnsupportedAgentType`) — `rename` / `delete`
only, never listing. A `SessionConversations` port joins the gesture to the chat
kind: rename retitles a pointing conversation, delete cancels its turn and
removes its index row. Nothing here is audited, and nothing deletes
agent-native session files or stores on disk.

### `AgentModel` + `AgentModelCatalogueService` (`domain/agent/model_catalogue.py`, `application/agent/model_catalogue.py`)

Derived, never stored. One `AgentModel` is one entry of what an installed agent
can be put on (see "Serve each agent type's model catalogue from its one agent"): `id` (passed to
the agent verbatim), `label` and `description`.

| Method               | Purpose                                                                                                                                                                      |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `catalogue(agent_key)` | Ask each of that type's sources in picker order and concatenate what they answer. A source that raises, finds nothing, or no longer matches its anchor contributes nothing and the others still answer. Never raises. |
| `offered(agent_key)` | What a picker offers: the curated ids of the connection the agent runs on when it curates any, else `catalogue(agent_key)` — spec provider-switching "Serve one model list to every surface". |
| `suggest(agent_key)` | The plain ids of `offered()` — the list a channel's `/model` card presents. |

`GET /api/v1/agent-providers/{agent_key}/models` serves `offered()`; the route,
not the service, answers 404 for an unregistered `agent_key`.

The sources themselves live in `infrastructure/agent/` — one reader per source,
each named by the type's child spec (`claude_binary_models.py`
for agent-registry/claude-code, `codex_rpc_models.py` for
agent-registry/codex), behind `model_discovery.py`. Nothing here is written to
a database, to the vault, or to the agent: the catalogue is re-derived on every
request, which is the whole point of "Keep one source of truth for an agent's
models". What a PICKER is offered — the narrowing the agent's connection applies —
is spec provider-switching's read over this same service, not a second list.

### `ConfigFileStorePort` (Protocol, defined in `application/agent/config_store_port.py`)

Application-layer interface; concrete impl lives in
`infrastructure/agent/config_file_store.py` (Contract 4 — application must not
import infrastructure directly).

- `read_text(path) -> str | None` — `None` when the file does not exist.
- `write_text_atomic(path, text) -> None` — temp file + `os.replace`; if the
  target exists, copy it first to a new timestamped file in its own folder under
  `~/.coffer/config-backups/<name>-<hash>/` (`<name>.coffer-backup-<UTC time>`, one per write,
  nothing next to the file; the `config_backups` retention policy keeps each
  file's newest); create parent dirs as needed. The concrete store also accepts
  an `expected_fingerprint` check, raising `ConfigFileStale` (409
  `CONFIG_FILE_STALE`) when the file changed since it was read.
- `delete_with_backup(path) -> bool` — copy content to a timestamped backup (as a
  write does), then remove the file; `False` when
  already absent.
- `fingerprint(text: str | None) -> str` — sha256 hex digest backing the
  "Back up and compare-and-swap every write Coffer makes to an agent's config"
  check; `""` for a missing file (`None`).
- The concrete store also keeps `latest_backup(path)` — the newest backup of
  `path`, what an undo restores — and read-only preview/directory stat helpers
  that have no public route any more.

## Kind wiring (`backend/coffer/application/agent/kind.py`)

`make_agent_kind(...)` returns a `Kind` with:

- `name='agent'`
- `display_name='Agent'`
- `config_schema=AgentConfig`
- `on_delete=...` — cascade hook invoked by `ResourceService.delete` to call the **skill-side** binding cleanup (skill module provides the callback; agent kind does not import the skill module directly — the callback is passed to `make_agent_kind` at the composition root).
- `toggleable=False` — an agent has no on/off switch; the generic enable/disable routes refuse it.
- `generic_create_allowed=False` — the kind-agnostic `POST /api/v1/resources` refuses to create an agent; agents are registered only through `AgentService`, which validates the config directory.
- `name_from_config=agent_name_for`, `name_fixed=True`, `titled=False` — the name is the type's (`claude-code`, `codex`), fixed, and there is no title (spec agent-registry "Keep one agent per type, named by it").

## Composition root wiring

The agent kind is wired by `surfaces/http/agent_skill_wiring.py`
(`wire_agent_and_skill_kinds`), called from `surfaces/http/kind_wiring.py`;
the routers are mounted in `surfaces/http/routing.py`. Together they:

1. Build `AgentService` + `AutoDetectService`.
2. Build `AgentMcpService` + `AgentMcpEntryService` + `McpImportPlanner` +
   the native-session service over a `ConfigFileStore`, bind the
   `NativeSessionService` sources (`ClaudeNativeSessions`, `CodexNativeSessions`,
   `OpenCodeNativeSessions`) and build `AgentSessionsListing` over the chat
   kind's `ChatChannelIndex` once chat is wired.
3. Construct the `Kind` via `make_agent_kind(...)` with its `on_delete` hook.
4. Register it in the per-kind registry the kind-agnostic resource routes read.
5. Mount `agent_routes` (registry + candidates), `agent_connection_routes` (the
   Coffer connection, whose service `agent_connection_wiring` builds over the
   agent and MCP services once the kinds are wired), `agent_workspace_routes`
   (MCP entries), `agent_mcp_import_routes`, `agent_session_routes` (per-agent
   and all-agent channel conversations) and `agent_unmanaged_skill_routes`. The
   removed config-file, hooks and plugins routes are not mounted. The `/fs/*`
   routes the picker calls are mounted by spec daemon, not here.

Discovery is read-only and is **not** run on startup — no agent is ever
auto-registered. The user runs discovery on demand and confirms which
candidates to add.

The `on_delete` hook is bound to a callable supplied by the skill module (spec skill-manager), so that removing an agent triggers the skill-side binding cleanup before the resource file is deleted. Spec agent-registry owns the seam; spec skill-manager owns what it calls.

## Constraints summary

- At startup the retired-records cleanup deletes local agent resource files whose `config.type` is `cursor` or `deepseek_harness` before any surface lists agents, along with leftover local `scheduled_task` resource records; the runtime keeps no loading tolerance for the retired types. It also removes Coffer's own Cursor MCP entry in `~/.cursor/mcp.json` after a backup (keeping every other entry) and removes directory links under `~/.cursor/skills` that point into Coffer's skill stores, leaving user content untouched.

- All HTTP routes bind `127.0.0.1`, share `X-Coffer-Token` auth (per spec mcp-gateway).
- No new secret-store entries — `agent` config has no secrets. Each type's
  credential file is excluded from its allowlist and never read (see
  agent-registry/codex "Keep Codex's credential file out of the allowlist and
  report its MCP entries' enabled flag").
- There is no config-file listing, preview, editing, hooks or plugins route on
  any surface. MCP entries are addressed only by allowlisted `key` and entry
  name, never by a caller-supplied path. Coffer's own writes to an agent's
  config files — whichever files the type's child spec allowlists — are
  protected by an atomic write and a backup copy in Coffer's folder. No path
  outside the resolved allowlist entries is ever read or written.
