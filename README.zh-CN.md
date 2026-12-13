# Coffer

[English](./README.md) · **简体中文**

<p align="center">
  <a href="https://wyx-sg.github.io/Coffer/zh/"><img alt="文档" src="https://img.shields.io/badge/docs-coffer-4353D8"></a>
  <a href="./LICENSE"><img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-blue"></a>
  <img alt="平台：macOS" src="https://img.shields.io/badge/platform-macOS-555">
</p>

> 面向 AI 编程智能体的本地优先保险库与控制面。MCP 服务器、自定义 HTTP 工具、技能、纯文件知识与记忆、模型提供商只需配置一次，本机所有智能体共用。

Coffer 是运行在你机器上的一个常驻守护进程（仅监听 `127.0.0.1:38470`，无账号、无厂商云端），并配有一个零协议转换的兄弟进程本地模型代理（`127.0.0.1:38471`）。共享资产以普通文件存放在 `~/.coffer` 下由 Git 管理的保险库中，而每个编程智能体自身的配置文件始终是事实来源。你可以用 Web 界面、原生 macOS 桌面应用（Tauri 2 + Touch ID）、手机上的 Telegram 或 SeaTalk 消息渠道，或 `coffer` 命令行管理它；界面提供的每个操作都有对应命令，因此你的智能体也能配置 Coffer，而密钥明文始终由真人在场校验把守。

📖 **文档：** <https://wyx-sg.github.io/Coffer/zh/>（[English](https://wyx-sg.github.io/Coffer/)）

## 系统架构

```mermaid
flowchart TB
  subgraph surfaces["入口界面"]
    UI["Web 界面 (React 18 SPA)"]
    APP["macOS 桌面应用 + Touch ID (Tauri 2)"]
    CLI["coffer 命令行"]
    IM["Telegram / SeaTalk 消息渠道"]
  end

  subgraph daemon["coffer-daemon (127.0.0.1:38470 — 单一写入者)"]
    API["回环 HTTP API (Host + Origin + 令牌守卫)"]
    REC["电平触发调和器"]
    GW["分层 MCP 网关 + BM25 搜索 (/mcp)"]
    TURN["轮次编排器 + 定时任务"]
    SEC["密钥边界 (Fernet + Keychain)"]
    STORE[("Git 保险库 + SQLite runs.db")]
  end

  subgraph proxy["本地模型代理 (127.0.0.1:38471 — 兄弟进程)"]
    MP["零协议转换逐字节旁路 SSE 转发 (TTFT、提示词缓存计量、API 密钥隔离)"]
  end

  subgraph agents["下游编程智能体"]
    AG["Claude Code · Codex · Cursor · OpenCode · DeepSeek Harness · Antigravity"]
  end

  UI -->|"回环 REST"| API
  CLI -->|"回环 REST"| API
  APP -->|"HMAC 存在性授权"| SEC
  IM -->|"出站轮询 / 桥接 WebSocket"| TURN
  API --> REC
  API --> SEC
  API --> STORE
  GW --> STORE
  TURN --> STORE
  SEC -->|"双向验明后推送内存密钥"| MP
  MP -->|"用量暂存文件 (.jsonl)"| STORE
  REC -->|"coffer-mcp-shim、符号链接技能、提供商投射、SessionStart 记忆钩子"| AG
  TURN -->|"驱动本地轮次与会话"| AG
  AG -->|"coffer-mcp-shim (stdio 至 /mcp)"| GW
  AG -->|"按智能体隔离的本地代理令牌"| MP
```

## 支持的编程智能体

Coffer 支持注册六种编程智能体类型。同一产品的 CLI 与 IDE/桌面形态共用同一个配置目录，注册一次即可同时覆盖。每项支持范围均由智能体描述符切面（facets）自动推导——智能体不具备的能力会直接在界面中省略，而不是显示置灰控件：

| 智能体 | 默认配置目录 | MCP 网关与技能 | 模型提供商代理 | 会话开始时的记忆（`SessionStart` 钩子） | 对话、消息渠道与定时任务 | 会话列表 |
| --- | --- | --- | --- | --- | --- | --- |
| **Claude Code** (`claude_code`) | `~/.claude` | ✓ | ✓（Anthropic 协议 + 分档固定） | ✓（`settings.json`） | ✓（Claude Agent SDK） | ✓（列出、恢复、重命名、删除） |
| **OpenAI Codex** (`codex`) | `~/.codex` | ✓ | ✓（Responses 协议 + 模型目录） | ✓（`hooks.json`） | ✓（`codex app-server` JSON-RPC） | ✓（列出、恢复、重命名、删除） |
| **Cursor** (`cursor`) | `~/.cursor` | ✓ | 产品不支持 | 尚未支持¹ | ✓（`cursor-agent -p`） | ✓（`chats/*/store.db`、恢复） |
| **OpenCode** (`opencode`) | `~/.config/opencode` | ✓ | ✓（OpenAI 兼容协议） | 尚未支持¹ | ✓（`opencode run`） | ✓（`opencode.db` 1.x/2.x、恢复、删除） |
| **DeepSeek Harness** (`deepseek_harness`) | `~/.dsh` | ✓ | 尚未支持 | 尚未支持¹ | ✓（`dsh --profile headless`） | ✓（`sessions/` + `session_projcache`） |
| **Google Antigravity** (`antigravity`) | `~/.gemini/config` | ✓ | 产品不支持 | 产品不支持 | 条款不允许² | 产品不支持 |

- **产品不支持**：产品本身未公开自定义模型接入地址、会话开始钩子或对话存储格式。
- **尚未支持**：产品具备机制，Coffer 尚未接入。¹在 Coffer 发起的轮次（消息渠道与定时任务）中，Cursor、OpenCode 和 DeepSeek Harness 已通过轮次提示词获得项目记忆。
- **条款不允许**：²Google 不支持在个人套餐下将 `agy` 包装进第三方工具运行；Antigravity 仅在共享的 `~/.gemini/config` 配置层接入 Coffer。
- 全部六种智能体均支持配置文件只读预览（在你的外部编辑器中打开）及自有 MCP 条目查看与纳入托管；Claude Code 与 Codex 支持插件启用开关与卸载；Claude Code、Codex 与 Cursor 支持原生 Hook 查看。详见[智能体指南](https://wyx-sg.github.io/Coffer/zh/guides/agents)。

## 核心能力与工程亮点

- **分层 MCP 网关与自定义 HTTP 工具**：在一个带命名空间的端点（`<server>__<tool>`）后聚合 stdio 上游、Streamable HTTP 上游及自定义 HTTP API 工具组（一套工具覆盖 `test` / `live` 等多环境，发出请求前做 JSON Schema 参数校验），提供按会话惰性拉起的子进程隔离、按智能体的生效范围（`reach`）白名单及脱敏调用日志。当目录超出默认的 50 个工具预算时，`tools/list` 按过去 90 天调用频次输出分层切片（每个可见服务器至少保留一个工具），其余工具通过 `coffer__search_tools` 以确定性 CJK 双字切分（bigram）+ Schema 加权 BM25 搜索——在 285 个工具 / 22 个服务器的目录上将首轮工具 Schema 提示词开销降低 **~81%**（`28,241 → 5,278` tokens，BM25 `recall@5` `0.51 → 0.79`），网关中位转发开销预算控制在 **`≤ 50 ms`** 以内，且所有已启用且在范围内的工具始终可直接调用。
- **零协议转换本地模型代理**：作为经双向验明的兄弟进程运行在 `127.0.0.1:38471`，在 `coffer-daemon` 重启或升级期间不断开正在进行的 SSE 模型流。逐字节原样转发 Anthropic Messages 与 OpenAI Responses 流量，不做任何协议转换——完整保留 `anthropic-beta` 请求头、提示词缓存与 thinking 签名——同时将上游 API 密钥隔离在代理内存中（智能体仅持有各自的本地代理令牌），并在旁路字节副本上计量流式首 token 时间（TTFT）、互不重叠的 5 分钟 / 1 小时提示词缓存写入与读取、推理 token 及费用，写入暂存文件供单一写入者守护进程摄取至 `runs.db`。
- **防提示词注入的密钥边界**：把以同一用户身份运行、拥有 shell 权限且被提示词注入的编程智能体作为核心防御对象。密钥在静态存储中仅以 Fernet 密文（`~/.coffer/vault/secret/<ref>.enc`）保存，主密钥存于仅限 Coffer Team ID 访问组的 macOS 钥匙串条目中；配置文件、日志、审计记录和同步提交均只保存不透明引用。没有任何 REST 路由、CLI 命令或 MCP 工具会返回密钥明文或主密钥；查看明文、导出 scrypt 加密的主密钥备份，或将已有密钥绑定到任何新命令、URL、请求头槽位及 `coffer run` 本机进程授权，均须在桌面应用中完成真人在场校验（无复用窗口的 `LocalAuthentication` / Touch ID、双向 HMAC 验明、HMAC 封印状态文件，且携带密钥的出站请求绝不跟随跨源重定向）。
- **纯文件知识、项目记忆与 Git 保险库同步**：零向量数据库、零分块流水线、零不透明索引（代码库通过 `import-linter` 契约禁止引入 embedding 库）。知识集是纯 Markdown 文件夹，通过自动渲染的 `coffer-guide` 技能以渐进披露目录呈现，供智能体用原生 `Read` 和 `Grep` 工具按需拉取。共享项目记忆存放在 `vault/memory/projects/<project>/`，由智能体自行写入，并在会话启动时通过 `coffer memory session-start` 在 **`≤ 4 KB`** 预算内交付。`~/.coffer/vault` 本身就是 Git 仓库，每次被接受的写入都是一次写明写入方的校验提交；可选的多机同步通过你自己的 Git 远端执行前置快照与三路合并，遇到冲突立即无损停下。
- **多渠道轮次运行时与定时任务**：通过 Telegram（出站长轮询）或 SeaTalk（无钥匙串权限的独立 `coffer-seatalk-bridge` 出站 WebSocket 进程）在手机上驱动本地编程智能体，无需任何公网入站端口。内置一次性 8 位所有者配对码、按对话 FIFO 轮次排队、连发消息合并、带后台子智能体进度保活的 `300 s` 空闲看门狗，以及在首选终端中一键恢复会话。定时任务（按 cron、间隔或单次计划执行独立文件夹中的 `PROMPT.md`，支持 7 天内漏跑补执行）复用同一个轮次编排器。
- **规格驱动的质量门禁与安全调和**：基于 [OpenSpec](https://github.com/Fission-AI/OpenSpec) 构建（`26` 份能力规格、`2,069+` 个与测试标记逐一核对的验收场景）、`140+` 篇架构决策记录（`docs/decisions/`）、由 `Pydantic → OpenAPI → TypeScript` 自动生成的传输契约（零手写接口类型），以及横跨 `surfaces → application → domain` 的 `20` 条 `import-linter` 架构分层契约。电平触发调和器通过比较并交换指纹（`CONFIG_FILE_STALE` 防覆盖）、保留注释的 `tomlkit` 编辑，以及 `~/.coffer/config-backups/` 下带时间戳的备份，安全收敛 Coffer 写入外部智能体配置的每一项条目。

## 架构与文档导航

- **概览与设计理由**：[为什么选 Coffer](https://wyx-sg.github.io/Coffer/zh/start/why-coffer) · [架构总览](https://wyx-sg.github.io/Coffer/zh/architecture/) · [原则](https://wyx-sg.github.io/Coffer/zh/architecture/principles) · [决策记录](https://wyx-sg.github.io/Coffer/zh/architecture/decisions)（[`docs/decisions/`](./docs/decisions/)）
- **运行时与安全**：[守护进程与进程](https://wyx-sg.github.io/Coffer/zh/architecture/daemon) · [MCP 网关](https://wyx-sg.github.io/Coffer/zh/architecture/mcp-gateway) · [本地模型代理](https://wyx-sg.github.io/Coffer/zh/architecture/model-proxy) · [安全模型](https://wyx-sg.github.io/Coffer/zh/architecture/security)
- **智能体与子系统**：[智能体切面](https://wyx-sg.github.io/Coffer/zh/architecture/agent-facets) · [调和器](https://wyx-sg.github.io/Coffer/zh/architecture/reconciler) · [知识](https://wyx-sg.github.io/Coffer/zh/architecture/knowledge) · [记忆](https://wyx-sg.github.io/Coffer/zh/architecture/memory) · [对话与轮次](https://wyx-sg.github.io/Coffer/zh/architecture/chat) · [保险库同步](https://wyx-sg.github.io/Coffer/zh/architecture/vault-sync)
- **代码分层与契约**：[分层与代码布局](https://wyx-sg.github.io/Coffer/zh/architecture/layering) · [持久化](https://wyx-sg.github.io/Coffer/zh/architecture/persistence) · [OpenSpec 产品契约（`openspec/specs/`）](./openspec/specs/)

## 安装

**系统要求：** git 2.40 或更高版本；一个要连接的编程智能体（Claude Code、Codex、Cursor、OpenCode、DeepSeek Harness 或 Antigravity）。预编译构建只面向 Apple 芯片的 macOS；其他机器请从源码安装（Python 3.12+、Node.js 20）。ripgrep 可选。见[系统要求](https://wyx-sg.github.io/Coffer/zh/start/install#requirements)。

把下面这段粘贴给一个能在你机器上执行命令的编程智能体：

```text
Install Coffer on this machine by following
https://wyx-sg.github.io/Coffer/start/install — pick the install path that fits
this machine. Ask me before running anything with sudo or editing my shell
profile. When it is installed, check it with `coffer daemon status`, then tell me
which coding agents it found here. Do not handle any credentials: if a step needs
a login, tell me what to do instead.
```

也可以自己按[安装指南](https://wyx-sg.github.io/Coffer/zh/start/install)操作。

## 参与贡献

[`AGENTS.md`](./AGENTS.md) 是操作手册，[贡献指南](https://wyx-sg.github.io/Coffer/zh/contributing/)讲流程；`make verify` 是每个改动必须通过的门禁。安全问题请按[安全策略](./SECURITY.md)私下报告。

## 许可证

Copyright © 2026 Asen。Coffer 以 [GNU Affero 通用公共许可证 v3.0 或更高版本](./LICENSE)发布：你可以使用、修改和再分发它；基于它分发或通过网络提供的作品，必须以同一许可证发布并公开源码。
