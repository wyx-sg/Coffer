# Coffer Drops Activity, Overview and the Agent Config Tabs

**Status**: Accepted
**Date**: 2026-12-18
**Deciders**: Yuxing Wu
**Related**: [Audit Every Change With Its Actor, Log Every Invocation, Prune Per Table](audit-and-retention.md), [Record Tool Call Content, Masked Where the Secrets Are Known and Cut at 16 KB](record-tool-call-content-redacted-and-bounded.md), [The Sidebar Is Grouped by What the Person Comes to Do](sidebar-grouped-by-what-the-person-comes-to-do.md), [Writing Agent-Native Config Safely](writing-agent-native-config-safely.md), [Coffer Runs No Scheduled Tasks and Keeps No Command-Line Tool List](coffer-runs-no-scheduled-tasks-and-keeps-no-cli-tool-list.md), [Coffer Keeps No Memory Layer of Its Own](coffer-keeps-no-memory-layer-of-its-own.md), spec web-ui "Group the sidebar by what the user comes to do", spec agent-registry "Offer every agent operation over REST and on the Agents page", architecture [observability](../../docs-site/architecture/observability.md)

## Context

Several shipped surfaces rebuilt views or controls an agent already owns, and
carried routes, pages, query code and tests of their own:

- **Activity** (`/activity`) gathered the audit log, the MCP invocation log
  and the daemon log into four tabs (Everything, Changes, Tool calls, Daemon
  log) with filters, a record drawer and a "new" pill. Its readers were
  `GET /api/v1/audit`, `GET /api/v1/daemon/logs`, the aggregate
  `GET /api/v1/mcp/invocations` and `GET /api/v1/mcp/invocations/{id}`, and the
  CLI `coffer log audit`, `coffer log daemon`, `coffer log call` and bare
  `coffer log mcp`.
- **Overview** (`/`) was the landing page: health tiles, a "Needs you" list,
  recent activity and a first-run panel. Attention items are also shown as
  page banners, in the desktop menu bar and through `coffer attention`; the
  landing page duplicated them and made `/` a page of its own.
- **The agent detail page** had Hooks, Config files and Plugins tabs (six tabs
  in the strip and Plugins behind More), with REST routes
  `/api/v1/agents/{uid}/config-files*`, `/hooks*`, `/plugins*` and the CLI
  `coffer agent config-files`, `coffer agent hooks`, `coffer agent plugin`.
  Plugins also had a machine-descriptor inventory and a sync schema. Each
  agent product already shows and edits its own hooks, config files and
  plugins in its own app or CLI; Coffer's copies duplicated that and added
  writers into files it does not own.

The records themselves are not redundant. The audit log is product data that
drives per-resource history, retention and correlation; `mcp_invocations`
serves each MCP server's Calls view, the gateway's usage tiering and eval
capture; the daemon log is where errors are diagnosed. They must keep being
written even when no global page reads them.

## Options Considered

### Option A — Remove the pages and tabs, keep the writes and the per-page readers (chosen)

Delete the Activity and Overview pages, their sidebar entries, their dead
components, hooks, routes and i18n namespaces, and the `GET /api/v1/audit`,
`/api/v1/daemon/logs` and aggregate `/api/v1/mcp/invocations` routes. Trim
`coffer log` to `coffer log mcp --server <name-or-uid>` over the remaining
per-server invocation route. `/` redirects to `/agents` (`LANDING_PATH`);
the agent detail page keeps four tabs — Overview, Skills, MCP servers and
Sessions — with removed addresses opening Overview.

Delete the agent Hooks, Config files and Plugins tabs and their routes and CLI
commands. Keep the internal writers and safeguards those features used:
`ConfigFileStore`, the config-file allowlist, atomic writes, backups and
compare-and-swap for Coffer's own MCP install, direct MCP entry adoption/removal
and provider projection, and the one-time cleanup of the retired memory hook.
Remove the plugin inventory from the sync machine descriptor; old plugin files
and vault state stay inert on disk.

Keep the writes: `audit_log` rows, `mcp_invocations` rows (with masked,
bounded content), and the daemon log file (format, rotation and
`coffer path logs`) all continue. Keep the per-server invocation route
`GET /api/v1/resources/mcp_server/{uid}/invocations` and its filters/paging,
the attention list (`GET /api/v1/attention`, ignore routes, `coffer attention`),
and the banners/menu bar that consume it.

- **Pros.** Removes three pages' worth of global readers, filters, paging,
  drawers and tests, plus three agent tabs and their config/plugin/hook
  writers. The sidebar returns to ten entries in five groups with one
  experimental feature (`knowledge`); the agent page shows only what Coffer
  owns. Writes stay available for retention, per-resource history and
  per-server diagnostics without paying for a second UI.
- **Cons.** A person can no longer browse all changes or all tool calls in one
  screen; audit inspection needs `runs.db` or a future reader, and tool calls
  are read per server. Per-call content has no route reader until one is added
  again. Hooks, config files and plugins are managed in each agent's own tool.
- **Why it wins.** It follows the "not a second agent" and lean principles:
  the agent owns its config, hooks and plugins; the per-server page already
  shows what a server's calls did; and a global record browser duplicated
  information users reach where they act.

### Option B — Keep Activity and Overview but drop only some tabs

Remove the per-call drawer or the daemon log tab, or fold Overview into a
dashboard card on Agents.

- **Pro:** some global reading stays available with less code removed.
- **Cons.** Still keeps global audit/invocation routes, their filters, paging,
  live refresh, and a landing page that competes with Agents. Folding Overview
  into Agents moves the same health-tile code onto another page.
- **Why it loses.** The cost is the reader and its contract, not one tab.

### Option C — Remove the records too

Delete the audit log, invocation log and daemon log writers with their
readers.

- **Pros:** smaller database and no dead record tables.
- **Cons.** Breaks per-resource history, retention, correlation, usage
  tiering, eval capture and diagnosis of daemon errors; the records serve
  real non-UI readers.
- **Why it loses.** The write side is cheap and load-bearing; only the global
  read surfaces are the duplication.

### Option D — Keep the agent config tabs and remove only Activity/Overview

- **Pro:** less disruption to agent pages.
- **Cons.** Keeps three tabs that read and write files owned by each agent,
  plus plugin/hook/config routes, CLI commands and the sync plugin inventory.
- **Why it loses.** The same duplication argument applies to every config
  tab: the agent's own app is the place to manage them.

## Decision

Option A. Coffer ships no Activity page, no Overview landing page, and no agent
Hooks, Config files or Plugins tabs. Audit, MCP invocation and daemon log
writes remain; the per-server invocation route and `coffer log mcp --server`
remain the only log readers, alongside the attention list for what needs the
person. `/` opens Agents; the agent page has four tabs. Internal config
writers, the allowlist, backups and retired-hook cleanup stay; plugin inventory
is gone from sync descriptors and old files stay inert.

## Consequences

- `GET /api/v1/audit`, `GET /api/v1/daemon/logs`, aggregate
  `GET /api/v1/mcp/invocations` and `/api/v1/mcp/invocations/{id}`, and the
  agent config-files/hooks/plugins routes are gone, with the errors only they
  raised (`INVOCATION_NOT_FOUND`, `MCP_ENTRY_NOT_EDITABLE`, `PLUGIN_*`).
  `CONFIG_FILE_NOT_ALLOWED`, `CONFIG_FILE_FORMAT_INVALID` and
  `CONFIG_FILE_STALE` stay because the internal writers use them.
- `coffer log` has one command: `coffer log mcp --server <name-or-uid>` with
  its status, since, limit, cursor, trace and agent filters. `coffer attention`
  and `coffer path logs` remain.
- Historical audit event types for config files, plugins, CLIs and memory stay
  in the vocabulary so old rows keep their names; dead frontend activity,
  audit and i18n namespaces are removed.
- The sidebar holds ten entries (Agents, Model providers, Conversations,
  Channels, MCP servers, Custom tools, Skills, Knowledge, Secrets, Sync), and
  Settings remains a modal in the footer; `/agents` is the landing page
  ([The Sidebar Is Grouped by What the Person Comes to Do](sidebar-grouped-by-what-the-person-comes-to-do.md)).
- Old bookmarks to `/activity` show the not-found page; `/agents/<type>/config`,
  `/hooks` and `/plugins` open the agent's Overview.
- Enforced by spec web-ui "Group the sidebar by what the user comes to do"
  and spec agent-registry "Offer every agent operation over REST and on the
  Agents page"; the spec, API contracts, CLI reference and docs site drop the
  removed surfaces.
