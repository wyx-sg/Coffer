# v1 → v2 Formal Cutover Runbook (Not Executed Automatically)

> **Status: manual, approval-gated.** No script in this repository performs the real
> `~/.axrel` cutover automatically. Do **not** move, overwrite, or stop the real v1
> vault, process, LaunchAgent, or host configuration unless the user explicitly
> confirms a specific cutover run after reviewing this plan.

## 0. Preconditions

1. `make verify`, `make verify-desktop`, `make verify-fast`, conformance `--impl v2`
   and the desktop Playwright E2E all pass.
2. A signed, notarized `Axrel.app` + DMG exists and
   `scripts/verify-macos-release.sh` passes; keep the v1 `Axrel-v1.app` binary.
3. The isolated rehearsal has already run against `~/.axrel-v2` (a copy, never the
   live `~/.axrel`) with dry-run + full migration, zero data loss, and the real
   review environment (`~/.axrel-v2`, proxy port 38472, channels disabled).
4. There is no in-flight writing or L3 task in v1.

## 1. Dry Run (read-only, safe)

```bash
# Never mutate ~/.axrel; the target must be a distinct staging directory.
axrel migrate from-v1 \
  --source ~/.axrel \
  --target ~/.axrel-v2-cutover-staging \
  --dry-run --json
```

Review the JSON report: secret count/mappings, providers, MCP servers, channels,
skills, knowledge docs and skipped directories (including legacy SQL dumps under
`vault/backup/`, which are moved to `local/backup/`). Confirm the source tree is unchanged
(`git -C ~/.axrel/vault status` and source checksum).

## 2. Backup (before any switch)

Back up to timestamped paths outside the target, with readback verification:

```bash
TS="$(date +%Y%m%d-%H%M%S)"
cp -a ~/.axrel "$HOME/.axrel.v1-backup-$TS"
cp -a ~/Library/LaunchAgents/dev.axrel.daemon.plist "$HOME/.axrel.v1-backup-$TS/" 2>/dev/null || true
mkdir -p "$HOME/.axrel.v1-backup-$TS/host-configs-backup"
# Copy the 4 hosts' native config files: ~/.claude/CLAUDE.md, ~/.claude.json,
# ~/.claude/settings.json, ~/.codex/config.toml, ~/.codex/AGENTS.md,
# ~/.gemini/** (global instructions/MCP),
# ~/.config/opencode/opencode.json[c], ~/.config/opencode/AGENTS.md
```

If the v1 master key is in Keychain, export an encrypted `.cfk` backup to offline
media first. Verify the backup contains `vault/`, `local/`, `runs.db`, plist and host
configs before continuing.

## 3. Rehearse Rollback

Verify the rollback path in the rehearsal copy before touching `~/.axrel`:
`axrel agents unsync` on v2 → quit v2 → restore the v1 directory copy and host
configs → bootout v2 LaunchAgent → bootstrap v1 LaunchAgent → `axrel doctor` and
channel `/status`. Target: under 5 minutes.

## 4. Cutover (only after explicit user confirmation)

1. Freeze v1; exit v1 app, `launchctl bootout gui/$(id -u)/dev.axrel.daemon`,
   confirm `pgrep -fl axrel` has no v1 daemon/proxy/bridge.
2. Preserve v1 app as `/Applications/Axrel-v1.app`; install signed v2
   `/Applications/Axrel.app` and v2 CLI symlink.
3. Run the Keychain-mode migration only through the signed
   `Axrel.app` executable targeting a staging dir, review
   `v1-migration-report.json`, then atomically move
   `~/.axrel` → `~/.axrel.v1-retired-$TS` and staging → `~/.axrel`.
4. Start v2; run `axrel service install`, `axrel agents sync`, update
   `vault/tools/catalog.toml` doctor commands, then run the full smoke:
   `axrel doctor --json`, read-only tool call via Claude/Codex,
   `axrel usage --by-task --json`, `axrel log --mcp --limit 5 --json`, SeaTalk
   `/status` + message smoke, and a simulated destructive call for Menu Bar Touch ID.
5. Keep v1 backups and `Axrel-v1.app` for at least 7 days of normal use.

## 5. Rollback (if any core smoke fails)

1. Run v2 `axrel agents unsync` first so the four hosts are restored cleanly.
2. Quit v2, `launchctl bootout gui/$(id -u)/dev.axrel.desktop.daemon`, confirm no v2
   processes remain.
3. Save v2 delta (git diff/patch or temporary branch) so post-cutover vault changes
   are not lost.
4. Move failed `~/.axrel` aside, restore `~/.axrel.v1-backup-$TS` to `~/.axrel`,
   restore `/Applications/Axrel-v1.app` → `/Applications/Axrel.app`, bootstrap the
   v1 LaunchAgent plist, restore the four host config backups, launch v1 and verify
   `axrel doctor` and host sync.
5. Keep the failed v2 directory and logs for root-cause analysis.

See also [ADR-0007: End-to-End Encrypted Sync Remote Deferred](../decisions/0007-sync-e2e-encrypted-remote-deferred.md),
[ADR-0006: Sync Local-Only Boundaries](../decisions/0006-sync-local-only-boundaries.md), and [RELEASING.md](../../RELEASING.md).
