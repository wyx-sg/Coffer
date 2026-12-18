# Design

## Context

Coffer's v1 UI exposed every record Coffer keeps through one Activity page and an Overview landing page that summarized all areas. Agents also exposed Hooks, Config files and Plugins tabs over each product's own files, Conversations merged local native sessions with channel conversations, and the app offered a local New conversation dialog that started a blank terminal session. Four agent descriptors handled Claude Code, Codex and Antigravity; Cursor, OpenCode and DeepSeek Harness were added later with per-type MCP shapes, skill folders, one-shot chat commands and session-store readers.

This change removes those v1 surfaces and the Cursor and DeepSeek Harness agent types while keeping the durable records and all remaining workflows. Conversations become channel-only, the app lands on Agents, and the sidebar has ten entries.

## Goals / Non-Goals

**Goals:**
- Remove Activity and Overview pages, agent Hooks/Config files/Plugins tabs, local-session capability, and Cursor/DeepSeek Harness support end-to-end: code, contracts, specs, docs, ADRs, tests, e2e and CI.
- Keep audit writes, MCP invocation recording (redacted bounded content), daemon log file writing/rotation, retention, config backups, internal config writers, MCP entry handling, retired-memory-hook cleanup and allowlist safety.
- Keep attention items and ignores for page banners, the desktop menu bar and `coffer attention`; no central Overview page is required.
- List only channel-originated conversations in `GET /api/v1/agent-sessions` and `GET /api/v1/agents/{uid}/sessions`, with native session files on disk untouched.
- Support exactly `claude_code`, `codex`, `antigravity` and `opencode`, keeping generic DeepSeek provider/model features and unrelated Cursor pagination/editor names.
- Remove local agent records of removed types (and leftover local scheduled-task records) plus Coffer's own Cursor leftovers once at startup, idempotently and without blocking startup on failure.

**Non-Goals:**
- Migrating or cleaning up old audit/invocation/daemon log data, plugin inventory state, agent-native session files, DeepSeek configuration, or any Cursor content Coffer did not write.
- Adding a replacement Activity/Overview/plugins/config-file management surface or a replacement local-session listing.
- Replacing Cursor or DeepSeek Harness with another agent type.
- Editing the external Claude Design canvases (reported as an open item).

## Decisions

### Remove read surfaces, keep the records
Audit entries, MCP invocation rows and daemon log files remain because lifecycle auditing, retention, secret-use provenance, invocation content recording and troubleshooting still rely on them. Only the surfaces that read them through Activity are removed: `/api/v1/audit`, `/api/v1/daemon/logs`, aggregate `/api/v1/mcp/invocations` and `/api/v1/mcp/invocations/{id}` (and `INVOCATION_NOT_FOUND`). Getting one server's history stays as `/api/v1/resources/mcp_server/{uid}/invocations` and `coffer log mcp --server ...`; `coffer log` keeps no other subcommands. `coffer path logs` still names the daemon log file, and the daemon log format/rotation stays tested without a REST reader.

Attention (`/api/v1/attention`, ignore routes, `coffer attention`) is kept because page banners, ignore ×, desktop menu bar and CLI use it independently of the removed Overview page.

### Landing on Agents and ten sidebar entries
`LANDING_PATH` is `/agents`; `/` redirects to `/agents`. The sidebar has ten entries in the existing groups: Agents and Model providers; Conversations and Channels; MCP servers, Custom tools and Skills; Knowledge; Secrets and Sync. Settings remains a modal and Usage a Model providers tab. The agent detail page's Overview tab remains; only the app-level Overview page is removed. The palette and nearest-page helper derive from the same navigation table.

### Conversations are channel conversations; local-session capability goes, files stay
The channel conversation index (`ChannelConversationIndex` in the chat kind) is the only listing. `AgentSessionsListing` delegates to it; `source` filters channel uids, `agent` filters agent keys and `q` matches title/cwd. Rows carry conversation id, nullable native `session_id` and channel binding; per-agent `total` is `null` and the all-agent response omits `total`. Removed: fallback/snapshot listing, indexed session source aggregator, unavailable-agent list, native store readers and the local `New conversation`/`This Mac` UI.

`NativeSessionService` keeps only `rename` and `delete` through per-type `NativeSessionSource` adapters (Claude Code, Codex, OpenCode). The files and stores agents keep are never purged by Coffer; only an explicit row Delete or rename calls the agent for that session. `POST /api/v1/fs/terminal` still serves resume and prompt hand-offs, but requires exactly one of `resume`/`prompt`; the blank-session launch is refused (`FsTerminalInvalid`).

### Agent tabs: keep four, remove Hooks/Config files/Plugins
The four tabs are Overview, Skills, MCP servers and Sessions, gated by the agent type's `features` list (`mcp`, `skills`, `provider`, `chat`, `sessions`; Antigravity has only MCP and skills). Removing the Hooks/Config files/Plugins tabs and their REST/CLI/services also removes plugin inventory from sync descriptors; machine descriptors publish only `AgentInventory(type, name)`. `McpEntry`/`McpEntryOut` gain `source_path` so MCP rows still show which agent file an entry comes from without a Config files tab. Config-file definitions/format guards and `ConfigFileStore` remain internally for MCP entry writes and provider projections; old audit enum values and `ConfigFileNotAllowed`/`ConfigFileFormatInvalid`/`ConfigFileStale` stay where internal writers use them.

### Remove Cursor and DeepSeek Harness; keep OpenCode
`AgentType` retains four values. Cursor and DeepSeek Harness go from descriptors, allowlists, provider projections, chat drivers, terminal commands, MCP injection/entries (including the YAML/Cordis-only branch and `mcp_cordis`), session sources, frontend display/icons/routes/connection-plan/folder paths, CI matrix, docs and baselines. OpenCode's one-shot chat command and MCP 1.x/2.x shapes remain. Generic DeepSeek provider presets/models and unrelated Cursor pagination/editor UI references are untouched. At startup, before serving requests, one idempotent cleanup deletes local `agent` records whose `config.type` is `cursor` or `deepseek_harness` and leftover local `scheduled_task` records, one log line each, catching each failure as a warning so startup never blocks; the runtime keeps no loading tolerance for the retired values. The same pass removes Coffer's own `coffer` MCP entry from `~/.cursor/mcp.json` through `ConfigFileStore` (backing the file up first and preserving every other entry) and unlinks directory links under `~/.cursor/skills` pointing into Coffer's skill stores, leaving user entries, links and folders alone.

### Specs, docs and canvases
Because this change deletes and renames many requirements and scenarios, main specs are edited directly with `skip_specs: true` and the change is archived in the same PR; `agent-registry/cursor` and `agent-registry/deepseek-harness` child spec folders are deleted. Contracts are regenerated, not hand-edited. Docs site/README pairs, ADRs, `.agents/`, e2e specs, visual baselines and docs shots are updated for ten entries, four agent types, removed guides/pages/tabs/commands and channel-only conversations. External Claude Design canvases (Shell/Overview, System/Activity, Agents tabs, Run conversations, Foundations if needed) cannot be edited here and are reported as an open item.

## Risks / Trade-offs

- [A user relied on Activity to inspect audit/invocation/daemon logs] → Records remain in `runs.db`/log files and can be inspected with SQLite/`coffer path logs`; per-server invocation history remains on the MCP server page and `coffer log mcp`. The removal is deliberate surface reduction.
- [Old plugin/config file/hooks UI functionality is gone] → Agent-native files remain plain files; MCP entries remain manageable in the MCP servers tab, and internal writers still back up/compare-and-swap their own config writes.
- [Local sessions no longer appear in Coffer] → Channel conversations remain listed; existing agent session files are untouched and can still be resumed from their agent directly. Conversations only originate from channels.
- [Removed agent types have existing local records or Cursor leftovers] → Startup deletes the retired local agent records and leftover local scheduled-task records, and removes only Coffer's own Cursor MCP entry (after backing up the file) and Coffer skill links; user Cursor content, other agents' configs and the master key stay untouched, and cleanup failures are warnings that do not stop the daemon.
- [Renaming or deleting scenarios could leave acceptance markers stale] → Update tests markers with the spec changes and run `scripts/audit_acceptance.py`/OpenSpec validation.
- [Screenshots/visual baselines and external design canvases no longer match] → Delete stale baselines for removed routes/tabs, regenerate docs shots where possible, and report the external canvas boards for follow-up.
