# Proposal

## Why

Coffer v1 still carries several surfaces that duplicate what an agent's own tools and the remaining pages do: a separate Activity page for audit, tool-call and daemon-log records; an Overview landing page that summarizes the same pages; per-agent Hooks, Config files and Plugins tabs that expose files the person and agent can already inspect themselves; and local-session listing and launch on top of the channel conversations the agent now owns. Cursor and DeepSeek Harness each add a full agent type with their own MCP shape, skill folder, chat command and session store while the remaining four types cover the workflows Coffer supports.

This change deletes those surfaces and both agent types end-to-end — UI, REST, CLI, services, sync inventory, specs, contracts, docs, tests, e2e and baselines — while keeping the durable records Coffer writes: the audit log, MCP invocation log, daemon log file and config backups. Conversations and sessions become channel-only, and the app lands on Agents with ten sidebar entries.

## What Changes

- **BREAKING**: the Activity page is removed with its REST read routes (`/api/v1/audit`, `/api/v1/daemon/logs`, aggregate `/api/v1/mcp/invocations`, `/api/v1/mcp/invocations/{id}` and error `INVOCATION_NOT_FOUND`) and CLI log readers other than `coffer log mcp --server ...`. Audit writes, invocation recording and retention, daemon log writes and `coffer path logs`, the per-server `GET /api/v1/resources/mcp_server/{uid}/invocations`, and `coffer attention` remain.
- **BREAKING**: the Overview landing page is removed. `/` lands on `/agents`; the sidebar has ten entries (Agents, Model providers, Conversations, Channels, MCP servers, Custom tools, Skills, Knowledge, Secrets, Sync) and `knowledge` is the sole experimental feature. Attention items, ignores and the desktop menu-bar attention still work without the Overview page.
- **BREAKING**: agent Hooks, Config files and Plugins are removed end-to-end — tabs, REST routes, CLI commands, services, domain/infrastructure, plugin inventory in sync descriptors, tests and docs. The agent page keeps four tabs (Overview, Skills, MCP servers, Sessions); internal config writers/backups, MCP entry handling (with `McpEntry.source_path`), retired-memory-hook cleanup and allowlist safety remain.
- **BREAKING**: conversations and agent sessions list channel-originated conversations only. The `This Mac` source filter, local `New conversation` dialog/launch, local native-session aggregation, unavailable-agent list, fallback/snapshot listing and blank-session terminal launch are removed. `GET /api/v1/agent-sessions` and `GET /api/v1/agents/{uid}/sessions` list the channel conversation index; `NativeSessionService` only renames and deletes through the agent; existing agent-native session files on disk are left untouched.
- **BREAKING**: Cursor (`cursor`) and DeepSeek Harness (`deepseek_harness`) agent support is removed: descriptors, allowlists, projections, drivers, terminal programs, MCP/Cordis/YAML-only abstractions (`mcp_cordis`, `McpEntryNotEditable`/`MCP_ENTRY_NOT_EDITABLE`), session sources, tests, child specs, ADRs, CI matrix legs, docs and visual baselines. Supported types are `claude_code`, `codex`, `antigravity` and `opencode`; generic DeepSeek provider/model support and unrelated Cursor pagination/editor names stay. Local agent records of the removed types (plus leftover local `scheduled_task` records) and Coffer's own Cursor leftovers are removed once at startup, one log line per record, with failures logged as warnings that do not block startup; Coffer's Cursor `coffer` MCP entry is removed after a backup and every other entry stays, and only skill links under `~/.cursor/skills` targeting Coffer's skill stores are removed.
- The specs are edited directly (`skip_specs: true`) and the removed agent child specs are deleted. Claude Design canvas boards covering the changed screens remain an external open item.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `web-ui`: ten-entry sidebar, `/` lands on Agents, Overview and Activity pages removed, agent detail four tabs and no Hooks/Config files/Plugins, server header offers no Activity link, Conversations channel-only.
- `chat`: channel-only conversation listing, no local New conversation or native-session listing, remaining one-shot command is OpenCode, removed Cursor/DeepSeek turn requirements.
- `daemon`: no daemon log read route/tail or CLI reader, terminal blank-session launch refused (exactly one of resume or prompt required), removed Cursor/DeepSeek terminal commands.
- `resource-framework`: audit/invocation read routes and log CLI subcommands removed except per-server `coffer log mcp`, audit writes/retention and trace correlation remain; cursor/count requirements bind to live surfaces.
- `agent-registry`: exactly four agent types (delete cursor and deepseek-harness child specs); local records of retired types and leftover local scheduled-task records are retired once at startup; Hooks/Config files/Plugins routes, commands, requirements and tabs removed; sessions list channel conversations and rename/delete through the agent; sync inventory carries agents only.
- `mcp-gateway`: aggregate invocation timeline/detail routes and invocation-detail CLI removed; per-server invocation log and content recording remain; YAML/Cordis and non-editable entry rules removed.
- `provider-switching`: Antigravity is the only supported type without a provider projection; Cursor/DeepSeek agent references removed; generic DeepSeek provider examples stay.
- `secret`: secret-use distinction stays in audit rows; Overview-page wording replaced by the attention list/banners that remain.
- `skill-manager`: shared-folder examples updated for the four remaining agent types after Cursor/DeepSeek removal; removed surfaces are no longer cited.
- `vault-sync`: machine descriptor plugins and plugin inventory removed; descriptors carry only agents (`type`, `name`); a plugin inventory no longer arrives on sync.
- `vault-storage`: removed agent/plugin/preview references updated where the state model names them.
- `channels`: Cursor/DeepSeek examples and removed-surface references updated; channel conversations still work.
- `knowledge`: `coffer log` guidance matches the remaining CLI, removed agent/surface references updated.
- `internal-engine` / `experimental-features` / `desktop-app`: references to removed pages, routes, agent types and the ten-entry sidebar updated; knowledge remains the sole feature.
- Deleted capabilities: `agent-registry/cursor`, `agent-registry/deepseek-harness` (folders removed when archived).

## Impact

- Backend: delete Activity/Overview read routes (`audit_routes`, `daemon_log_routes`, `daemon_log_handoff`, `log_page`, aggregate invocation routes/errors), agent config-file/hooks/plugin routes and services/domain/infrastructure, plugin inventory in sync, session listing fallback/snapshot/indexed source, Cursor/DeepSeek drivers/descriptors/allowlists/MCP-Cordis code and terminal commands; rewrite session listing/service, terminal validation, MCP entry schema (`source_path`), sync descriptor/inventory, error maps and i18n backend key dump (`errorCodes` only). Existing disk data (agent-native session stores, old plugin/vault files, user Cursor content and Cursor/DeepSeek config/session files Coffer did not write) stays untouched.
- Contracts: regenerate all contracts and frontend OpenAPI types; removed endpoints and agent types disappear; `McpEntryOut.source_path` and channel-only session shape appear.
- Frontend: delete Activity and Overview pages/components/libs/hooks/tests, agent Hooks/Config files/Plugins tabs/components/tests, `NewConversationButton/Dialog`, Cursor assets/display code; rewrite Conversations, Agent Sessions, filter bar, navigation/router (ten entries, landing `/agents`), palette, links, MCP summaries, i18n locales and tests.
- Docs and ADRs: rewrite/delete ADRs, Activity guide, agent/support tables, architecture pages, CLI reference/coverage, error-code descriptions, README pair, conventions, e2e specs, visual baselines and docs shots for the new surfaces and four agent types; note external Claude Design canvases as an open item.
