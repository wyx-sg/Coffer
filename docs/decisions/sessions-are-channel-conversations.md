# Sessions Are Channel Conversations; Coffer Lists No Local Sessions

**Status**: Accepted
**Date**: 2026-12-18
**Deciders**: Yuxing Wu
**Related**: [OpenCode Is a Supported Agent](opencode-is-a-supported-agent.md), [OpenCode Chats Through Its One-Shot Command](opencode-chats-through-its-one-shot-command.md), [What Coffer Does for an Agent Follows From Its Facets](what-coffer-does-for-an-agent-follows-from-its-facets.md), [A Coffer Turn Takes Over a Session Open Elsewhere](a-coffer-turn-takes-over-a-session-open-elsewhere.md), spec chat "Show every channel conversation on the Conversations page", spec agent-registry "List an agent's channel conversations with title and search", spec agent-registry "Rename and delete a native session through the agent"

## Context

Conversations are opened by channels: a SeaTalk or Telegram message, or a
thread, maps to one `conversations` row in `runs.db` that points at the agent's
own native session once a turn has run. The Conversations page
(`/conversations`) and an agent's Sessions tab (`/agents/<type>/sessions`)
read that channel conversation index.

Until this change Coffer also listed the sessions each agent kept in its own
local store: Claude Code through the Agent SDK's session listing, Codex through
`thread/list`, and OpenCode (and briefly Cursor and DeepSeek Harness) by
reading their private SQLite databases or session folders. That produced a
merged list with local "This Mac" rows, per-agent fallbacks when a store
changed, snapshots, an unavailable-agent list, and a "New conversation" action
that started a blank local session in a terminal. The stores are not public
interfaces; a reader broke whenever a product upgraded, and rows the person
never started through a channel brought their own actions, filters and terminal
launch logic.

At the same time the terminal endpoint kept a blank-session launch: a turn
handed to an agent in the terminal with neither a `resume` id nor a `prompt`.

## Options Considered

### Option A — Channel conversations only; agents only rename or delete their own sessions (chosen)

The channel conversation index is the one listing. `GET /api/v1/agent-sessions`
and `GET /api/v1/agents/{uid}/sessions` list only channel conversations, with
title, channel binding, agent, working directory, last activity and a nullable
`session_id` (null before a turn has run); `source` filters by channel uids, not
a local source. Conversations originate only from channel messages and threads:
there is no "New conversation" button or dialog, and the terminal endpoint
requires exactly one of `resume` or `prompt` (a blank launch is refused with
`FsTerminalInvalid`).

`NativeSessionService` keeps only `rename` and `delete`, through a per-type
`NativeSessionSource`:

- Claude Code — the Agent SDK's `rename_session` / `delete_session`;
- Codex — `codex app-server`'s `thread/name/set` / `thread/delete`;
- OpenCode — `opencode session delete` (with `--standalone` on 2.x); OpenCode
  has no rename command, so rename is not offered for it;
- Antigravity — no session source; rename and delete answer
  `AGENT_TYPE_UNSUPPORTED`, and its Sessions tab is hidden because its
  `features` list has no `sessions`.

Rename updates the conversation title when one points at the session; delete
cancels or removes the conversation index row and deletes the native session
through the agent when present. Nothing is listed, indexed or deleted from the
agents' own session files/stores on disk by this change; local session files
stay untouched.

- **Pros.** One honest list of what the person can open and act on from
  Coffer. No dependency on private session stores, no fallback or snapshot to
  maintain, no local-session aggregation, no blank local session to create.
  The agents' own files stay theirs.
- **Cons.** Sessions a person ran in a terminal, without a channel, do not
  appear in Coffer; the agent's own CLI lists them. The Conversations page is
  empty until a channel has started a conversation.
- **Why it wins.** It removes a whole parallel session system and matches what
  Coffer does: it runs channel conversations and hands a row to the person's
  terminal; it is not a session browser for every agent.

### Option B — Keep reading each agent's store and merge it with channel conversations (the previous design)

Read Claude Code, Codex and OpenCode stores read-only and list local sessions
beside channel conversations, with a fallback to Coffer's own rows when a
store changes.

- **Pro:** every session the person ran anywhere appears in one list.
- **Cons.** Readers parse undocumented state that changes between releases;
  the fallback, snapshots and unavailable list are the cost of every reader;
  rows the person did not create through Coffer still need actions and
  terminal launch semantics; and local sessions have no channel badge or
  conversation identity.
- **Why it loses.** The private-store readers were the fragile half, and the
  owner chose channel conversations as the one list.

### Option C — Read local sessions and also write rename/delete into their stores

Edit the agent's own session store directly for rename and delete.

- **Pro:** every row would get a full menu.
- **Cons.** Coffer would write files another program owns, with that program
  possibly running; a write could be overwritten or corrupt a session.
- **Why it loses.** The agents' own commands are the only safe way to change
  their sessions, and Coffer lists no local sessions to begin with.

## Decision

Option A. The channel conversation index is the one session list. Coffer
lists no local agent sessions, reads no agent session store for listing, and
offers no blank new conversation; `NativeSessionService` only renames or
deletes a session through the agent itself for types that have a session
source. Files in the agents' own session stores are left on disk untouched.

## Consequences

- `agent-sessions` response carries only `sessions` and `next_cursor`; the
  per-agent route carries `sessions`, `next_cursor` and `total: null`, and
  `session_id` is nullable.
- The `sessions` feature now means the type has a session source for
  rename/delete, not that Coffer lists its local store; Antigravity lacks it.
- A row carries its channel badge and running state; the page has search,
  channel and agent filters, day grouping, Running with inline Stop, and row
  actions rename/delete/open terminal. No result count, no local rows, no
  unavailable-agent list and no "This Mac" source.
- The terminal endpoint's `POST /api/v1/fs/terminal` requires exactly one of
  `resume` or `prompt`; `prompt` hand-offs (install, tidy, skill update) and
  `resume` still work.
- No migration deletes local session files; opening the agent's own CLI still
  shows them.
