# Design Principles

Coffer's UI/UX bar matches flagship native macOS developer tools: **Linear, Things 3, Raycast, and OrbStack**. Minimal and restrained never means bare or utilitarian — every surface must feel calm, high-craft, and unmistakable.

## 1. Calm Control Center (Menu Bar First)

- **Zero-window by default.** 90% of daily interaction lives in the macOS Menu Bar popover: live Daemon/Proxy health, today's token & cache-hit ratio, the Approval Inbox, and 1-click resume for recent remote sessions.
- The main window opens only when you want spatial overview or quick management — never to nag you with KPI dashboards or notification banners.

## 2. Trust Surface Over CRUD Forms

- Because coding agents and your editor handle authoring (`*.toml`, `*.md`), `Coffer.app` does not bury you in multi-tab form builders.
- The highest-craft UI in Coffer is the **Approval Card** (Touch ID for `destructive` tool calls, new `secret://` destination bindings, and agent proposals). It displays exact canonical targets and parameter digests (`jira:delete_issue (live) · key: "PROD-402"`) with bank-grade clarity and zero ambiguity.

## 3. Semantic Purity in Navigation

- Never cram unrelated concepts into `A & B` sidebar items.
- The main window has **6 single-word destinations** plus **`Settings` pinned at the bottom**:
  - `Tools` — MCP servers & declarative Custom HTTP tools (`test | LIVE` environment pills, risk badges, `Edit TOML`)
  - `Skills` — Shared agent skills and `coffer-guide` status
  - `Knowledge` — Pure Markdown docs index and 1-click external editor handoff
  - `Secrets` — `secret://` encrypted references, destination bindings, and Touch ID reveal
  - `Providers` — Anthropic / OpenAI / Gemini proxy routing and live token/cache metrics
  - `Channels` — Telegram & external channel bridge status
  - `Settings` (pinned bottom) — Connected local agents (Claude Code, Codex, Gemini), Vault Git backup (`Push / Pull / .cfk`), appearance, and general preferences.
- Empty `Tools` state shows a clean, dismissible **First-Run Onboarding** card to connect detected local agents in one click.

## 4. Visual Craft & Keyboard Velocity

- **Native macOS materials**: frosted vibrancy sidebar, 1px hairline borders, balanced warm-neutral light and dark themes, generous whitespace, and SF Pro / Inter typographic hierarchy.
- **Keyboard-first**: `⌘K` command palette reaches any tool toggle, environment switch (`test | LIVE`), `Vault Push`, or page jump in under two keystrokes.
- **No decorative clutter**: zero fake charts, zero rainbow gradients, zero unrequested badges. Color is reserved strictly for meaning (emerald = healthy, amber = `LIVE` / approval required, red = destructive / error).
