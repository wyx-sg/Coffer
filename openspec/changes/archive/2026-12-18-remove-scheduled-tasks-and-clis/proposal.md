# Proposal

## Why

Coffer v1 carries two surfaces nobody asks for and that each agent already does: scheduled tasks, and the list of command-line tools skills declare. Every agent has its own automations (and runs shell commands itself), and Coffer's own CLI list was checked, cached, handed off and shown on a page only to tell an agent which commands exist — which the agent can check with its own PATH. Both features cost a page, REST routes, CLI groups, an attention source, specs and docs, and scheduled tasks add an experimental feature switch and a background worker.

This change deletes both features from Coffer. The vault and history data they already hold are left inert on disk; the scheduled run table is dropped by a migration.

## What Changes

- **BREAKING**: the scheduled tasks feature is removed — the `scheduled_task` resource kind, `/api/v1/scheduled-tasks`, the `coffer task` command group, the `Scheduled tasks` page and navigation entry, the scheduler worker, the `scheduled_tasks` experimental feature (moved to the retired-features table so stored switches are cleaned up), the `scheduled_task_runs` table (dropped by migration 0157) and its retention policy, the run anchor file handling, the coffer-guide text if any, and the scheduled-tasks spec.
- **BREAKING**: the CLIs feature is removed — `/api/v1/clis`, the `coffer cli` command group, the `CLIs` page and navigation entry, the `cli-tools` vault state validation, the command-line requirement parsing from `requires:`, the `requires` (`SkillRequirementOut`) field of the skill read model, the CLI attention items (while missing-secret skill attention items remain), the CLIs area tile and palette objects, and the related spec requirements in `skill-manager`, `web-ui`, `resource-framework` and `vault-sync`.
- Skills keep declaring the secrets (`requires.secrets`) and tools (`requires.tools`) they need, and their Requires tab keeps listing secrets, tools and loaded skills.
- MCP servers keep reporting their launcher and secret requirements on their own page; the link from that row to the removed CLIs page is removed.
- The coffer-guide skill no longer names `coffer cli list`.
- Leftover local `scheduled_task` resource records under `~/.coffer/local/resources/scheduled_task/` are deleted once at startup by the retired-layer cleanup (one log line per removed record, failures warned without blocking startup). Scheduled-task prompt folders, anchors, the old `state/cli-tools/` and `local/cli-paths.json` files stay untouched and ignored by this build.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `scheduled-tasks`: every requirement is removed; the capability folder is deleted when the change is archived.
- `experimental-features`: the registry names only `knowledge`; `scheduled_tasks` joins the retired-features table; "Close the scheduled tasks feature's surfaces" is removed and the dependency scenarios name knowledge and channels only.
- `daemon`: the status `features` map names only `knowledge`.
- `skill-manager`: the command-declaration and CLIs requirements are removed; `requires:` still declares secrets and tools; skill review prompt, Requires tab and read model drop commands; missing-secret attention remains.
- `web-ui`: the sidebar loses Scheduled tasks and CLIs (twelve entries); the CLIs and Scheduled tasks pages, tiles, palette entries, labels and tabs lose them; Overview counts no CLIs area; the Skill Requires tab has secrets, tools and skills.
- `resource-framework`: the attention list carries no CLI items.
- `vault-sync`: a missing git is no longer reported through the CLIs item.
- `knowledge`: the coffer-guide skill carries no command-line tool catalogue.
- `mcp-gateway`: the server Requires row no longer links to the CLIs page.
- `channels`: scheduled-task resources, run history tables, anchors and workspace folder are removed from the data model; routes are removed from the contract.
- `chat`: the conversation deep-link requirement no longer cites scheduled runs.
- `agent-registry`: the turn picker note names channels, not scheduled tasks.
- `vault-storage`: the `cli-tools` state area is no longer validated.

## Impact

- Backend: delete `application/channel/schedule/`, the scheduled-task domain/infrastructure modules, `surfaces/http/schedule_routes.py` and `schedule_wiring.py`, `surfaces/cli/commands/scheduled_tasks.py`, `application/skill/cli_*.py`, `domain/skill/cli_*.py`, `infrastructure/skill/cli_tool_repo.py`, `surfaces/http/cli_*.py`, `surfaces/cli/cli_cmd.py` and `commands/clis.py`, and the skipped-feature wiring; rewrite `domain/features.py`, `domain/skill/requirements.py`, `domain/skill/tool_state.py`, `skill_requires_view.py`, `attention_wiring.py`, `agent_skill_wiring.py`, `app.py`, `routing.py`, retention and state rules; add migration `0157_drop_scheduled_task_runs`.
- Contracts: `channels`, `skill-manager`, `daemon` and `web-ui`-adjacent OpenAPI files are regenerated; `/api/v1/scheduled-tasks`, `/api/v1/clis` and `SkillRequirementOut` disappear; frontend generated types follow.
- Frontend: delete `pages/ScheduledTasksPage.tsx`, `pages/ClisPage.tsx`, `components/scheduled-tasks/`, `components/clis/`, `lib/api/scheduledTasks.ts`, `lib/api/clis.ts`, `lib/scheduledTasks/`, `lib/clis/`, `lib/hooks/useScheduledTasks.ts`, `lib/hooks/useClis.ts`; update navigation, router, palette, Overview, Features tab, Skills Requires tab and attention code; keep old `cli_tool_*` audit labels and the `scheduled_task` kind label so Activity reads past rows.
- Docs: delete the CLIs and scheduled-tasks guides, skill-requirements architecture page, CLI reference pages and screenshots in English and Chinese; update sidebar, guides index, architecture pages, README pair, conventions and ADR index; add an ADR recording the removal and mark the superseded ADRs. The Claude Design canvases (Capabilities, Run, Foundations) need the matching boards redrawn as an open item.
- Tests and e2e: delete the scheduled-task and CLIs test suites, e2e specs and visual baselines; update feature-gate, skill, overview, palette, contract and docs-shot tests.
