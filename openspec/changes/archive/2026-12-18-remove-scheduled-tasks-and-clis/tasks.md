# Tasks

## 1. Backend removal — scheduled tasks

- [x] 1.1 Delete the scheduled-task domain, application, infrastructure, HTTP and CLI modules and their tests; remove the resource kind, scheduler wiring, attention source and retention entry from the app and composition roots; delete leftover local `scheduled_task` resource records once at startup with one log line each and warnings that never block boot
- [x] 1.2 Remove `scheduled_tasks` from the experimental-feature registry and add it to `RETIRED_FEATURES`; update feature-gate tests and the daemon status feature map assertions
- [x] 1.3 Add migration `0157_drop_scheduled_task_runs` with a reversible downgrade and a migration test

## 2. Backend removal — CLIs

- [x] 2.1 Delete the CLI requirement, tool, handoff, attention, routes, wiring, schemas and CLI command group modules; remove the `/api/v1/clis` wiring, `cli-tools` state area, resource task group and `task`/`cli` help entries
- [x] 2.2 Strip command parsing from `requires:` and the skill read model's `requires` field while keeping secrets, tools, `requires_declared`, the Requires tab and the conformance prompt updated; move missing-secret attention to a skill attention source
- [x] 2.3 Remove the CLI section from the coffer-guide skill asset and update guide/rendering tests; keep MCP launcher requirements on the MCP server page with the CLIs link removed
- [x] 2.4 Remove CLI error codes and dead references; update the removed-commands gate and CLI coverage/doc-reference scripts

## 3. Contracts and specs

- [x] 3.1 Regenerate contracts and frontend API types; verify `/api/v1/scheduled-tasks`, `/api/v1/clis` and `SkillRequirementOut` are gone and existing routes still have owners
- [x] 3.2 Update the main specs directly (`skip_specs: true`): experimental-features, daemon, skill-manager, web-ui, resource-framework, vault-sync, knowledge, channels, chat and agent-registry, plus the channels and skill-manager data models and the scheduled-tasks spec deletion
- [x] 3.3 Archive the change, retire the scheduled-tasks spec, rename scenarios that cannot be expressed in a delta, and run spec citation/acceptance validation

## 4. Frontend removal

- [x] 4.1 Delete ScheduledTasksPage, ClisPage, their components, API helpers, hooks, formatters, tests and fixtures; remove routes and navigation entries; keep historical audit labels and the scheduled_task kind label
- [x] 4.2 Remove scheduled tasks and CLIs from palette, Overview tiles/attention, feature gates, Features tab, i18n and Settings/About tests; update sidebar and router tests to twelve entries and one feature
- [x] 4.3 Remove commands from the Skill Requires tab, banners, library attention and skill status; update tests and fixtures accordingly
- [x] 4.4 Delete e2e specs, docs-shot and visual baseline entries for CLIs and Scheduled tasks; update visual route list

## 5. Docs and ADR

- [x] 5.1 Add the ADR recording the removal and superseded pointers; update `docs/decisions/README.md`; update `.agents/`, `AGENTS.md` and architecture references (en/zh)
- [x] 5.2 Delete `guides/clis`, `guides/scheduled-tasks`, `architecture/skill-requirements`, `reference/cli/task` and their Chinese pages and screenshots; update sidebar, guide index and all architecture/reference/guide mentions in both languages
- [x] 5.3 Update `README.md` and `README.zh-CN.md` capability matrix/diagram and feature lists; update `docs-site/architecture/principles.md` and its Chinese twin
- [x] 5.4 Run `make docs-reference` and `make contracts`; verify docs build/locale checks pass. Note the Claude Design canvas boards as an open item (reported to the user)

## 6. Verify

- [x] 6.1 Run `make verify` (plus `make docs-build` and e2e where runnable) and fix all failures
