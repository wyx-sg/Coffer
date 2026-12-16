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

## 4. Visual Craft, Brand Identity & Tactile Motion

- **Flagship macOS craft — never a bare wrapper**: Frosted vibrancy sidebar (`backdrop-filter` glassmorphism), multi-layered soft card elevation, specular hairline borders, balanced warm-stone light and obsidian dark themes, generous breathing room, and crisp SF Pro / Inter typographic hierarchy.
- **Dedicated Brand Avatars & Custom Iconography**: Every agent (**Claude Code**, **Codex**, **Gemini**), model provider (**Anthropic**, **OpenAI**, **Google Gemini**, custom gateways), channel (**Telegram**, external bridges), and tool group renders with its own crisp, recognizable vector avatar/emblem inside crafted cards — never generic monochrome placeholder boxes.
- **Purposeful Motion & Micro-Interactions**: Spring-eased popover/modal entrances (`cubic-bezier(0.16, 1, 0.3, 1)`), smooth segmented environment pill transitions (`test | LIVE`), subtle card hover elevation & border glow, live status pulse on active Daemon/Proxy health dots, and a tactile Touch ID fingerprint animation on the Approval Card.
- **Keyboard-first**: `⌘K` command palette reaches any tool toggle, environment switch (`test | LIVE`), `Vault Push`, or page jump in under two keystrokes.
- **Zero noisy clutter**: No fake KPI charts, no rainbow gradients, no unrequested notification badges. Color is reserved strictly for semantic clarity (emerald = healthy, amber = `LIVE` / approval required, red = destructive / error).
