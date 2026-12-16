# Tasks

## 1. One-time startup steps

- [x] 1.1 Add the startup step that removes every `coffer memory session-start` hook entry from each registered agent's hook file (Claude Code `settings.json`, Codex `hooks.json`), backing the file up first and leaving the rest byte for byte; verify with a test marked `acceptance("agent-registry", "the retired memory hook is removed beside the agent's own hooks")`
- [x] 1.2 Add the startup step that moves `vault/memory/projects/**` into a `memory` (or next free `memory-N`) collection created from the `blank` template as one vault commit, or removes an empty hub; run it before the knowledge sweep's first round; verify with tests marked `acceptance("knowledge", "the memory hub becomes a collection")`, `acceptance("knowledge", "a taken name moves the hub to the next free one")` and `acceptance("knowledge", "an empty memory hub is removed without a collection")`
- [x] 1.3 Append a `docs/TODO.md` entry to delete both startup steps in a later release; verify the entry names both

## 2. Backend removal

- [x] 2.1 Delete `coffer/domain/memory/`, `coffer/application/memory/`, `coffer/infrastructure/memory/`, `coffer/infrastructure/platform/memory.py`, `coffer/surfaces/http/memory/`, `coffer/surfaces/http/memory_wiring.py`, `coffer/surfaces/cli/commands/memory.py` and their tests; verify `rg -l 'coffer\.(domain|application|infrastructure)\.memory|surfaces\.http\.memory' backend` finds nothing
- [x] 2.2 Remove the `SessionStart` hook place from agent records and the hook reconciler's memory target; verify the agent-registry tests pass and no agent record names a hook place
- [x] 2.3 Remove the memory text from chat and channel turns' prompt appends and `COFFER_MEMORY_IN_PROMPT`; verify the existing test marked `acceptance("chat", "a channel-driven turn carries the channel note and the model note")` passes with the new steps, and delete `test_memory_in_system_context.py`
- [x] 2.4 Remove `memory` from the experimental-feature registry, the status probe's `features` map and the uninstall path; verify the experimental-features and daemon acceptance tests for "the registry names the three experimental features", "memory off leaves knowledge and channels working", "knowledge off leaves memory and channels working" and the uninstall scenario pass with their new steps
- [x] 2.5 Remove the guide renderer's `when:memory` section and every memory line in `skill_assets/coffer-guide.md`; verify the rendered guide names no `coffer memory` command and the knowledge guide tests pass
- [x] 2.6 Remove the `memory` group from the CLI registry and `command_reasons.py`; verify `scripts/cli_coverage.py --check` and the resource-framework CLI-parity test pass
- [x] 2.7 Remove `memory/` from the vault layout's content folders and vault sync's applied paths; verify the vault-sync acceptance tests for "Withhold derived output in both halves" and "Apply knowledge and skill file changes" pass

## 3. Frontend removal

- [x] 3.1 Delete the Memory page, `components/memory/`, `lib/api/memory.ts`, `lib/api/memoryTypes.ts`, `lib/hooks/useMemory.ts` and `lib/memory/`, and the route and sidebar entry; keep the memory audit labels; verify `npm run typecheck` and `npm test` pass and the sidebar test counts fourteen entries
- [x] 3.2 Remove Memory from the Features tab and the Overview; verify the experimental-features Features-tab test lists `knowledge` and `scheduled_tasks`
- [x] 3.3 Remove `e2e/web/specs/shell_memory.spec.ts` and the Memory visual baselines (`memory-*.png`, `agent-memory-*.png`); verify the e2e and visual suites pass

## 4. Contracts and specs

- [x] 4.1 Run `make contracts` after the route removal; verify `openspec/specs/memory/contracts/api.openapi.yaml` is no longer generated, `frontend/src/lib/api/generated/memory.ts` is gone and the status probe schema has no `memory`
- [x] 4.2 Fix the memory mentions in main-spec prose the deltas do not carry: `knowledge` Purpose ("Knowledge is not memory"), `experimental-features` Purpose, `chat` Purpose, `channels` Purpose, `agent-registry` Purpose, `resource-framework` Purpose and the `web-ui` passages that list Memory; verify `rg -n '\.\./memory/spec\.md|Memory page|/api/v1/memory' openspec/specs` finds nothing
- [x] 4.3 After archiving, delete `openspec/specs/memory/` and rename the scenarios "the registry names the three experimental features", "memory off leaves knowledge and channels working" and "knowledge off leaves memory and channels working" in `experimental-features` together with their acceptance markers; verify `scripts/audit_acceptance.py` and `scripts/check_spec_citations.py` pass

## 5. Docs and design

- [x] 5.1 Write an ADR that supersedes `keep-memory-in-one-place-agents-write-themselves` and mark that ADR superseded; verify both link each other
- [x] 5.2 Delete `docs-site/guides/memory.md`, `docs-site/architecture/memory.md`, `docs-site/reference/cli/memory.md`, their `zh/` pages and the `home-memory` screenshots, and remove them from the sidebar config; add to the knowledge guide (English and Chinese) a short section on keeping notes about the developer and their projects in a collection; verify the docs-site build has no dead link
- [x] 5.3 Update the docs-site pages that mention memory (concepts, glossary, CLI reference, filesystem reference, daemon architecture, web-ui guide, providers guide, experimental-features guide) in both languages; verify `rg -il 'coffer memory|Memory page' docs-site` finds nothing
- [x] 5.4 Remove the Memory board from the Claude Design canvas and update the sidebar board to fourteen entries; verify the regenerated boards show no Memory entry

## 6. Verify and archive

- [ ] 6.1 Run `make verify`; it passes
- [x] 6.2 Run `npx openspec archive remove-memory --yes` in the same PR, then do 4.3; verify `npx openspec validate --all --strict` passes
