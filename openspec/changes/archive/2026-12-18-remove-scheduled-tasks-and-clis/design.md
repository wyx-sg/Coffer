# Design

## Context

Coffer v1 ships scheduled tasks as an experimental feature (`scheduled_task` kind, scheduler worker, task routes, `coffer task`, a page and a run history table) and CLIs as the command-line tool inventory (skill `requires:` commands, enabled stdio MCP launchers, hand-added tools, `git`; `/api/v1/clis`, `coffer cli`, a page, an attention source and the CLI catalogue in the coffer-guide skill). See the archived changes that added them and the ADRs they produced. Both are removed in this change, leaving Coffer's remaining surfaces: agents, model providers, conversations, channels, MCP servers, custom tools, skills, knowledge, secrets, activity, sync — twelve sidebar entries and one experimental feature (`knowledge`).

## Goals / Non-Goals

**Goals:**
- Remove every route, command, resource kind, page, component, worker, attention item, guide sentence, spec requirement and doc reference of both features in one change.
- Keep user data that already exists on disk: scheduled-task prompt folders, anchors and `cli-tools` state documents are ignored and never deleted; leftover local `scheduled_task` resource records are removed once at startup.
- Keep the remaining skill declarations working: `requires.secrets`, `requires.tools`, `requires_declared`, the Requires tab and the missing-secret attention item.
- Keep the MCP server page's own launcher and secret requirements, without any link to a CLIs page.

**Non-Goals:**
- Replacing scheduled tasks with anything: agents keep their own automations; a prompt can always be sent to a channel or run in a terminal.
- Replacing the CLIs inventory: agents check commands with `command -v` themselves.
- Migrating or deleting scheduled-task prompt folders, anchors, the retired CLI vault document or `local/cli-paths.json`.

## Decisions

### Remove both features outright; keep data inert
Scheduled tasks and the CLIs page are surface-level add-ons whose work an agent or the person's own tools already do. No compatibility aliases, no hidden route, no flags. The `scheduled_task_runs` table is dropped by migration `0157` (downgrade recreates the empty schema, rows are not restored) and its retention policy row is forgotten by the existing retired-policy cleanup. Leftover local `scheduled_task` resource records under `~/.coffer/local/resources/scheduled_task/` are deleted once at startup by the retired-layer cleanup, one log line per removed record and a warning on failure that does not block startup; the step is idempotent. Task prompt folders, anchors, the vault's old `state/cli-tools/tools.json` and `local/cli-paths.json` stay where they are; an unknown state area is kept inert by validation, so nothing else is deleted.

### Keep the skill read model's remaining declaration fields
`requires:` remains a declaration of the secrets and tools a skill needs; the `requires` commands field and `SkillRequirementOut` go. A legacy list form or a `commands:` key is accepted as a declaration with no secrets or tools (so `requires_declared` stays true for old skills) and is not surfaced. `SkillRequiresTab` keeps the Secrets, Tools and Skills groups; the Requires tab empty/unknown states stay.

### Move missing-secret reporting to a skill attention source
`CliAttentionSource` emitted both CLI items and `skill_missing_secret` items. With CLIs gone, the missing-secret logic moves to a `SkillAttentionSource` (kind `skill`) reading the same declared secrets from each master `SKILL.md`; its items, reason code, action and acceptance test are unchanged. The agent hand-off prompts stay in the domain renderer; unused CLI hand-off paths are removed.

### Keep MCP launcher requirements on the MCP page
`ServerRequirements` still reports a stdio server's launcher (`found`/`not_found`) and secret rows; only its link to `/clis/<command>` and spec wording that named the CLIs page are removed.

### Scheduled tasks feature retirement
`domain/features.py` removes `scheduled_tasks` from the registry and adds a `RetiredFeature(key="scheduled_tasks")` entry so a machine's stored `daemon-config.json` switch is stripped at the next start with the existing lifecycle step. `knowledge` stays the sole experimental feature; Settings → Features lists it alone, and the sidebar has no Scheduled tasks entry.

### CLI removal keeps historical audit labels
Activity rows are forever: `cli_tool_added`, `cli_tool_edited`, `cli_tool_removed` labels and the `scheduled_task` resource-kind label stay in the audit and i18n tables, even though no new rows are recorded.

### Docs, ADRs and canvases
The removal supersedes the scheduled-task ADRs and the CLI-login ADR with a new ADR that records the decision and reversal cost; old ADRs remain as history with a superseded pointer. The docs site and README pairs are rewritten in both languages. Claude Design canvases live outside the repository; the Capabilities, Run and Foundations boards must be redrawn to drop CLIs and Scheduled tasks and this is reported as an open item.

## Risks / Trade-offs

- [A user's scheduled task stops firing after upgrade] → The feature was experimental and off until switched on; its files stay on disk, and the channel or terminal still runs any prompt.
- [Old skills with `requires: [gh]` or `requires: {commands: [...]}`] → They remain valid and undeclared-vs-declared semantics hold; only the commands list is no longer shown.
- [Old `state/cli-tools/tools.json` or `local/resources/scheduled_task/*.json` files] → Leftover `local/resources/scheduled_task/` records are deleted once at startup (warnings never block startup); the retired CLI state files stay inert on disk.
- [A missing `git` no longer has the Overview CLI item] → The daemon's setup state and the Sync page's git-missing card still block and explain it; vault history cannot start without git anyway.
- [Twelve sidebar entries vs canvas/README counts] → Update the web-ui spec assertions, sidebar tests, docs and mention the canvas as an open item.

## Migration Plan

1. Ship the code, spec, contract and doc removal with migration `0157`.
2. First start after upgrading: migration drops `scheduled_task_runs`; the retired-policy cleanup forgets its retention policy; the feature lifecycle removes any stored `scheduled_tasks` switch; and the retired-layer cleanup deletes leftover local `scheduled_task` resource records.
3. Rollback: restore the previous build; the dropped run history rows and deleted local task records are not restored (the table is recreated empty on downgrade), scheduled-task prompt folders and anchors on disk remain available to the old build, and the `scheduled_tasks` switch must be switched on again if it was stored.
