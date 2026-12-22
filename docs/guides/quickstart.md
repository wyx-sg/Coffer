# Quickstart

Get Coffer running on macOS (Apple Silicon, macOS 13.0+) and wire up your first model provider, local agent host, and tool in under 5 minutes.

## 1. Install Coffer

### Homebrew Cask (recommended)

```bash
brew install --cask wyx-sg/tap/coffer
```

### GitHub Releases

Download the signed, notarized `Coffer_<version>_aarch64-apple-darwin.dmg` from [GitHub Releases](https://github.com/wyx-sg/Coffer/releases) and drag `Coffer.app` into `/Applications`. A standalone `aarch64-apple-darwin` CLI tarball (`coffer` + `coffer-proxy`) is also published for CLI-only workflows.

Optionally add the bundled CLI to your `PATH` (or symlink it into `/usr/local/bin/coffer`):

```bash
ln -sf /Applications/Coffer.app/Contents/MacOS/coffer /usr/local/bin/coffer
```

## 2. Launch and Verify

1. Open **Coffer.app** — it starts in your macOS Menu Bar and launches the local UDS daemon (`~/.coffer/run/daemon.sock`) plus `coffer-proxy` (`127.0.0.1:38471`).
2. Confirm health and active security tier:

```bash
coffer status
coffer doctor --json
```

Signed release builds report `security_tier: "macos-hardened"`. Optionally enable login autostart:

```bash
coffer service install
```

## 3. Add Your First Secret & Model Provider

Store an upstream API key encrypted at rest (`CF2\x01`) without putting plaintext in shell history:

```bash
printf '%s' "$ANTHROPIC_API_KEY" | coffer secret set anthropic-key --stdin
```

Register the provider:

```bash
coffer provider add \
  --name anthropic \
  --kind anthropic \
  --base-url https://api.anthropic.com \
  --secret secret://anthropic-key \
  --model claude-sonnet-4-5
```

Approve the new `provider:anthropic@https://api.anthropic.com:443` secret destination binding via Touch ID in the **Coffer Menu Bar → Approval Inbox**, then verify provider reachability:

```bash
coffer provider health anthropic --refresh
```

## 4. Project Into Your Coding Agents

Project the provider into **Claude Code**, **Codex**, or **OpenCode** (Antigravity does not support provider projection and returns `provider_projection_unsupported`):

```bash
coffer provider project --agent claude --provider anthropic --model claude-sonnet-4-5
```

Sync skills, `coffer-guide`, the `coffer` MCP gateway entry, and `vault/instructions/global.md` into your installed hosts (**Claude Code**, **Codex**, **Antigravity**, **OpenCode**):

```bash
coffer agents sync
coffer agents status
```

All agent projections are non-invasive: run `coffer agents unsync` or `coffer provider deproject` at any time to restore your hosts cleanly.

## 5. Call Your First Tool

Create a declarative HTTP tool group under `~/.coffer/vault/http-tools/` (see [docs/protocols/http-tools-schema.md](../protocols/http-tools-schema.md)) or register an upstream MCP server (`coffer mcp add ...`). Then discover and preview tools safely:

```bash
# Two-hop BM25F discovery (returns Top-3 with schemas)
coffer tool search "get issue"

# Dry-run renders URL/headers with [REDACTED secret://...] and sends zero network traffic
coffer tool call jira:get_issue --args '{"key":"PROJ-1"}' --dry-run

# Execute (pipe JSON args via --stdin for complex payloads)
echo '{"key":"PROJ-1"}' | coffer tool call jira:get_issue --stdin --json
```

If a tool is `destructive` (or targets a `live` environment with `require_confirm = true`), Coffer returns `403 approval_required` with an `approval_id`. Approve it via Touch ID in `Coffer.app`, then re-run with `--approval-id <id>`.
