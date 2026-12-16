# UI/UX 设计原则

Coffer 的视觉与交互体验直接对标顶级 macOS 原生开发者工具：**Linear、Things 3、Raycast 与 OrbStack**。极简克制绝不等于简陋——每一个界面都必须安静、高质感、一眼看懂。

## 1. 静默控制中心（菜单栏优先）

- **默认零窗口。** 90% 的日常交互在 macOS 菜单栏弹窗内完成：Daemon / Proxy 实时状态、今日 Token 与 Cache 命中率、待审批收件箱、以及最近远程会话一键拉起终端续跑。
- 只有在需要浏览全貌或快速切换配置时才打开主窗口；绝不堆砌假大空的统计仪表盘和提醒横幅。

## 2. 信任审批台，而非繁琐 CRUD 表单

- 配置文件（`*.toml`、`*.md`）的编写天然交给编码 Agent 和你喜欢的编辑器；`Coffer.app` 不做臃肿的多标签表单构造器。
- Coffer 最高质感的界面是**审批卡片**（高危 `destructive` 工具调用、新 `secret://` 目的地绑定、Agent 接入提案）。它必须像银行转账确认页一样清晰、不可伪造地高亮真实目标与参数（如 `jira:delete_issue (live) · key: "PROD-402"`）。

## 3. 语义纯粹的导航结构

- 绝不做生硬的 `A & B` 拼凑入口。
- 主窗口只有 **6 个单字侧栏** + **底部固定 `Settings`**：
  - `Tools` — MCP 服务器与声明式 Custom HTTP 工具（`test | LIVE` 环境胶囊、风险标签、`Edit TOML`）
  - `Skills` — 共享 Skills 与 `coffer-guide` 状态
  - `Knowledge` — 纯 Markdown 文档清单与一键外部编辑器打开
  - `Secrets` — `secret://` 加密凭据引用、目的地绑定与 Touch ID 查看
  - `Providers` — Anthropic / OpenAI / Gemini 本地代理路由与实时 Token / Cache 指标
  - `Channels` — Telegram 与外部渠道插件桥接状态
  - `Settings`（固定沉底）— 本机 Agent 接入（Claude Code、Codex、Gemini）、Vault Git 备份（`Push / Pull / .cfk`）、外观主题与通用设置。
- 首次冷启动 `Tools` 为空时，顶部提供可关闭的**一键接入引导卡**，直接识别并连接本机已安装的 Agent。

## 4. 高质感工艺与键盘效率

- **macOS 原生材质**：毛玻璃半透明侧栏、1px 精细描边、精调暖中性明暗双主题、充裕的留白与清晰排版层级。
- **键盘优先**：`⌘K` 全局命令面板两下按键直达任意工具开关、环境切换（`test | LIVE`）、`Vault Push` 或页面跳转。
- **零装饰噪音**：拒绝假图表、拒绝廉价渐变、拒绝无意义红点。色彩只服务于语义（绿 = 正常，琥珀 = `LIVE` / 待审批，红 = 破坏性 / 错误）。
