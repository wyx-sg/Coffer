# Coffer Keeps No Memory Layer of Its Own; Notes Worth Sharing Go in a Knowledge Collection

**Status**: Accepted
**Date**: 2026-12-16
**Deciders**: Yuxing Wu
**Related**: [Keep Memory in One Place in the Vault, Written by the Agents Themselves](keep-memory-in-one-place-agents-write-themselves.md) (superseded by this decision), [Knowledge Is a Directory of Markdown Files, Not an Index](knowledge-is-plain-files.md), [Writing Agent-Native Config Safely](writing-agent-native-config-safely.md), [Every Vault Write Is One Validated, Compare-and-Swap Commit That Names Its Writer](every-vault-write-is-a-validated-commit-naming-its-writer.md), design principle [Pull, not push](../../docs-site/architecture/design-principles.md#pull-not-push), research note [agent memory](../research/agent-memory.md), spec knowledge "Move the memory hub into a knowledge collection once", spec agent-registry "Remove the retired session-start hook once"

## Context

[Keep Memory in One Place in the Vault, Written by the Agents Themselves](keep-memory-in-one-place-agents-write-themselves.md)
(2026-11-19) made memory Markdown topic files in `vault/memory/projects/<project>/`.
Agents were to write them with their own file tools under rules in the
`coffer-guide` skill, and a `SessionStart` hook in every agent printed the
project's files at the start of a session. Coffer's own turns carried the same
text in the system prompt. Around that sat a Memory page, a `coffer memory`
command group, a `memory` experimental feature and a tidy hand-off.

It has not worked as intended.

- **Agents barely wrote to it.** No memory file was created after 2026-11-20;
  the only edits were lines added to existing files on the afternoon of
  2026-12-10, just before a tidy emptied the hub. The hook's one line, "write memories to
  the hub", is one instruction among the many an agent's own system prompt
  carries, and it loses to the agent's own memory: Claude Code and Codex keep
  writing theirs every day. Coffer does not control that prompt.
- **The hub has been empty on the owner's Mac since a tidy on 2026-12-10.**
- **The cost stayed.** A page, an API, a command group, a feature switch, a
  hook entry in every registered agent's config, a section of the guide and the
  text in every Coffer turn were kept for files nobody writes.
- **What is worth sharing already has a home that agents do write.** A
  knowledge collection takes a person's or an agent's notes about the
  developer and their projects. The `shopee-projects` collection records
  project delivery context this way, written by agents in the course of work.

Coffer's principle is not to rebuild what an agent already does
(2026-10-04). Each agent already keeps its own memory on its own machine; the
remaining gap, sharing across agents and machines, is what a knowledge
collection and vault sync cover.

## Options Considered

### Option A — Remove the layer; share through a knowledge collection (chosen)

Delete the Memory page, `/api/v1/memory`, `coffer memory`, the `memory`
feature, the guide's memory section, the tidy and the format checks. Coffer
installs no session-start hook and puts no memory in its own turns' system
prompt. Notes about the developer and their projects go in a collection, which
agents read through the `coffer-guide` skill when a task calls for them.

- **Pros.** Removes the largest surface that delivered nothing. Coffer writes
  nothing into an agent's hook file any more. One mechanism (knowledge) carries
  every kind of shared note, and it is already tidied, linked, synced and kept
  in history.
- **Cons.** Nothing pushes the notes into a session at its start, so an agent
  reads them only when it looks. Each agent's own memory is not shared with
  other agents or machines.
- **Why it wins.** The push is the part that did not work: four weeks with the
  hook in front of every session produced no write, and an agent's own memory
  already covers one machine. Pull is how knowledge works everywhere else in
  Coffer ([Pull, not push](../../docs-site/architecture/design-principles.md#pull-not-push)).

### Option B — Fold memory into knowledge with a pushed folder

Let a collection declare folders handed to a session at start (a `session`
README key), move the hook to `coffer knowledge session-start`, and add a
`memory` collection template.

- **Pros.** Keeps the push and keeps one place for notes.
- **Cons.** Keeps the hook in every agent's config and the text in every
  session, and the push is what no agent acted on. It adds a feature to
  knowledge to carry the failed part of memory.
- **Why it loses.** It keeps the mechanism that did not work. If a pushed
  collection is wanted later, the `session` key is a small addition to
  knowledge on its own merits.

### Option C — Keep memory as it is, with stronger hook text

Leave the layer and rewrite the hook's line to ask harder for a write.

- **Pros.** No removal work.
- **Cons.** The competing instruction is in each agent's own system prompt,
  which Coffer does not control. Louder text in a hook does not change which
  instruction an agent follows.
- **Why it loses.** It repeats the design that produced no write in four weeks.

### Option D — Sync each agent's own memory again

Return to reading Claude Code's and Codex's memory into the vault and writing
it back.

- **Pros.** The notes would be shared across agents without the agents changing
  how they write.
- **Cons.** The design the previous decision replaced: two agents only, a
  format that changes without notice, mostly noise, and the echo filter, ledger
  and undo needed to write safely into files Coffer does not own.
- **Why it loses.** It is the most complex part of Coffer's history for what it
  delivered, and the reasons it was removed still hold.

## Decision

Option A. Coffer has no memory layer: no Memory page, no `/api/v1/memory`, no
`coffer memory`, no `memory` feature, no memory section in the `coffer-guide`
skill, and no memory text in Coffer's own turns. Coffer installs no session-start
hook in any agent. Notes about the developer and their projects are kept in a
knowledge collection.

Two one-time steps run at the first daemon start after the upgrade, each
idempotent and each a migration step, not load-time tolerance (no reader keeps
accepting the old layout):

- **The hook is removed.** Coffer removes its `coffer memory session-start`
  entry from every registered agent, backing the file up first and leaving the
  agent's own hooks and keys as they were
  ([Writing Agent-Native Config Safely](writing-agent-native-config-safely.md)).
- **The hub is moved, never deleted.** When `vault/memory/` holds any file,
  Coffer creates a knowledge collection named `memory` from the `blank` template
  (the next free `memory-N` on a name clash), moves the files into it under
  `projects/<project>/` as one vault commit, and removes the folder. The files
  keep their paths, so links inside them keep working, and become ordinary
  knowledge. An empty hub creates no collection. The hub is vault content and
  may hold files on another machine that this one has not synced, which is why
  nothing is dropped.

Both steps are deleted in a later release. The historical audit event types for
`memory.*` stay in the vocabulary, so old audit rows keep their names.

## Consequences

- **Nothing is pushed into a session at its start.** An agent reads a
  collection's notes through the `coffer-guide` skill when it looks for them.
  Each agent's own memory still loads at every session, as it always has.
- **A machine on an older build can still print an empty memory** after another
  machine has moved the hub; the move is a synced commit and that build only
  reads the hub, so no file is lost. Upgrading that machine removes its hook.
- **Rollback is possible.** The previous build restores its hook at its next
  reconcile, and History restores `memory/` from the commit before the move.
- Enforced in spec [knowledge](../../openspec/specs/knowledge/spec.md) "Move the
  memory hub into a knowledge collection once" and spec
  [agent-registry](../../openspec/specs/agent-registry/spec.md) "Remove the
  retired session-start hook once".
