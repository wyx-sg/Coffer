# Quickstart

Get Axrel running on macOS (Apple Silicon, macOS 13.0+) and wire up your first model provider, local agent host, and tool in under 5 minutes.

## 1. Install Axrel

### Homebrew Cask (recommended)

```bash
brew install --cask wyx-sg/tap/axrel
```

### GitHub Releases

Download the signed, notarized `Axrel_<version>_aarch64-apple-darwin.dmg` from [GitHub Releases](https://github.com/wyx-sg/Axrel/releases) and drag `Axrel.app` into `/Applications`. A standalone `aarch64-apple-darwin` CLI tarball (`axrel` + `axrel-proxy`) is also published for CLI-only workflows.

Optionally add the bundled CLI to your `PATH` (or symlink it into `/usr/local/bin/axrel`):

```bash
ln -sf /Applications/Axrel.app/Contents/MacOS/axrel /usr/local/bin/axrel
```

## 2. Launch and Verify

1. Open **Axrel.app** — it starts in your macOS Menu Bar and launches the local UDS daemon (`~/.axrel/run/{agent,group,admin}.sock` + `daemon.sock` compat symlink) plus `axrel-proxy` (`127.0.0.1:38471`).
2. Confirm health and active security tier:

```bash
axrel status
axrel doctor --json
```

Signed release builds report `security_tier: "macos-hardened"`. On signed macOS Tier 1, `admin.sock` default-denies mutating writes from unsigned peers (including the zero-Keychain CLI), so perform secret, provider, agent-sync, and sync administration inside **Axrel.app** (the CLI examples below work directly in dev/headless sessions and read-only queries work everywhere). Optionally enable login autostart:

```bash
axrel service install
```

## 3. Add Your First Secret & Model Provider

In signed macOS release builds (**Axrel.app**):
1. Open **Secrets → Add secret** to store your upstream API key encrypted at rest (`CF2\x01`), e.g. `anthropic-key`.
2. Open **Providers → Add provider**, choose `Anthropic`, set `https://api.anthropic.com`, bind `secret://anthropic-key`, and add model `claude-sonnet-4-5`.
3. Approve the new `provider:anthropic@https://api.anthropic.com:443` secret destination binding via Touch ID in the **Axrel Menu Bar → Approval Inbox**, then click **Check** to verify reachability.

> **Dev / Headless CLI equivalent** (non-Tier-1 builds):
>
> ```bash
> printf '%s' "$ANTHROPIC_API_KEY" | axrel secret set anthropic-key --stdin
> axrel provider add --name anthropic --kind anthropic \
>   --base-url https://api.anthropic.com --secret secret://anthropic-key --model claude-sonnet-4-5
> axrel provider health anthropic --refresh
> ```

## 4. Project Into Your Coding Agents

In **Axrel.app**:
1. Open **Agents**, select **Claude Code**, **Codex**, or **OpenCode** (Antigravity does not support provider projection and returns `provider_projection_unsupported`), and pick your projected provider + model.
2. Click **Sync to agents** to symlink skills, `axrel-guide`, the `axrel` MCP gateway entry, and `vault/instructions/global.md` into your installed hosts.

Verify host status from any terminal (read-only):

```bash
axrel agents status
```

> **Dev / Headless CLI equivalent**: `axrel provider project --agent claude --provider anthropic --model claude-sonnet-4-5` and `axrel agents sync`. All agent projections are non-invasive: run `axrel agents unsync` or `axrel provider deproject` (or toggle off in `Axrel.app`) at any time to restore your hosts cleanly.

## 5. Call Your First Tool

Create a declarative HTTP tool group under `~/.axrel/vault/http-tools/` (see [docs/protocols/http-tools-schema.md](../protocols/http-tools-schema.md)) or register an upstream MCP server (`axrel mcp add ...`). Then discover and preview tools safely:

```bash
# Two-hop BM25F discovery (returns Top-3 with schemas)
axrel tool search "get issue"

# Dry-run renders URL/headers with [REDACTED secret://...] and sends zero network traffic
axrel tool call jira:get_issue --args '{"key":"PROJ-1"}' --dry-run

# Execute (pipe JSON args via --stdin for complex payloads)
echo '{"key":"PROJ-1"}' | axrel tool call jira:get_issue --stdin --json
```

If a tool is `destructive` (or targets a `live` environment with `require_confirm = true`), Axrel returns `403 approval_required` with an `approval_id`. Approve it via Touch ID in `Axrel.app`, then re-run with `--approval-id <id>`.
