---
title: What is Coffer?
description: Coffer is a local daemon and vault that every AI coding agent on your machine connects to, so MCP servers, skills, knowledge and model providers are set up once and shared.
---

# What is Coffer?

Coffer is a local-first vault for AI coding agents. It is one daemon on your machine that Claude Code, Codex, Antigravity and OpenCode connect to, so you set up MCP servers, skills, knowledge and model providers once instead of once per agent. This page is for anyone deciding whether Coffer fits how they work. It covers the problem Coffer solves, what it manages, where you use it, and what it is not.

## The problem

Each AI coding agent keeps its own copy of everything:

- **MCP servers.** Claude Code reads them from `~/.claude.json`, and Codex from `~/.codex/config.toml`. You add a server to one agent, forget the other, and the two lists drift apart.
- **Skills.** Each agent has its own `skills/` directory. A skill you improve in one directory stays out of date in the other.
- **Notes about you and your projects.** Claude Code writes notes to its own memory, and so does Codex. Neither can read the other's, and neither carries it to your other machines, so you teach each agent the same thing again. Write them once in a [knowledge](/guides/knowledge) collection and every agent can read them.
- **Keys and providers.** Moving to a different model gateway means editing each agent's config by hand, with the API key pasted into several files.

All of this lives in files the agents own and nothing connects. The more agents you use, the more copies there are.

## What Coffer is

Coffer is a **daemon plus a vault**:

- **`coffer-daemon`** is a long-running process that listens on `127.0.0.1` (port 38470 by default). It holds all of Coffer's state and serves the MCP endpoint, the REST API and the web UI.
- **The vault** is `~/.coffer/vault`, a git repository of plain files: one JSON file per resource, the skill folders, the knowledge collections and the encrypted secrets. Beside it in `~/.coffer` are machine-local settings, a history database and state Coffer can rebuild, such as MCP server health.
- **`coffer-mcp-shim`** is a small stdio program that each agent starts as an ordinary MCP server. It finds the running daemon, starting one if none is running, and forwards the session to it.

When you connect Claude Code on the **Agents** page, Coffer writes one `coffer` entry into Claude Code's MCP config. From then on, Claude Code reaches every MCP server you register in Coffer through that one entry.

## What it manages

Everything Coffer manages is a **resource** of one of six **kinds**. Every resource has an immutable id, a name, an on/off switch (knowledge collections and agents are always on) and an audit trail.

| Kind | What it is | Guide |
| --- | --- | --- |
| `mcp_server` | An upstream MCP server (stdio or HTTP) that Coffer runs and re-exposes to every agent | [MCP servers](/guides/mcp-servers) |
| `agent` | A registered local coding agent: Claude Code, Codex, Antigravity or OpenCode | [Agents](/guides/agents) |
| `skill` | An [AgentSkills](https://agentskills.io) folder, delivered into agents' `skills/` directories | [Skills](/guides/skills) |
| `knowledge` | A collection: a folder of Markdown kept by its own rules file, under `~/.coffer/vault/knowledge/` | [Knowledge](/guides/knowledge) |
| `channel` | A Telegram or SeaTalk bot you use to chat with your agents from your phone | [Channels](/guides/channels) |
| `provider` | A model-provider profile (protocol, base URL, key) that Coffer writes into each agent's config | [Model providers](/guides/providers) |

Coffer also provides some capabilities that are not resource kinds: an encrypted [secret store](/guides/secret-store), a web [Conversations](/guides/chat) page, an audit log and invocation log kept internally, and [vault sync](/guides/vault-sync) with a git remote you own.

## Where you use it

Every surface talks to the same daemon, so a change made in one shows up in all the others.

| Surface | What it is for |
| --- | --- |
| **CLI** (`coffer …`) | A command for every operation on the web pages and in the desktop app, so an agent can manage Coffer too, plus starting and stopping the daemon and running a command with secrets in its environment. See the [CLI reference](/reference/cli) and the [CLI coverage](/reference/cli-coverage) table. |
| **Web UI** | Browsing and editing everything. The daemon serves it at its own address (`http://127.0.0.1:38470/`), already signed in. See [Web UI](/guides/web-ui). |
| **Desktop app** | The same UI in a native macOS window, with a Dock icon and a menu-bar icon. It starts the daemon for you. See [Desktop app](/guides/desktop-app). |
| **MCP endpoint** | Where agents connect, through `coffer-mcp-shim`. Agents see upstream tools plus Coffer's own `coffer__*` tools. See [Connect a client](/guides/connect-a-client). |
| **Channels** | Telegram and SeaTalk bots that let you drive your agents and receive notifications from your phone. See [Channels](/guides/channels). |

## What Coffer is not

- **Not a cloud service.** Coffer has no hosted backend and no account. The API binds to loopback only. Cloud services appear only as the model providers and MCP servers you choose to use. If you sync a vault between your machines, it goes through a git repository you own, and each machine keeps a complete copy.
- **Not an agent.** Coffer does not act as an assistant you chat with. Its channels drive *your* agents, and its Conversations page lists the channel conversations they started and opens one in your terminal. Coffer runs a model of its own only to transcribe voice messages, and only if you set one up.
- **Not an orchestrator.** Coffer does not plan work or pass tasks from one agent to another. It is the shared layer beneath your agents: the tools, files and settings they all use.
- **Not a replacement for an agent's own configuration.** An agent's files remain the source of truth. Coffer writes only the documented entries it manages, atomically and with a backup copy in Coffer's own folder, and reads the rest when it needs them.

## Supported platforms and agents

| | Supported |
| --- | --- |
| Agents | Claude Code (`claude_code`), Codex (`codex`), Antigravity (`antigravity`) and OpenCode (`opencode`) |
| Prebuilt binaries and desktop app | macOS on Apple silicon (arm64) |
| From source | Python 3.12 or later. The release builds and the login service target macOS. |
| MCP clients | Any client that can run a stdio MCP server can use `coffer-mcp-shim`. Only Claude Code, Codex, Antigravity and OpenCode get one-step install and skill delivery, and only Claude Code, Codex and OpenCode get provider switching. |

## Next steps

- [Why Coffer](/start/why-coffer): the design decisions behind Coffer and what they mean for you.
- [Install](/start/install): every way to install Coffer.
- [Quickstart](/start/quickstart): connect Claude Code, register an MCP server and deliver a skill in about 15 minutes.
- [Core concepts](/start/concepts): the terms the rest of the docs use.
