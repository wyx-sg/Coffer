# Coffer Runs No Scheduled Tasks and Keeps No Command-Line Tool List

**Status**: Accepted
**Date**: 2026-12-18
**Deciders**: Yuxing Wu
**Related**: [A Scheduled Task Is a Prompt on a Schedule](automation-is-a-scheduled-prompt.md) (superseded by this decision), [A Scheduled Task's Prompt Is a File in Its Own Folder](a-scheduled-task-s-prompt-is-a-file-in-its-own-folder.md) (superseded by this decision), [A Scheduled Task's Slots Are Counted From an Anchor, and a Missed Run Is Caught Up Within Seven Days](a-missed-run-is-caught-up-within-seven-days.md) (superseded by this decision), [Agents Check CLI Versions and Logins Themselves; Coffer Only Looks Commands Up](agents-check-cli-logins-themselves.md) (superseded by this decision), [Coffer Keeps No Memory Layer of Its Own; Notes Worth Sharing Go in a Knowledge Collection](coffer-keeps-no-memory-layer-of-its-own.md), [Coffer Drops Activity, Overview and the Agent Config Tabs](coffer-drops-activity-overview-and-agent-config-tabs.md), [Principles](../../docs-site/architecture/principles.md), spec web-ui "Keep the sidebar to its ten entries", spec experimental-features "Declare the experimental features in one registry", spec skill-manager "Declare the secrets a skill requires", spec skill-manager "Declare the tools a skill requires"

## Context

Two shipped features rebuilt things a coding agent already does for itself, against the principle that Coffer is **not a second agent** ([Principles](../../docs-site/architecture/principles.md#not-a-second-agent)):

- **Scheduled tasks** started a prompt on a schedule. The `scheduled_tasks` experimental feature owned a `scheduled_task` resource kind, the `/api/v1/scheduled-tasks` routes, the `coffer task` command group, the Scheduled tasks page and sidebar entry, a scheduler worker, `local/scheduled-task-anchors.json`, task prompt folders under `~/.coffer/content/workspace/scheduled-tasks/<uid>/`, and a `scheduled_task_runs` table in `runs.db`. Each agent already has its own automations and scheduled runs — Claude Code Desktop scheduled tasks, Codex automations, OpenCode schedules — and already owns the session and permissions those runs use.
- **CLIs** kept an inventory of command-line tools. The CLIs page and sidebar entry, `/api/v1/clis`, `coffer cli`, the `cli-tools` vault state document (`state/cli-tools/tools.json`), `local/cli-paths.json`, the `SkillOut.requires` (`SkillRequirementOut`) field, the `requires:` command declarations, the `cli_missing` attention item, the CLIs area tile, palette objects and the CLI catalogue in the `coffer-guide` skill all tracked whether a command was installed, which version it was and whether it was logged in. An agent checks the commands it runs on its own machine when it needs them; Coffer keeping a list beside it duplicates that check and adds a page, attention items and state to maintain. MCP servers still need their own launcher and secret requirements, and those belong on the MCP server's page because the server's command is what needs them.

The features also carried a real upkeep cost. Scheduled tasks needed a worker, a scheduler with catch-up semantics, a history table and a feature switch. CLIs needed a state document, a local path map, a second kind of attention item, a page and a guide section, all for facts the agents discover themselves. Removing both left ten sidebar pages after Overview and Activity were later removed: agents, model providers, conversations, channels, MCP servers, custom tools, skills, knowledge, secrets and sync, with one experimental feature, `knowledge`.

## Options Considered

### Option A — Remove both features completely (chosen)

Delete the scheduled tasks feature and the CLIs feature and every surface, command, route, state document, table and attention item that exists only for them. Keep what remains useful: skills still declare the secrets and tools they need (`requires: {secrets: [...], tools: [...]}`), MCP servers still report their launcher and secret requirements on their own page, and old audit labels stay in the vocabulary so past audit rows keep their names.

- **Pros.** Removes surfaces that duplicate each agent's own automations and command checks. The sidebar is ten entries and the experimental registry has one feature, `knowledge`. There is one fewer background worker, one fewer local state document, one fewer run-history table and no CLI attention source to feed. The code, specs and docs stop carrying a second way to schedule turns or look up commands.
- **Cons.** A person who used Coffer to schedule a cross-agent prompt must move that prompt to their agent's own automation or run it manually. Skills with a `requires:` command list lose the display of whether those commands are installed; the list is accepted as a declaration and ignored so old skills stay valid.
- **Why it wins.** It follows the principle directly. Agents already schedule their own runs and check their own commands, so Coffer's versions add maintenance without adding a capability. Keeping a prompt runner or a command inventory would mean continuing to rebuild what agents do.

### Option B — Keep one feature and fold the other in

Keep scheduled tasks as a Run page or fold it into workflows, and fold the CLI list into the Skills Requires tab; or keep CLIs as a small section on Skills and remove scheduled tasks.

- **Pros.** Smaller removal than Option A; a person who relies on one feature keeps some of it, and folding CLIs into Skills removes the separate page.
- **Cons.** Folding CLIs into Skills still needs the state document, path map, lookup, attention and re-check actions behind a tab that has nowhere to install or log in, so it keeps the duplication in a smaller place. Keeping scheduled tasks still leaves a prompt runner and scheduler that duplicates each agent's own automations, plus a feature switch and run history. Either way a second scheduling or command-lookup mechanism survives inside another surface.
- **Why it loses.** The duplication is the problem, not the page count. Folding a feature into another page hides the cost instead of removing it.

### Option C — Keep both with changes

Keep scheduled tasks but simplify its catch-up and scheduling rules, and keep CLIs but only check that commands exist (the earlier state after agents checked versions and logins themselves), or move both behind one consolidated page.

- **Pros.** Less disruption for existing users and no migration removing a table.
- **Cons.** The scheduler worker, scheduler anchors, task folders, run-history table and feature switch remain to maintain even when simplified. The CLI state document, path map, `requires:` command parsing, attention item and page remain for facts an agent can check at the moment it runs the command. Consolidating pages reduces sidebar entries but not the code, routes, state or attention sources behind them.
- **Why it loses.** Simplifying the internals does not answer why Coffer duplicates the agent's own scheduling and command checks.

### Option D — Keep both as they are

Leave the two features and their switches, pages and commands untouched.

- **Pros.** No removal work and no behavior change for anyone using them.
- **Cons.** Keeps two surfaces that conflict with the "Not a second agent" principle, two experimental entries in the registry and the sidebar growth that came with them, plus a scheduler and CLI inventory that need tests, docs and maintenance for capabilities agents already provide.
- **Why it loses.** It leaves the duplication this decision exists to remove and keeps paying its cost.

## Decision

Option A. Coffer runs no scheduled tasks and keeps no command-line tool list.

**Scheduled tasks are removed.**

- The Scheduled tasks page, its sidebar entry, `/api/v1/scheduled-tasks`, the `coffer task` command group, the scheduler worker, the `scheduled_task` resource kind, `local/scheduled-task-anchors.json` and the `~/.coffer/content/workspace/scheduled-tasks/<uid>/` handling are deleted. The whole `scheduled-tasks` spec is retired.
- The `scheduled_tasks` experimental feature is removed from the registry and becomes a retired feature, so its saved switch is cleaned from `daemon-config.json` at startup. The registry names only `knowledge`.
- Migration 0157 drops the `scheduled_task_runs` table. Its rows are not restored; the downgrade path creates an empty table.
- Leftover local `scheduled_task` resource records under `~/.coffer/local/resources/scheduled_task/` are deleted once at startup, one log line per removed record, with a failure logged as a warning that never blocks startup. Task prompt folders, anchors and the retired CLI state files are left untouched and ignored.
- The scheduled-task ADRs are superseded by this decision; the principle that Coffer is not a second agent now states no scheduled prompt runner.

**CLIs are removed.**

- The CLIs page and its `/clis` sidebar entry, `/api/v1/clis`, the `coffer cli` command group, `cli-tools` vault state document validation, skill `requires:` command parsing, `SkillOut.requires` (`SkillRequirementOut`), the `cli_missing` attention item, the CLIs area tile, CLIs palette objects, `state/cli-tools/tools.json` and `local/cli-paths.json` handling are deleted. The `coffer-guide` skill no longer names `coffer cli list`.
- Skills keep declaring only `requires: {secrets: [...], tools: [...]}`. The list form of `requires:` and the legacy `commands:` key are accepted as a declaration and ignored, and `requires_declared` stays true when a `requires:` key is present. The skill Requires tab has three groups: Secrets, Tools and Skills.
- MCP servers keep reporting launcher and secret requirements on their own page, without a link to a removed CLIs page. The missing-launcher hand-off stays there.
- The command-line tool ADR is superseded by this decision; installing and checking commands is the agent's or the person's job.

**History keeps its names.** The old audit labels `cli_tool_*` and historical kind labels remain in the audit vocabulary so rows written by an earlier build keep their names.

**The sidebar and features are smaller.** The sidebar has ten entries: Agents (Agents, Model providers); Conversations, Channels; MCP servers, Custom tools, Skills; Knowledge; Secrets, Sync. One experimental feature remains: `knowledge`.

## Consequences

- **Less to maintain.** One scheduler worker, one run-history table, one local anchors file, one vault state document, one local path map, one attention source and two pages and command groups leave the codebase, docs and specs. The experimental registry holds one entry and Settings → Features lists Knowledge alone.
- **Existing files stay on disk and are ignored, except leftover local task records.** Task prompt folders, anchors, `state/cli-tools/tools.json` and `local/cli-paths.json` are not read or rewritten by this build. Leftover `local/resources/scheduled_task/` records are deleted once at startup. They can also be deleted by hand; nothing new writes them.
- **Skill declarations stay backward compatible.** Old skills with `requires: [gh]` or `requires: {commands: [...]}` still count as declared and still import and deliver; their command entries are simply not surfaced. Secrets and tools continue to be checked as before.
- **Run history is dropped.** Migration 0157 removes `scheduled_task_runs` and does not restore its rows. A downgrade creates an empty table, so an older build starts with no past scheduled task runs while its task definitions and prompt folders, left untouched, remain visible.
- **Rollback is a code revert.** The scheduled tasks and CLIs code can be restored by reverting this change; task prompt folders, anchors and both CLI state files were left in place so a previous build can read them again, while the dropped run history and deleted local task records are not restored.
- **Enforced in specs and code.** Spec experimental-features names only `knowledge`; spec web-ui keeps the sidebar to its ten entries; spec skill-manager declares only secrets and tools under `requires:`. The retired `scheduled_tasks` key and the removed surfaces are covered by the removal change's tests.
