# Proposal

## Why

Since memory became files the agents write themselves (2026-11-20), no memory file was created on the owner's Mac, and the only edits were one afternoon's lines before a tidy: the one line the session-start hook prints loses to each agent's own memory, which Claude Code and Codex keep writing every day. The hub has been empty since a tidy on 2026-12-10. Coffer does not rebuild what agents already do, and what is worth sharing across agents and machines — who the developer is, a project's state — already has a home that agents do write: a knowledge collection, as `shopee-projects` shows. The memory layer is a page, an API, a command group, a feature switch, a hook in every agent and a section of the guide, kept for files nobody writes. This change removes it.

## What Changes

- **BREAKING**: the memory layer is removed — the Memory page and its sidebar entry, `/api/v1/memory`, the `coffer memory` command group, the `memory` experimental feature, the memory section of the coffer-guide skill, the memory tidy and its "Set up periodic tidy…" offer, and the memory format checks.
- **BREAKING**: Coffer installs no session-start hook in any agent, and Coffer's own turns (chat, channels, scheduled tasks) put no memory in their system prompt.
- At the first daemon start after upgrading, Coffer removes its `coffer memory session-start` hook from every registered agent, leaving the agent's own hooks and keys as they were.
- At the same start, when `vault/memory/` holds any file, Coffer creates a knowledge collection named `memory` from the `blank` template and moves the files into it under `projects/<project>/`, as one vault commit; `vault/memory/` is then removed. The files become ordinary knowledge: catalogued by the coffer-guide skill, tidied and kept in history like any collection.
- The experimental features are `knowledge` and `scheduled_tasks`.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `memory`: every requirement is removed; the capability folder is deleted when the change is archived.
- `knowledge`: adds the one-time move of the memory hub into a `memory` collection; "Create collections only deliberately" names that move as the one collection Coffer creates itself; "Deliver the catalogue through the coffer-guide skill" no longer defers to a memory layer.
- `agent-registry`: adds the one-time removal of Coffer's retired session-start hook; the Hooks tab lists only the agent's own hooks; the native-sessions requirement drops its memory citation.
- `experimental-features`: the `memory` feature and "Close the memory feature's surfaces" are removed.
- `chat`: a turn's prompt appends carry no memory.
- `daemon`: the status probe's `features` map lists `knowledge` and `scheduled_tasks`; uninstall removes no hook.
- `web-ui`: the sidebar loses its Memory entry.
- `vault-sync`: `vault/memory/` is no longer a vault content folder.

## Impact

- Backend: `coffer/{domain,application,infrastructure}/memory/`, `infrastructure/platform/memory.py`, `surfaces/http/memory/`, `surfaces/http/memory_wiring.py` and `surfaces/cli/commands/memory.py` are removed with their tests; the system-prompt injection in chat and channel turns, the hook place on agent records, the guide's `when:memory` section, the experimental-feature registry, the uninstall path and the CLI registry change; a one-time startup step moves the hub and removes the old hook.
- Frontend: the Memory page, `components/memory/`, `lib/api/memory*`, `lib/hooks/useMemory.ts`, `lib/memory/` and the sidebar entry are removed, while the memory audit labels stay so old Activity rows read as before; the Features tab lists two features.
- Contracts: `openspec/specs/memory/contracts/api.openapi.yaml` and `data-model.md` are removed; `make contracts` regenerates the frontend types without them; the status probe schema loses `memory`.
- Docs: `docs-site/guides/memory.md`, `architecture/memory.md`, `reference/cli/memory.md`, their Chinese pages and the `home-memory` screenshots are removed; the knowledge guide gains a short section on keeping notes about the developer and their projects in a collection; a new ADR supersedes `keep-memory-in-one-place-agents-write-themselves`; the design canvas drops the Memory board; the Memory page's visual baselines are removed.
- Agents: each registered agent's `SessionStart` entry running `coffer memory session-start` is removed once.
