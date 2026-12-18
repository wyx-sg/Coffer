---
title: Conversations
description: List the channel conversations Coffer holds, resume one in your terminal, stop or answer a channel's, and rename or delete a conversation.
---

# Conversations {#conversations}

The **Conversations** page lists every conversation a [channel](/guides/channels) opened with a managed agent. It is a list, not a chat client: pressing a row's **Open in *terminal*** button resumes that session in your own terminal, where the agent's own interface takes over. This guide covers the list, opening a row, what a running turn means for opening, renaming and deleting, and where the conversation itself is kept.

## What Conversations is for {#what-conversations-is-for}

Coffer's part is the turn platform that lets an IM channel reach an agent on this machine: you message the bot from your phone, Coffer runs the turn on Claude Code through the Claude Agent SDK, on Codex through `codex app-server`, or on OpenCode through `opencode run`, and the answer comes back to the chat. Coffer does not put a model of its own in between, and it has no chat window of its own. The Claude desktop app, the Codex app, OpenCode and the agents' terminals already are chat clients.

What the page adds is one place to find every conversation a channel started, including the ones your phone started. You see which conversations exist, which one is running, and you pick one up at your desk. Conversations originate only from channels: channel messages and threads create them, and the page itself does not start new ones.

::: info Web UI and REST
The list is reachable from the Conversations page and over the REST API at `/api/v1/agent-sessions`.
:::

## Prerequisites {#prerequisites}

- A running daemon. Open the UI with the [desktop app](/guides/desktop-app), or in a browser at the daemon's address.
- At least one managed agent registered on the **Agents** page, with its CLI installed on this machine. See [Agents](/guides/agents).
- A [channel](/guides/channels) paired to you, for conversations that start from your phone. Conversations lists channel conversations only.
- The agent logged in the way you would log in to use it in a terminal. For Claude Code, run `claude` once and complete `/login`.

You do **not** need a [model provider](/guides/providers). A provider is an optional override; without one the agent runs on its own login.

## Open a conversation in your terminal {#open-in-terminal}

Press **Open in *terminal*** on a row's split button, named after your preferred terminal; the **▾** beside it lists the other terminals and then **Copy command**. Coffer opens the terminal in the session's directory and runs the agent's own resume command:

- Claude Code: `claude --resume <session id>`
- Codex: `codex resume <session id>`
- OpenCode: `opencode --session <session id>`

**Copy command** puts the same command on your clipboard, to run in a terminal Coffer does not know or on another shell. The command starts with a change into the session's directory.

A channel conversation that has not run a turn yet has no session to open, so its row shows **Not started** instead of the split button. It can be opened once its first message is answered.

Coffer's hand-offs elsewhere — installing or repairing an agent, tidying a knowledge collection, updating a skill — also open your preferred terminal, with a prompt as the agent's first message rather than a session to resume. A row's button always resumes an existing session.

Pick the terminal under **Settings › General › Preferred terminal**, built like **Preferred editor**:

- **System default** is the platform's own terminal.
- The terminals Coffer finds on this machine are listed by name (for example Terminal, iTerm, Warp, Orca, or GNOME Terminal and Konsole on Linux).
- **Custom command** takes a template with `{cwd}` (the directory) and `{command}` (the agent command), for a terminal Coffer does not list. The template is split into arguments and run directly, not through a shell.

The same section has **Hand-off agent**, Claude Code or Codex, which the hand-off button elsewhere in the app uses.

The daemon builds the command itself from the session id, directory and agent, so the page never sends a command line. A session id with anything beyond letters, digits, hyphens and underscores is refused. If the terminal cannot be started, a toast says why, and **Copy command** is the way out.

### One session, one place {#running-or-waiting}

A session should run in one place at a time. When a row's turn is running, the open button asks first:

- **Continue in *platform***: leave the turn where it is and use the channel.
- **Stop this turn and continue in the terminal**: stops the turn exactly like **Stop**, tells the agent you stopped it, then opens the terminal.

In the other direction, when a message arrives for a session that is open somewhere else, Coffer takes the session over so you can carry on from your phone:

- **A terminal** running `claude --resume <id>` or `codex resume <id>` is closed, even if it is in the middle of something, and the turn continues the same session.
- **Codex's background service.** Recent Codex versions keep sessions in a shared background service, which can hold on to a session after you close the terminal. Coffer asks it to let go: it stops whatever that session was still doing there and waits for the service to release it, so that reply comes about a minute later than usual.
- **The Codex app or an editor** is left alone. The chat replies that the session is open in another app that Coffer can't close: close it there, or send `/thread` to start a new one.

## Answer a question from the agent {#answer-a-question}

When an agent needs something from you before it can go on, it asks in its reply, with every question in that one message, and ends its turn. Answer by replying as you would to a person (in a group, @mention the bot); your reply starts the next turn and the agent carries on from there. Nothing waits in between: there is no question card, and a turn never sits paused on you. Claude Code's own multiple-choice dialog (`AskUserQuestion`) is turned off in turns Coffer runs, because nobody is at the CLI to answer it.

## Send while a turn runs {#send-while-a-turn-runs}

Messages you send to the bot while a turn is running wait in the conversation's queue and run in order, one turn each. The channel's `/status` counts them. The queue lives in the daemon's memory, so restarting the daemon drops messages that had not started yet.

## Stop a turn {#stop-a-turn}

A running row shows an inline **Stop**. Stopping ends the turn, sends whatever the agent had produced to the chat followed by a note that you stopped it, and **pauses** the pending queue so the next queued message does not fire straight into the turn you just stopped. The next channel message resumes the queue. It is the same action as `/stop` in a channel, and it works on any conversation in the list.

## When a turn fails {#when-a-turn-fails}

A failed turn is reported in the chat the message came from. Coffer reports three failures of its own, besides whatever the agent reports:

| Error | Meaning |
| --- | --- |
| `stream_ended` | The agent's event stream ended with no completion event — its process died or lost its connection mid-turn. |
| `turn_timeout` | The agent produced no event for the idle window: `COFFER_TURN_IDLE_TIMEOUT_SECONDS`, default 300. Set `0` to disable the watchdog. |
| `daemon_stopped` | The daemon shut down while the turn was running. |

A turn never ends silently. Nothing is left half-written behind a daemon that dies: the next channel message resumes the agent's session.

If Claude Code is not logged in, the reply says so and tells you to run `claude` and complete `/login`.

## Attachments {#attachments}

A photo, file or voice message you send to the bot reaches the agent as a reference to a file Coffer downloaded to `~/.coffer/content/channel-media`; see [Channels](/guides/channels) for the limits. How the agent receives an attachment depends on its kind:

- **Images and documents** (PDF, office formats and anything else) — the agent receives the file path and opens the file with its own tools, the way it reads any file on your disk. Claude Code reads images and PDFs directly; for an office document, an agent runs a converter itself.
- **Audio** — transcribed to text when you have turned on **Speech to text** under **Settings › General → Speech to text**. With transcription off, nothing leaves your machine and the agent receives the audio file.

The files are pruned after the **Attachments** retention window (30 days after they were last modified by default; change it, or keep them forever, under **Settings → Data → Local content**). After that the agent can no longer open the file. The web page does not upload files.

## Manage conversations {#manage-conversations}

<Shot name="conversations" alt="The Conversations page." />

`/conversations` lists every channel conversation, newest activity first; a conversation moves to the top when a turn starts in it, not only when one ends. The list reads 30 conversations and loads more as you scroll, and it shows no total. Above the rows sits a header naming the columns, **Title**, **Source**, **Agent**, **Directory** and **Last active**, and the rows are grouped under **Today**, **Yesterday** and **Earlier**. Each row shows:

- the title, with **Running** (a green dot) beside a conversation while a turn is in progress;
- the **source**: the channel platform's logo and the place in its chat, such as `SeaTalk · DM`, `SeaTalk · DM · Thread 2` for a parallel thread, `SeaTalk · coffer-dev › thread` or `Telegram · Group › topic`;
- the **agent**, the working **directory** and the **time of the last activity** (the clock for today and yesterday, a date such as `Sep 22` for earlier);
- an inline **Stop** while a turn runs, the split button (**Open in *terminal* ▾**), and a **⋯** menu. These are always shown.

Above the list: a search box over titles and directories (press `/` to jump to it), a **Source** pill and an **Agent** pill, and **Clear filters** once anything narrows the list. The **Source** pill offers each channel, and takes several at once. The server applies the filters, so scrolling pages through matches only. They are part of the URL, so a filtered list is a link:

- Search: `?q=sentry`.
- Source: `?source=<channel uid>` for a channel, or several channel uids joined by commas. A channel's **Conversations from this channel →** link on its Overview page opens the list with that channel ticked.
- Agents: `?agent=codex`, or several agent keys joined by commas.
- A link to one conversation: `?open=<conversation id>` lands on that row, selects and scrolls to it; if it is no longer in the list, the page says so.

The split button reads **Open in *terminal***, named after your preferred terminal, and its **▾** lists the other terminals and then **Copy command**. The **⋯** menu has two actions, both carried out through the agent on its own session:

| Action | Effect |
| --- | --- |
| **Rename** | Edits the title in place in the row. Coffer asks the agent to rename its session (Claude Code's `rename_session`, Codex's `thread/name/set`) and updates the conversation title. OpenCode has no rename command of its own, so the conversation's title changes in Coffer. Coffer will not overwrite a name you set. |
| **Delete…** | Asks first, then deletes the session in the agent where it has one and removes the conversation row. **It is permanent**: the agent deletes its session, the conversation row is removed, and a turn running in the conversation is cancelled. A channel's next message starts a fresh conversation. |

When no channel has opened a conversation yet, the page is its header and one message, **No conversations yet**. When filters match nothing, **No conversations match** offers **Clear filters**. If the list cannot be read, the page shows the error with **Retry**. The list refreshes when the window regains focus and as conversations change. Conversations are not archived, and there is no Active/Archived switch or bulk bar. A conversation whose channel was deleted still appears, as a conversation of its agent.

## Where the conversation lives {#chat-and-the-agent-s-own-sessions}

**Coffer keeps no copy of what was said.** A conversation is one real session of the agent. Coffer stores a small index row (the title, the channel and chat it belongs to, the directory and the agent's session id) and resumes that session on every turn, so the agent keeps its own context exactly as it would in a terminal. The agent's own session is the record: messages, tool calls and results are in the agent's files, and **Agents › *agent* › Sessions** lists the channel conversations of that agent. Turns are not written to the audit log.

If the agent no longer recognises a stored session id, Coffer retries the turn once as a fresh session instead of failing.

::: warning Claude Code removes old sessions
Claude Code deletes sessions it has not touched for `cleanupPeriodDays`, **about 30 days by default**. Because Coffer keeps no copy, a conversation older than that can no longer be resumed or opened: the next message from its chat continues as a **fresh session**, without the earlier context. To keep sessions longer, raise `cleanupPeriodDays` in Claude Code's `settings.json` (`~/.claude/settings.json`, or the `settings.json` in the agent's config directory), for example `{ "cleanupPeriodDays": 365 }`, and restart Claude Code. The change only protects sessions that have not been cleaned up yet.
:::

Each conversation has one owner — you. Coffer does not model several people sharing a conversation; the channel pairing that lets your phone drive a conversation is the same trust decision as your browser session.

## What the agent gets from the vault {#what-the-agent-gets-from-the-vault}

A channel turn runs against the config directory of the registered agent of its type (there is one per type). That is the directory whose config Coffer manages — its MCP entry is installed there, and [skills](/guides/skills) are delivered to the folders that agent reads (its config directory or the shared `~/.agents/skills`) — so the agent in a channel has the same Coffer skills and [MCP servers](/guides/mcp-servers) it has in your terminal. When that agent's config directory is not its standard location, Coffer sets `CLAUDE_CONFIG_DIR`, `CODEX_HOME` or `OPENCODE_CONFIG_DIR` for the turn.

On top of the agent's own system prompt, Coffer appends, in this order:

1. A note that the agent is on a chat channel — how to send files, to ask you in its reply with every question in one message, and that it cannot click dialogs on your computer — then, under "Reply style:", the channel's reply style for this chat kind: Coffer's default, or your rewrite of it (see [The system prompt and your reply style](/guides/channels#your-own-system-prompts)).
2. The note naming the model Coffer put the agent on.

A session you open from the Conversations page runs in your terminal, outside Coffer, so it gets none of these.

::: danger Full permissions
A channel turn runs Claude Code with `bypassPermissions` and Codex with `approvalPolicy: never` and `sandbox: danger-full-access`; OpenCode's one-shot turn runs with its full permissions too. Coffer does not ask you to approve individual tool calls. Pairing a channel to your own account is the gate for turns that come from IM; see [Channels](/guides/channels#security).
:::

## How it works {#how-it-works}

A channel message starts or queues a turn in the daemon. The turn's output is a stream of typed events (`turn_start`, `text_delta`, `tool_call`, `tool_result`, `turn_done`, and `turn_error`) that the channel renders into the chat. The stream lives in memory while the turn runs and nothing is stored from it; the web UI does not subscribe to it. For the design, see [Chat and turns](/architecture/chat).

## Troubleshooting {#troubleshooting}

**Every turn fails with `stream_ended`.** The agent process is exiting mid-turn. Check that the agent works in a terminal, then read `~/.coffer/logs/daemon.log` (grep the trace id if the chat shows one) for the underlying error.

**Nothing streams, and the reply appears all at once.** Claude Code turns need a CLI that supports partial messages. The SDK uses its own bundled CLI; if that is missing and the `claude` on `PATH` is old, the turn fails at connect. Update Claude Code. OpenCode's one-shot command always answers a whole reply at a time.

**Open in *terminal* does nothing.** Check **Settings › General › Preferred terminal**: a terminal that is not installed, or a custom template with a typo, cannot start. Use **Copy command** and paste it into a terminal.

**The terminal says there is no conversation to resume.** The agent has cleaned the session up (see [above](#chat-and-the-agent-s-own-sessions)). The channel continues as a fresh session on its next message.

**The page shows a banner instead of the list.** The daemon is not reachable. See [Web UI](/guides/web-ui#when-the-daemon-is-not-reachable).

## Related {#related}

- [Channels](/guides/channels) — drive agents from Telegram or SeaTalk.
- [Agents](/guides/agents) — register Claude Code, Codex, Antigravity and OpenCode, and list each agent's conversations.
- [Model providers](/guides/providers) — point an agent at a different endpoint.
- [Chat and turns](/architecture/chat) — the turn platform in depth.
- [Spec: chat](https://github.com/wyx-sg/Coffer/blob/main/openspec/specs/chat/spec.md)
