# Multi-Machine Vault Sync

Axrel syncs `~/.axrel/vault/` across your Macs using **your own private Git repository** as transport, backed by Ed25519 SSH-signed commits, pre-commit plaintext secret scanning, deletion circuit breakers, and Auth-mode HPKE device pairing.

> `~/.axrel/local/` (sealed policies, device seed, HMAC-sealed `trusted.toml`) and `~/.axrel/runs.db` remain strictly machine-local and are never pushed to Git. Requires **Git 2.40+** with SSH signing support. On signed macOS Tier-1 builds, mutating control-plane actions (`admin.sock` writes and Touch ID approvals) run in **Axrel.app** while the zero-Keychain `axrel` CLI provides read-only inspection and status queries.

## 1. Enable Sync on Your First Mac

Create an **empty private Git repository** (GitHub, GitLab, or self-hosted) and authenticate via SSH key or Git credential helper (URLs containing embedded `user:token@` credentials are rejected).

```bash
# Check reachability, auth, and repo state
axrel sync remote check git@github.com:you/axrel-vault.git

# Attach the empty remote and run your first signed round
axrel sync remote set git@github.com:you/axrel-vault.git
axrel sync now
```

Automatic sync turns on by default after setup (30s local debounce + 10m remote fetch). You can pause/resume anytime via `axrel sync pause --for 1h` / `axrel sync resume` or the **Sync** page in `Axrel.app`.

## 2. Join From a Second Mac

On your second Mac (with `Axrel.app` running):

```bash
# Preview downloads, uploads, diffs, and skipped >10 MB files (read-only)
axrel sync join git@github.com:you/axrel-vault.git --dry-run

# Join the existing vault (automatically creates a local backup first)
axrel sync join git@github.com:you/axrel-vault.git
```

Pass `--keep-local` or `--use-synced` if both Macs already contain differing files at the same paths.

## 3. Pair Devices & Transfer the Vault Key (HPKE + 6-Digit SAS)

After joining, the second Mac has a different local master key (`key_differs` prevents secret writes until paired) and is not yet in the first Mac's `local/sync/trusted.toml`.

1. **On the new Mac**, publish a pairing request:
   ```bash
   axrel sync pair
   ```
   Note the printed `request_id` and **6-digit SAS code** for your existing Mac.
2. **On the existing (trusted) Mac**, pull and inspect pending requests:
   ```bash
   axrel sync now
   axrel sync pair --list
   ```
   Verify that the **6-digit SAS code matches** on both Macs, then approve the pairing request in **Axrel.app → Sync** (Touch ID required; the zero-Keychain CLI intentionally omits pairing approval).
   This adds the new Mac's Ed25519 key to HMAC-sealed `local/sync/trusted.toml` and seals the 32-byte master key into `.axrel/keyshares/<machine_id>.bin` via Auth-mode HPKE.
3. **On the new Mac**, pull and consume the keyshare:
   ```bash
   axrel sync now
   # Or explicitly: axrel sync pair --consume
   ```
   Axrel unwraps the key, reloads the daemon and proxy, reseals local policy/bindings, deletes `.axrel/keyshares/<machine_id>.bin` + `.request.json`, and pushes a cleanup commit.

> **Offline backup alternative (`.cfk` v2)**: You can always export an Argon2id-encrypted key backup on Mac 1 (`axrel secret key export --out ~/vault.cfk`) and import it on Mac 2 (`axrel secret key import ~/vault.cfk`, Touch ID gated).

## 4. Handling Conflicts, Holds & Excludes

### Conflicts (Non-Blocking Newer-Wins)

Non-conflicting edits to `mcp.toml`, `providers.toml`, and `skills.toml` are three-way merged automatically by entry name (`toml_edit`). True clashes keep the newer version by author timestamp and record `.axrel/conflicts/<id>.toml` without blocking sync:

```bash
axrel sync conflicts
axrel sync resolve <conflict_id> --keep     # or --other | --edited | --delete
axrel sync resolve <conflict_id> --undo     # undo a recent --other resolution
```

Encrypted `secrets/*.enc` conflicts allow `--keep` or `--other` only and never preview raw bytes.

### Plaintext Secret Holds

If Axrel detects a plaintext token or known secret value in a staged file, it unstages the file into a local hold (omitting the secret value from reports):

```bash
axrel sync holds
# Either edit the file to use secret://<name>, move a TOML value to a secret in the UI,
# or whitelist a verified false-positive blob hash:
axrel sync hold <hold_id> --allow
```

### Deletion Circuit Breakers

Mass deletions (`>= 20` files or `>= 5` files exceeding `50%` of a vault area; renames with identical blobs are not counted) trip a hold:

```bash
axrel sync holds
axrel sync hold <hold_id> --restore   # undo unintended outbound deletions
axrel sync hold <hold_id> --apply     # explicitly confirm intended deletions
```

### Local-Only Files & Large Assets

Files over `10 MB` (configurable in `.axrel/sync.toml` `max_file_size`) are skipped and listed under **Not synced**. Untracked files can be excluded per-Mac in `.git/info/exclude` via the Sync UI (`Keep local only`), or explicitly synced via `allow_large` (`Sync anyway`). `backup/*.sql` dumps are ignored by default (see [ADR-0006](../decisions/0006-sync-local-only-boundaries.md)).

### Rotating the Vault Master Key

If a device is lost or you want to rotate the root key, run `axrel sync rotate-key` (Touch ID gated): Axrel generates a new 32-byte key, re-encrypts all `vault/secrets/*.enc`, clears stale keyshares, reseals local stores, and pushes a signed round.
