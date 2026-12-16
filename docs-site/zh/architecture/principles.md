# 核心原则

Coffer 的最高宪法。当 Spec、文档或代码与本原则冲突时，**以本原则为准**。

## 1. 始终本机优先（Local-First, Always）

- 你的 Vault（`~/.coffer/vault/`）、加密密钥、审计记录与本地 LLM 代理全部运行在你的设备上，没有 Coffer 云端服务器。
- 无账号、无强制遥测、无中心化控制面。备份与换机迁移直接使用你自己的私有 Git 仓库（`coffer vault push / pull / init --from`）。
- Coffer 是单人基础设施；只为多租户企业后台存在的功能一律不做。

## 2. 给能力，绝不给密钥（Capabilities, Never Keys）

- AI Agent 默认被视为**可能遭受提示注入的同用户不可信进程**。
- Agent 只获得受限的工具调用能力，永远不会在配置文件、提示词或工具返回中看到明文 API Key、Token 或主密钥。
- 密钥引用（`secret://<name>`）落盘采用 `XChaCha20-Poly1305` + `HKDF-SHA256` 域隔离派生子密钥，并将 `ref` 认证进 AAD，仅在执行瞬间于内存注入。
- 权限域物理隔离：在 macOS 上，只有签名公证的 `Coffer.app` 持有 Keychain 访问组与 Touch ID（`LAContext`）；`coffer` CLI、工具执行器、MCP 兼容桥与代理均持有**零 Keychain 权限**。
- 签发版永不提供审批边界的全局关闭开关，也永不静默退化为明文密钥文件；Linux / 无头环境通过 `coffer status` 如实汇报当前安全边界层级。

## 3. 原生面向 AI 构建（AI-Native by Construction）

- **Agent 是高频操作员，人类是最终拍板者。** 繁琐的配置编写、工具接入与排错面向编码 Agent（Claude Code、Codex、Gemini）优化：纯文本声明式文件（`*.toml`、`*.md`）+ 机器可读 CLI 契约（`--json`、结构化 `error_code`、`request_state`、`next_action`、`--dry-run`、`coffer doctor --json`）。
- **Agent 提案，人类签批（Agent-Propose, Human-Approve）。** Agent 可以替你写好新 HTTP 工具、MCP 接入或密钥引用草稿，但任何新密钥目的地绑定、高危破坏性调用或风控降级默认处于 `Pending` 态，必须由人类明确签批（macOS Touch ID / Linux `/dev/tty` 确认）后才生效。
- **按需拉取，零强迫 Token 税（Pull, not push）。** 绝不把上百个闲置工具 Schema 或未请求的记忆塞进每轮上下文；工具按需检索调用（`coffer tool search / call --stdin` + 可选薄 MCP 桥），知识库只暴露极简渐进目录。
- **写操作显式失败语义（`request_state`）。** 每次调用诚实返回 `not_sent | sent_unknown | completed`；仅明确只读且 `not_sent` 时允许自动重试，写操作绝不盲目重放，`destructive` 操作强制走参数摘要（`args_sha256`）绑定的人工确认。

## 4. 非侵入式 Agent 所有权（Non-Invasive Agent Ownership）

- Coffer 绝不替代你的原生 Agent 客户端，也绝不制造锁定。
- Skills 通过符号链接同步到各家 Agent 原生目录；卸载 Coffer 后 Claude Code、Codex、Gemini 照常运行。
- Agent 或专业编辑器已经做得很好的事，Coffer 绝不重造（不做内置聊天框、不做文档转档器、不做 Markdown 编辑器、不做定时任务调度器）。

## 5. 小而精，纯粹开源（Small, Sharp, and Open-Source Pure）

- **Desktop + CLI 双一等公民，无浏览器 Web 版。** `Coffer.app`（macOS 菜单栏 + 6 单字侧栏 + 底部 Settings）与 `coffer` CLI 能力完全对等。
- **极致克制。** 拒绝仪表盘卡片、权限矩阵、价格表与后台堆砌；每一行代码都必须证明自己的存在价值。
- **100% 自包含开源。** MIT 协议、零闭源打包依赖、零外部私有画布门禁、30 秒内可完成验证的极速 Rust 工程体系。
