# Migrating from Legacy Coffer (`~/.coffer`) to Axrel (`~/.axrel`)

> **Legacy migration guide.** Prior to `v1.0.0` GA, this project was developed under the name **Coffer** (`~/.coffer`, `dev.coffer.desktop`, `coffer` CLI). Axrel keeps the core codebase clean without dual-brand runtime baggage; follow this manual guide if you are upgrading from an earlier local Coffer checkout or preview build.

## 1. Stop and Unsync the Legacy Installation

```bash
# Unsync legacy host entries (Claude Code, Codex, Antigravity, OpenCode)
coffer agents unsync || true

# Stop and unload any legacy LaunchAgent
launchctl bootout "gui/$(id -u)/dev.coffer.desktop.daemon" 2>/dev/null || true
launchctl bootout "gui/$(id -u)/dev.coffer.v2.daemon" 2>/dev/null || true
launchctl bootout "gui/$(id -u)/dev.coffer.daemon" 2>/dev/null || true
rm -f ~/Library/LaunchAgents/dev.coffer*.plist
```

If your legacy master key lives in macOS Keychain, export an encrypted `.cfk` backup before removing `Coffer.app`:

```bash
coffer secret key export --out ~/axrel-key-backup.cfk
```

## 2. Copy Vault Data into `~/.axrel`

```bash
# Back up ~/.coffer first
TS="$(date +%Y%m%d-%H%M%S)"
cp -a ~/.coffer "$HOME/.coffer.backup-$TS"

# Move or copy vault/ into ~/.axrel/vault/
mkdir -p ~/.axrel
chmod 700 ~/.axrel
cp -a ~/.coffer/vault ~/.axrel/vault

# Rename internal vault sync metadata directory if present
if [ -d ~/.axrel/vault/.coffer ] && [ ! -e ~/.axrel/vault/.axrel ]; then
  mv ~/.axrel/vault/.coffer ~/.axrel/vault/.axrel
fi
```

Note: encrypted secret ciphertexts (`CF2\x01`) and `.cfk` master key backups remain wire-compatible between legacy Coffer v2 previews and Axrel v1.0.0.

## 3. Install Axrel and Import Your Key

1. Install signed `Axrel.app` (`brew install --cask wyx-sg/tap/axrel` or DMG from GitHub Releases) and launch `Axrel.app`.
2. Import your `.cfk` key backup in **Settings → Security → Import key backup** (or `axrel secret key import ~/axrel-key-backup.cfk`).
3. Reconcile your local AI agent hosts and verify health:

```bash
axrel service install
axrel agents sync
axrel doctor --json
```

See also [v1 → v2 Cutover Runbook](./v1-to-v2-cutover.md) and [Architecture Overview](../architecture/overview.md).
