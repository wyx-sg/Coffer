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

本页与 `coffer log --help` 打印的内容一致。在下面任何命令后加 `--help`，即可在终端里查看它的选项。

## 命令 {#commands}

| 命令 | 说明 |
| --- | --- |
| [`log mcp`](#log-mcp) | Read one MCP server's invocation log, newest first. |

## log mcp

Read one MCP server's invocation log, newest first.

<p class="cli-label">概要</p>

```sh
coffer log mcp [OPTIONS]
```

<p class="cli-label">参数与选项</p>

| 名称 | 类型 | 默认值 | 说明 |
| --- | --- | --- | --- |
| `--server` <span class="cli-chip">选项</span> | text | 必填 | The MCP server's name or uid |
| `--status` <span class="cli-chip">选项</span> | text |  | ok \| error \| timeout \| denied |
| `--since` <span class="cli-chip">选项</span> | text |  | ISO 8601 instant, or an age such as 30m, 1h, 2d |
| `--limit` <span class="cli-chip">选项</span> | integer (1-500) | `20` | Most calls to print |
| `--cursor` <span class="cli-chip">选项</span> | text |  | Read the page after this one: the next_cursor a previous read printed |
| `--trace` <span class="cli-chip">选项</span> | text |  | Only records of one request or turn: the trace id an audit row, an MCP call, a log line or an X-Coffer-Trace header carries |
| `--agent-uid` <span class="cli-chip">选项</span> | text |  | Only the calls made by this agent's sessions (its uid) |
| `--json` <span class="cli-chip">选项</span> | 开关 |  | JSON output for scripts |
