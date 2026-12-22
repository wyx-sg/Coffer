# v1 → v2 Formal Cutover Runbook (Not Executed Automatically)

> **Status: manual, approval-gated.** No script in this repository performs the real
> `~/.coffer` cutover automatically. Do **not** move, overwrite, or stop the real v1
> vault, process, LaunchAgent, or host configuration unless the user explicitly
> confirms a specific cutover run after reviewing this plan.

## 0. Preconditions

1. `make verify`, `make verify-desktop`, `make verify-fast`, conformance `--impl v2`
   and the desktop Playwright E2E all pass.
2. A signed, notarized `Coffer.app` + DMG exists and
   `scripts/verify-macos-release.sh` passes; keep the v1 `Coffer-v1.app` binary.
3. The isolated rehearsal has already run against `~/.coffer-v2` (a copy, never the
   live `~/.coffer`) with dry-run + full migration, zero data loss, and the real
   review environment (`~/.coffer-v2`, proxy port 38472, channels disabled).
4. There is no in-flight writing or L3 task in v1.

## 1. Dry Run (read-only, safe)

```bash
# Never mutate ~/.coffer; the target must be a distinct staging directory.
coffer migrate from-v1 \
  --source ~/.coffer \
  --target ~/.coffer-v2-cutover-staging \
  --dry-run --json
```

Review the JSON report: secret count/mappings, providers, MCP servers, channels,
skills, knowledge docs and skipped directories (including `vault/backup/work.sql`,
which is moved to `local/backup/work.sql`). Confirm the source tree is unchanged
(`git -C ~/.coffer/vault status` and source checksum).

## 2. Backup (before any switch)

Back up to timestamped paths outside the target, with readback verification:

```bash
TS="$(date +%Y%m%d-%H%M%S)"
cp -a ~/.coffer "$HOME/.coffer.v1-backup-$TS"
cp -a ~/Library/LaunchAgents/dev.coffer.daemon.plist "$HOME/.coffer.v1-backup-$TS/" 2>/dev/null || true
mkdir -p "$HOME/.coffer.v1-backup-$TS/host-configs-backup"
# Copy the 4 hosts' native config files: ~/.claude/CLAUDE.md, ~/.claude.json,
# ~/.claude/settings.json, ~/.codex/config.toml, ~/.codex/AGENTS.md,
# ~/.gemini/** (global instructions/MCP),
# ~/.config/opencode/opencode.json[c], ~/.config/opencode/AGENTS.md
```

If the v1 master key is in Keychain, export an encrypted `.cfk` backup to offline
media first. Verify the backup contains `vault/`, `local/`, `runs.db`, plist and host
configs before continuing.

## 3. Rehearse Rollback

Verify the rollback path in the rehearsal copy before touching `~/.coffer`:
`coffer agents unsync` on v2 → quit v2 → restore the v1 directory copy and host
configs → bootout v2 LaunchAgent → bootstrap v1 LaunchAgent → `work doctor` and
SeaTalk `/status`. Target: under 5 minutes.

## 4. Cutover (only after explicit user confirmation)

1. Freeze v1; exit v1 app, `launchctl bootout gui/$(id -u)/dev.coffer.daemon`,
   confirm `pgrep -fl coffer` has no v1 daemon/proxy/bridge.
2. Preserve v1 app as `/Applications/Coffer-v1.app`; install signed v2
   `/Applications/Coffer.app` and v2 CLI symlink.
3. Run the Keychain-mode migration only through the signed
   `Coffer.app` executable targeting a staging dir, review
   `v1-migration-report.json`, then atomically move
   `~/.coffer` → `~/.coffer.v1-retired-$TS` and staging → `~/.coffer`.
4. Start v2; run `coffer service install`, `coffer agents sync`, update
   `vault/tools/catalog.toml` doctor commands, then run the full smoke:
   `coffer doctor --json`, `work doctor --json`, read-only tool call via Claude/Codex,
   `coffer usage --by-task --json`, `coffer log --mcp --limit 5 --json`, SeaTalk
   `/status` + message smoke, and a simulated destructive call for Menu Bar Touch ID.
5. Keep v1 backups and `Coffer-v1.app` for at least 7 days of normal use.

## 5. Rollback (if any core smoke fails)

1. Run v2 `coffer agents unsync` first so the four hosts are restored cleanly.
2. Quit v2, `launchctl bootout gui/$(id -u)/dev.coffer.daemon`, confirm no v2
   processes remain.
3. Save v2 delta (git diff/patch or temporary branch) so post-cutover vault changes
   are not lost; keep `~/.local/state/work/work.db` untouched.
4. Move failed `~/.coffer` aside, restore `~/.coffer.v1-backup-$TS` to `~/.coffer`,
   restore `/Applications/Coffer-v1.app` → `/Applications/Coffer.app`, bootstrap the
   v1 LaunchAgent plist, restore the four host config backups, launch v1 and verify
   `work doctor`, host sync and SeaTalk `/status`.
5. Keep the failed v2 directory and logs for root-cause analysis.

See also [ADR-0007: End-to-End Encrypted Sync Remote Deferred](../decisions/0007-sync-e2e-encrypted-remote-deferred.md),
[ADR-0006: Sync Local-Only Boundaries](../decisions/0006-sync-local-only-boundaries.md), and [RELEASING.md](../../RELEASING.md).
