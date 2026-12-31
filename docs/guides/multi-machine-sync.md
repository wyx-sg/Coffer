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

After joining, the second Mac has a different local master key (`key_differs` prevents secret writes until paired) and is not yet in the first Mac's HMAC-sealed `local/sync/trusted.toml`. Each Mac's X25519 pairing private key (`pairing-x25519-v1`) lives exclusively inside macOS Data Protection Keychain — never derived from plaintext `device.seed` — so same-UID agents cannot recover the master key from Git history ([ADR-0011](../decisions/0011-keychain-isolated-hpke-pairing-and-transactional-key-rotation.md)).

1. **On the new Mac (in `Axrel.app → Sync`)**, click **Pair with another Mac…** (or **Pair Mac…**) → **Create pairing request**.
   Axrel publishes `.axrel/keyshares/<machine_id>.request.json` and displays the **6-digit SAS code** for your existing Mac.
2. **On the existing (trusted) Mac (in `Axrel.app → Sync`)**, click **Sync now** (or **Review pairing…** → **Refresh requests**).
   Verify that the **6-digit SAS code matches** on both Macs, then click **Approve with Touch ID**.
   This adds the new Mac's Ed25519 signing key and X25519 pairing public key to HMAC-sealed `local/sync/trusted.toml` and seals the 32-byte master key into `.axrel/keyshares/<machine_id>.bin` via Auth-mode HPKE.
3. **On the new Mac (in `Axrel.app → Sync → Pair Mac…`)**, verify the 6-digit code and click **Complete pairing with Touch ID**.
   Axrel unwraps the key using its Keychain pairing secret, reloads the daemon and proxy, reseals local policy/bindings, retires its prior fingerprint, deletes `.axrel/keyshares/<machine_id>.bin` + `.request.json`, and pushes a cleanup commit.

> **Offline backup alternative (`.cfk` v2)**: You can always export an Argon2id-encrypted key backup in **Settings › Security** (`Export key backup`, Touch ID gated) and import it on the second Mac (`Import key backup`). In unsigned dev builds, `axrel sync pair` / `axrel sync pair --list` / `axrel sync pair --consume` remain available for automated conformance testing.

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

If a device is lost or you want to rotate the root key, open **Axrel.app → Settings → Security → Rotate master key** (Touch ID gated; works both with and without Sync configured). Axrel generates a new 32-byte key, atomically re-encrypts all `vault/secrets/*.enc`, reseals local stores, retires the previous key fingerprint against replay, re-seals keyshares for trusted peers from HMAC-sealed `trusted.toml`, and pushes a signed round when Sync is configured. If a crash interrupts rotation mid-flight, **Settings → Security → Recover rotation** reloads the persisted Keychain key and finishes recovery safely.
