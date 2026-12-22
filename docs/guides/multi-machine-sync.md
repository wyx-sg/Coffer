# Multi-Machine Vault Sync

Coffer syncs `~/.coffer/vault/` across your Macs using **your own private Git repository** as transport, backed by Ed25519 SSH-signed commits, pre-commit plaintext secret scanning, deletion circuit breakers, and Auth-mode HPKE device pairing.

> `~/.coffer/local/` (sealed policies, device seed, trusted machines) and `~/.coffer/runs.db` remain strictly machine-local and are never pushed to Git. Requires **Git 2.40+** with SSH signing support.

## 1. Enable Sync on Your First Mac

Create an **empty private Git repository** (GitHub, GitLab, or self-hosted) and authenticate via SSH key or Git credential helper (URLs containing embedded `user:token@` credentials are rejected).

```bash
# Check reachability, auth, and repo state
coffer sync remote check git@github.com:you/coffer-vault.git

# Attach the empty remote and run your first signed round
coffer sync remote set git@github.com:you/coffer-vault.git
coffer sync now
```

Automatic sync turns on by default after setup (30s local debounce + 10m remote fetch). You can pause/resume anytime via `coffer sync pause --for 1h` / `coffer sync resume` or the **Sync** page in `Coffer.app`.

## 2. Join From a Second Mac

On your second Mac (with `Coffer.app` running):

```bash
# Preview downloads, uploads, diffs, and skipped >10 MB files (read-only)
coffer sync join git@github.com:you/coffer-vault.git --dry-run

# Join the existing vault (automatically creates a local backup first)
coffer sync join git@github.com:you/coffer-vault.git
```

Pass `--keep-local` or `--use-synced` if both Macs already contain differing files at the same paths.

## 3. Pair Devices & Transfer the Vault Key (HPKE + 6-Digit SAS)

After joining, the second Mac has a different local master key (`key_differs` prevents secret writes until paired) and is not yet in the first Mac's `local/sync/trusted.toml`.

1. **On the new Mac**, publish a pairing request:
   ```bash
   coffer sync pair
   ```
   Note the printed `request_id` and **6-digit SAS code** for your existing Mac.
2. **On the existing (trusted) Mac**, pull and inspect pending requests:
   ```bash
   coffer sync now
   coffer sync pair --list
   ```
   Verify that the **6-digit SAS code matches** on both Macs, then approve (gates on Touch ID in `Coffer.app`):
   ```bash
   coffer sync approve <request_id>
   ```
   This adds the new Mac's Ed25519 key to `local/sync/trusted.toml` and seals the 32-byte master key into `.coffer/keyshares/<machine_id>.bin` via Auth-mode HPKE.
3. **On the new Mac**, pull and consume the keyshare:
   ```bash
   coffer sync now
   # Or explicitly: coffer sync pair --consume
   ```
   Coffer unwraps the key, reloads the daemon and proxy, reseals local policy/bindings, deletes `.coffer/keyshares/<machine_id>.bin` + `.request.json`, and pushes a cleanup commit.

> **Offline backup alternative (`.cfk` v2)**: You can always export an Argon2id-encrypted key backup on Mac 1 (`coffer secret key export --out ~/vault.cfk`) and import it on Mac 2 (`coffer secret key import ~/vault.cfk`, Touch ID gated).

## 4. Handling Conflicts, Holds & Excludes

### Conflicts (Non-Blocking Newer-Wins)

Non-conflicting edits to `mcp.toml`, `providers.toml`, and `skills.toml` are three-way merged automatically by entry name (`toml_edit`). True clashes keep the newer version by author timestamp and record `.coffer/conflicts/<id>.toml` without blocking sync:

```bash
coffer sync conflicts
coffer sync resolve <conflict_id> --keep     # or --other | --edited | --delete
coffer sync resolve <conflict_id> --undo     # undo a recent --other resolution
```

Encrypted `secrets/*.enc` conflicts allow `--keep` or `--other` only and never preview raw bytes.

### Plaintext Secret Holds

If Coffer detects a plaintext token or known secret value in a staged file, it unstages the file into a local hold (omitting the secret value from reports):

```bash
coffer sync holds
# Either edit the file to use secret://<name>, move a TOML value to a secret in the UI,
# or whitelist a verified false-positive blob hash:
coffer sync hold <hold_id> --allow
```

### Deletion Circuit Breakers

Mass deletions (`>= 20` files or `>= 5` files exceeding `50%` of a vault area; renames with identical blobs are not counted) trip a hold:

```bash
coffer sync holds
coffer sync hold <hold_id> --restore   # undo unintended outbound deletions
coffer sync hold <hold_id> --apply     # explicitly confirm intended deletions
```

### Local-Only Files & Large Assets

Files over `10 MB` (configurable in `.coffer/sync.toml` `max_file_size`) are skipped and listed under **Not synced**. Untracked files can be excluded per-Mac in `.git/info/exclude` via the Sync UI (`Keep local only`), or explicitly synced via `allow_large` (`Sync anyway`). `backup/*.sql` dumps are ignored by default (see [ADR-0006](../decisions/0006-sync-local-only-boundaries.md)).

### Rotating the Vault Master Key

If a device is lost or you want to rotate the root key, run `coffer sync rotate-key` (Touch ID gated): Coffer generates a new 32-byte key, re-encrypts all `vault/secrets/*.enc`, clears stale keyshares, reseals local stores, and pushes a signed round.
