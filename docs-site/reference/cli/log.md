---
title: coffer log
description: "Read one MCP server's call history."
pageClass: cli-ref
---

# coffer log

Read one MCP server's call history.

```sh
coffer log [OPTIONS] COMMAND [ARGS]...
```

This page matches what `coffer log --help` prints. Add `--help` to any command below to see its options in the terminal.

## Commands

| Command | What it does |
| --- | --- |
| [`log mcp`](#log-mcp) | Read one MCP server's invocation log, newest first. |

## log mcp

Read one MCP server's invocation log, newest first.

<p class="cli-label">Synopsis</p>

```sh
coffer log mcp [OPTIONS]
```

<p class="cli-label">Arguments and options</p>

| Name | Type | Default | Description |
| --- | --- | --- | --- |
| `--server` <span class="cli-chip">option</span> | text | required | The MCP server's name or uid |
| `--status` <span class="cli-chip">option</span> | text |  | ok \| error \| timeout \| denied |
| `--since` <span class="cli-chip">option</span> | text |  | ISO 8601 instant, or an age such as 30m, 1h, 2d |
| `--limit` <span class="cli-chip">option</span> | integer (1-500) | `20` | Most calls to print |
| `--cursor` <span class="cli-chip">option</span> | text |  | Read the page after this one: the next_cursor a previous read printed |
| `--trace` <span class="cli-chip">option</span> | text |  | Only records of one request or turn: the trace id an audit row, an MCP call, a log line or an X-Coffer-Trace header carries |
| `--agent-uid` <span class="cli-chip">option</span> | text |  | Only the calls made by this agent's sessions (its uid) |
| `--json` <span class="cli-chip">option</span> | flag |  | JSON output for scripts |
