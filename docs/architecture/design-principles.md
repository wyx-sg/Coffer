# Design Principles

Coffer's UI/UX bar matches flagship native macOS developer tools: **Linear, Things 3, Raycast, and OrbStack**. Minimal and restrained never means bare or utilitarian — every surface must feel calm, high-craft, and unmistakable.

## 1. Calm Control Center (Menu Bar First)

- **Zero-window by default.** 90% of daily interaction lives in the macOS Menu Bar anchored panel: live Daemon/Proxy health, today's token & cache-hit ratio, the Approval Inbox, and 1-click copy of resume commands for recent channel conversations (latest 3).
- The main window opens only when you want spatial overview or management — never to nag you with KPI dashboards, onboarding marketing cards, or notification banners.

## 2. Trust Surface Over CRUD Forms

- The highest-craft UI in Coffer is the **Approval Card**. It displays the daemon-computed canonical target/kind/secret and parameter digest (`secret_destination_binding`, `provider:corp@https://gw.example.com:443`, `jira:delete_issue (live)`, `sha256:…`) with bank-grade clarity and zero ambiguity; it never renders client-supplied approval summaries.
- Signed builds never expose a global kill-switch for approvals. Touch ID/presence gates destructive calls, new secret destinations, reveals, key export/import and risk downgrades.

## 3. Semantic Purity in Navigation

- Never cram unrelated concepts into `A & B` sidebar items.
- The main window has **7 single-word object destinations** in the sidebar:
  - `Agents` — four fixed hosts (Claude Code, Codex, Antigravity, OpenCode): cards, model/provider projection, and per-host Skills / MCP servers / channel-only Sessions (including adopt of agent-owned skills and MCP entries)
  - `Tools` — MCP servers (tools, prompts, resources, logs) and declarative HTTP tool groups (`test | LIVE`, read-only TOML, minimal Test drawer); per-tool enable switch, risk override (upgrades immediate, downgrades via `policy_downgrade` approval) and per-agent reach
  - `Skills` — card library, Requirements banner/drawer, Import, Unmanaged adopt, History/rollback; no embedded SKILL.md editor or standalone CLIs page
  - `Knowledge` — Global instructions fixed card (host delivery status, Sync to agents, create/open external editor), collection cards (docs/sources/health), collection page with Documents / Sources / Problems tabs, folder + status/type filters, create-only New document/New collection, trash Undo, link checks, agent search test, copy fix/tidy prompts; documents open directly in the external editor (no preview drawer)
  - `Secrets` — encrypted `secret://` cards with readable labels, destinations/bindings, revoke, replace, presence-gated reveal and delete
  - `Providers` — proxy telemetry bar (today's basic usage), provider cards, health probes, endpoint/model IDs and projection usage
  - `Channels` — channel cards, minimal Add dialog, Overview (owners, pairing, send test, all channel conversations) and full Settings form for `ChannelConfig`
- The sidebar also includes `Sync` alongside the seven object destinations, and the footer pins `Settings`. `/sync` is Git transport + Coffer policy: status and needs-you queue, auto sync (default on, 30s debounce + 10m interval, pause/resume), machine cards, history, conflict detail (newer-wins temporary resolution with review), setup/join flow, restore and stop-syncing danger zone. `Settings` has `General`, `Security`, `Backup & data`, `Service`, `About`; Backup & data links to Sync instead of duplicating remote forms.
- No Overview, Conversations, Memory, Scheduled Tasks, Activity, standalone CLIs, or generic bulk-admin pages. Empty states are concise and contextual; no duplicated first-run onboarding cards.

## 4. Visual Craft, Brand Identity & Tactile Motion

- **Flagship macOS craft — never a bare wrapper**: token-only Warm Stone light / Obsidian dark themes, frosted sidebar material, soft elevation and specular hairlines, generous breathing room, and concise Figtree / JetBrains Mono typography. UI aims for polish and clarity, never a crude utilitarian table.
- **Unified Card System**: card pages use compact auto-height `EntityCard` grids (responsive 2 columns when wide, 1 narrow) with consistent icon tile, title/pill, mono subtitle, inline label/value facts and actions only when needed (no redundant `Open` button; row-level enable states use a toggle switch); skeletons and empty states share the same geometry. Entities: 7 Agents/Tools/Skills/Secrets/Providers/Channels-style objects, collections and sessions lists use consistent status vocabulary (`ok/info/pending/warn/error/off/absent`).
- **Dedicated Brand Avatars & Custom Iconography**: official SVG brand marks for supported agents (Claude Code, Codex, Antigravity, OpenCode), model providers (Anthropic, OpenAI, Gemini), and channels (Telegram, SeaTalk) — never generic monochrome placeholder boxes.
- **Purposeful Motion & Micro-Interactions**: spring-eased popover/modal entrances (`cubic-bezier(0.16, 1, 0.3, 1)`), smooth `test | LIVE` transitions, subtle card hover elevation, live health pulse dots, and reduced-motion fallbacks.
- **Keyboard-first**: `⌘K` command palette searches objects/actions/pages; `⌘F` focuses page search; Esc unwinds search then blur; destructive actions, LIVE switches and approvals are never executed from `⌘K`.
- **Zero noisy clutter**: no fake KPI charts, no rainbow gradients, no price tables, no unrequested notification badges. Color is reserved strictly for semantic clarity.

## 5. Frontend Craft & Engineering Standards (Non-Negotiable)

1. **Token-Only Theming & Typography**: every surface, border, text, and semantic tint comes from CSS design tokens (Warm Stone light + Obsidian dark); zero hardcoded hex colors inside components. Bundle `Figtree` and `JetBrains Mono` locally with `tabular-nums` for metrics, timestamps, and digests.
2. **Native macOS Materiality & Safe Areas**: frosted vibrancy on sidebars/drawers/popovers, 1px specular hairlines, reserved top sidebar inset for macOS traffic lights, 200px sidebar with title bar.
3. **Official Brand Vector Assets**: render agent/provider/channel marks from bundled official light/dark SVG assets in `src/assets/brand/`.
4. **Zero Fake Cards or Doc Stubs**: never render read-only placeholder text like `"configured via *.toml"` instead of configuration. Product configuration forms (Agents model projection, Tools policy/reach, Channels settings, Providers, Secrets, Settings) perform real daemon mutations; only declarative content files (HTTP tool TOML, SKILL.md, knowledge Markdown, global.md) hand off to external editors.
5. **Overflow, A11y & i18n Discipline**: long URLs, commands and digests wrap safely (`overflow-wrap: anywhere`/`break-all`) with no page horizontal overflow; cards are keyboard reachable; dialogs trap focus and return focus; UI supports English and 简体中文 and System/Light/Dark theme.
6. **Error & Safety Contracts**: errors show `error_code`, message, `next_action`, and Copy diagnostics; configuration writes carry revisions with 409 conflict handling; LIVE switches, deletes and destructive actions require explicit confirmation; API errors never masquerade as daemon unreachable on non-JSON bodies.
7. **Visual Bar & Real Browser Gate**: every major UI change must be verified live against the real Rust daemon via `make verify-e2e` across all pages, Settings, Menu Bar, dark mode, both window sizes, and `⌘K`.
