# Design

## Context

The memory layer today ([ADR keep-memory-in-one-place-agents-write-themselves](../../../docs/decisions/keep-memory-in-one-place-agents-write-themselves.md)) is Markdown topic files under `vault/memory/projects/<project>/`, a `SessionStart` hook in every agent that prints them (`coffer memory session-start`), the same text at the start of Coffer's own turns' system prompt, a memory section in the coffer-guide skill, a Memory page with edit, delete, tidy and History, the `coffer memory` group and the `memory` experimental feature. See proposal.md — Why for what happened to it on the owner's Mac.

Two things outside Coffer's code shape the change: the vault is synced to the person's other machines through git, and each agent's hook file is agent-native config Coffer must edit surgically ([Writing Agent-Native Config Safely](../../../docs/decisions/writing-agent-native-config-safely.md)).

## Goals / Non-Goals

**Goals:**
- Leave no memory surface, route, command, feature, hook or prompt text behind.
- Lose no file the hub holds on any machine.
- Leave each agent's hook file exactly as the person had it, minus Coffer's entry.

**Non-Goals:**
- Pushing knowledge into a session at start. Knowledge stays pulled.

## Decisions

### Remove the layer rather than fold it into knowledge
Considered: letting a knowledge collection declare folders handed to a session at start (a `session` README key), moving the hook to `coffer knowledge session-start` and adding a `memory` template. Rejected: the hook is the part that did not work — four weeks of it in front of every session produced no write — and the agents' own memory already does what it was for on one machine. What is left worth sharing across agents is written to a collection today without any hook. If a pushed collection is wanted later, the `session` key is a small addition to knowledge on its own merits.

Considered: keeping memory as it is and strengthening the hook text. Rejected for the same reason; the competing instruction is in each agent's own system prompt, which Coffer does not control.

### Move the hub's files into a collection, never delete them
The hub is vault content and may hold files on another machine that this one has not synced. The startup step moves whatever is there into a collection made from the `blank` template, under the same `projects/<project>/` paths, so `[[slug]]` and relative links inside the files keep working and the person can tidy them like any collection. An empty hub creates no collection, which keeps "Create collections only deliberately" true for every vault that never used memory. A name clash takes the next free `memory-N` rather than merging into a collection the person made.

The move is one `VaultWriter` commit, so vault sync carries it to the other machines as an ordinary change, and History can restore the folder.

### Two one-time startup steps, owned where their writes live
Removing the hook is a write to agent-native config, so it lives with the agent registry's config writers and is specified in `agent-registry`; moving the hub is a write to the knowledge root, so it is specified in `knowledge`. Both are idempotent: they check for the old entry or folder and do nothing once it is gone. They are migration steps, not load-time tolerance: no reader anywhere keeps accepting the old layout. They are deleted in a later release, recorded as an entry in `docs/TODO.md`.

The old "Remove what an older build wrote into the agents" step is deleted outright: it has run at every daemon start since 2026-11-20.

### Keep the memory audit labels
Activity shows past rows forever. The labels for `memory.*` events stay in the audit surface's label table so old rows read as words; no code records new ones.

### Scenario names a delta cannot rename
Three scenarios keep names that no longer fit after their steps change: experimental-features "the registry names the three experimental features", "memory off leaves knowledge and channels working" and "knowledge off leaves memory and channels working". A `MODIFIED` delta cannot rename a scenario, so after archiving, the PR renames them in the main specs and their acceptance markers in the same commit, as `.agents/openspec.md` describes.

## Risks / Trade-offs

- [Another machine runs an older build after this one has moved the hub] → That build's hook prints an empty memory for the project and its Memory page shows nothing; no file is lost, because the move is a synced commit and the old build only reads the hub. Upgrading that machine removes its hook.
- [The person relied on the session-start text] → No memory file was created after 2026-11-20 and the hub is empty on the owner's Mac; each agent's own memory still loads at every session.
- [The scenario renames are done by hand at archive time and can be forgotten] → `scripts/audit_acceptance.py` fails on a marker naming a scenario that does not exist, so a half-done rename fails `make verify`.

- [Two machines both run the new build before either has synced] → Each moves its own non-empty hub, and the two `resources/knowledge/memory.json` files differ (uid, creation time), so the first sync stops on a conflict there; the collection's files themselves are identical and merge cleanly. Keeping either side loses nothing. An empty hub, as on the owner's Mac, is only removed and cannot conflict.
- [A hidden file in the hub] → The hub only ever held Markdown; hidden files (`.DS_Store`) are not moved and go with the hub, and a tracked one stays in History.

## Migration Plan

1. Ship the removal and the two startup steps in one release.
2. First start after upgrading: the hook is removed from each registered agent (backup first), and the hub is moved or removed as one commit.
3. Rollback: restore the previous build; the hook comes back at that build's next reconcile, and History restores `memory/` from the commit before the move.
4. A later release deletes both startup steps.
