# Tasks

## 1. Backend — Activity and Overview read surfaces

- [x] 1.1 Remove `/api/v1/audit`, `/api/v1/daemon/logs`, aggregate `/api/v1/mcp/invocations`, `/api/v1/mcp/invocations/{id}` and `INVOCATION_NOT_FOUND`; keep audit writes/retention, daemon log file writing, per-server invocation route and `attention` routes/service
- [x] 1.2 Trim `coffer log` to `coffer log mcp --server ...` only; remove log audit/daemon/call readers and related schemas/handoff/paging modules; keep `coffer path logs` and `coffer attention`
- [x] 1.3 Update backend tests to read audit/invocation records from services/DB and per-server routes; keep correlation, retention and secret-use coverage without removed routes/CLI

## 2. Backend — agent tabs, local sessions, legacy agents

- [x] 2.1 Delete agent config-file/hooks/plugin routes, services, domain, infrastructure and CLI; keep `ConfigFileStore`/port, backups, MCP entry services, retired-memory-hook cleanup and allowlist safety; add `McpEntryOut.source_path`
- [x] 2.2 Remove plugin inventory from sync descriptors (`AgentInventory(type, name)` only) and `AgentInventoryService` plugin listing; remove `Plugin`, `SyncPluginOut`, `AgentPluginInventory`
- [x] 2.3 Rewrite session listing to channel-conversation index only; drop fallback/snapshot/indexed source/unavailable-agent list; keep `NativeSessionService` rename/delete adapters; make per-agent session routes channel-only with nullable `session_id` and null total
- [x] 2.4 Require exactly one of `resume`/`prompt` on `POST /api/v1/fs/terminal`; refuse blank launch
- [x] 2.5 Remove DeepSeek Harness and Cursor from descriptors, allowlists, providers, drivers, terminal commands, MCP/Cordis code, session mappings and errors; keep generic DeepSeek provider support; at startup delete retired local agent records and leftover scheduled-task records, remove Coffer's own Cursor MCP entry with a backup and Coffer-vault skill links, log each removal and warn without blocking startup
- [x] 2.6 Update unit/contract/integration tests, i18n backend key dump (`errorCodes` only) and error-code maps

## 3. Contracts, frontend and tests

- [x] 3.1 Regenerate all contracts and frontend generated types; verify removed routes/types are gone and new `source_path`/session shapes present
- [x] 3.2 Delete Activity/Overview pages, components, libs, hooks, tests and API helpers; update router/redirects/navigation to ten entries with `/` landing on `/agents`; update palette/links/attention usages/tests
- [x] 3.3 Delete agent Hooks/Config files/Plugins tabs/components/tests, `NewConversationButton/Dialog`, local-session UI, unavailable-agent UI; update Conversations and Agent Sessions to channel-only; update MCP entries path display and server banner actions
- [x] 3.4 Remove Cursor/DeepSeek UI display/brand/routes/paths/i18n/tests; clean dead locale keys; update surface/locale/backend-key tests and MCP/agent/conversation tests
- [x] 3.5 Run frontend typecheck, full vitest suite, lint/knip and fix regressions

## 4. Specs

- [x] 4.1 Update main specs directly (`skip_specs: true`): web-ui, chat, daemon, resource-framework, agent-registry (all children/data-model; delete cursor and deepseek-harness child specs), mcp-gateway, provider-switching, secret, skill-manager, vault-sync, vault-storage, channels, knowledge, internal-engine, experimental-features, desktop-app and affected data models
- [x] 4.2 Update acceptance markers and run `scripts/audit_acceptance.py`, `npx openspec validate --all --strict`, `scripts/check_spec_citations.py`, `scripts/check_file_sizes.py`, `scripts/check_error_codes_reference.py`

## 5. Docs, ADRs, e2e and baselines

- [x] 5.1 Rewrite/delete affected ADRs, README pair, `.agents/`, AGENTS/CONTRIBUTING, docs-site en/zh guides/architecture/start/reference and remove the Activity guide; rerun `make docs-reference`, `.venv/bin/python scripts/cli_coverage.py --write`, `make contracts` if needed
- [x] 5.2 Update e2e web/installed/docs/visual specs, delete stale visual baseline PNGs and stale docs shot assets, update CI agent-cli matrix removing Cursor/DeepSeek legs
- [x] 5.3 Run `make docs-build` (locale checks) and fix dead links/headings; note external Claude Design canvas boards as open item

## 6. Verify and archive

- [x] 6.1 Run `make verify` (and e2e/visual checks where runnable) and fix failures
- [x] 6.2 Archive this change under `openspec/changes/archive/2026-12-18-remove-activity-overview-agent-tabs-and-legacy-agents/` after all checks pass; commit and push branch
