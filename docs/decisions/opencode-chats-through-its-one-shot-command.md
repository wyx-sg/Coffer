# OpenCode Chats Through Its One-Shot Command

**Status**: Accepted
**Date**: 2026-12-18
**Deciders**: Yuxing Wu
**Related**: [OpenCode Is a Supported Agent](opencode-is-a-supported-agent.md), [Agent Mechanisms Are Optional Facets on the Descriptor](agent-mechanisms-are-optional-facets-on-the-descriptor.md), [What Coffer Does for an Agent Follows From Its Facets](what-coffer-does-for-an-agent-follows-from-its-facets.md), [Sessions Are Channel Conversations; Coffer Lists No Local Sessions](sessions-are-channel-conversations.md), spec chat "Run a turn through the agent's one-shot command"

## Context

Chat and channels run a turn through an agent's driver facet. Claude Code is
driven through the Agent SDK and Codex through `codex app-server` (JSON-RPC
over stdio). OpenCode needs a driver too, so it can answer in chat and
channels.

What OpenCode offers a program that wants to run a turn (checked on 2026-11-23
against OpenCode 1.19.6 and 2.3.2, each run end to end against a stand-in model
server):

| One-shot command | Long-lived server | Session to continue | Model | Added system prompt |
| --- | --- | --- | --- | --- |
| `opencode run --format json` | `opencode serve` (HTTP + SSE) | `--session <id>` | `--model provider/model` | `instructions` files, merged from `OPENCODE_CONFIG_CONTENT` |

The projects that wrap several coding agents behind one chat start the
agent's one-shot command per message and parse its JSON lines; OpenCode's own
documentation recommends `run` for scripts and CI.

## Options

### A. One process per turn through the one-shot command (chosen)

Each turn starts `opencode run --format json` in the conversation's folder and
reads its JSON lines until it exits. The session id the agent names is stored
and passed back with `--session` on the next turn.

- **Pro:** nothing outlives a turn. A stopped turn ends its process; there is
  no server to keep alive, restart or sweep up, and no port.
- **Pro:** this is the command OpenCode documents for automation, so a new
  release is least likely to break it. The CI job runs both released lines
  through the driver.
- **Con:** text arrives one finished message at a time, not as it is typed.
  Claude Code and Codex stream; on a phone the difference is small, because a
  channel sends whole messages anyway.
- **Con:** each turn pays the CLI's start-up.

### B. OpenCode's long-lived server

`opencode serve` over HTTP and SSE.

- **Pro:** text streams as it is written; no start-up per turn.
- **Con:** another protocol to implement and keep working, a server per agent
  to own, and a second driver architecture beside Claude Code's and Codex's.

### C. The Agent Client Protocol (ACP)

- **Con:** OpenCode's ACP support differs between 1.x and 2.x, so it has the
  same cost as B with less coverage.

## Decision

Option A. The shared part (`infrastructure/chat/cli_turn.py`) spawns the
command through the daemon's child-process helper, so the orphan sweep can
find it, reads its stdout without a line-length limit, and ends the turn
honestly: a terminal line when the agent printed one, otherwise success on
exit status 0 and a turn error quoting stderr on any other (code
`opencode-run_failed`). A stored session OpenCode says it no longer has is
retried once as a fresh one, before anything has been shown, as for Codex. A
stopped turn ends and reaps its process and keeps the session id it learned.

The command is `opencode run --format json --auto [--standalone] [--session
<id>] [--model <p/m>] -- <message>`, with stdin closed. OpenCode 2.x needs
`--standalone` to run inside the process Coffer started rather than a
background service; the major version is read once from `opencode --version`.
1.x waits on an open stdin, so it is closed. A bare model id is one of the
connection's models and becomes `coffer/<id>`. The system context is written
to a file for the turn and added to `instructions` through
`OPENCODE_CONFIG_CONTENT`, which OpenCode merges over the user's config,
keeping their instructions. `PWD` is set to the conversation's folder, because
OpenCode takes its project folder from `PWD` rather than the process's
directory.

OpenCode runs with its full permissions (`--auto`), as Claude Code and Codex
do: the owner driving the conversation is the trust boundary.

## Consequences

- Chat and channels offer OpenCode once it is registered and its program is on
  the user's PATH. The agents guide's support table marks its column ✓, and
  its test keeps it equal to the code.
- A reply from OpenCode grows a message at a time.
- The OpenCode JSON lines (`text`, `tool_use`, `step_finish` tokens, `error`)
  map onto the turn platform's events; `error` ends the turn with
  `opencode_error`.
- Session listing is not part of the driver; see
  [Sessions Are Channel Conversations](sessions-are-channel-conversations.md).
