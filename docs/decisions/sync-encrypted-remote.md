# Sync End-to-End Encrypted Remote: Phased Plan (P3)

- Date: 2026-12-18
- Status: **deferred / not planned for now** (decision 2026-12-18); retained as a future
  design note only. The supported boundary remains private Git transport + encrypted
  `secrets/*.enc` + signed commits/trusted machines + plaintext/deletion/rollback guards,
  with no transport rewrite in `v1.0.0`. Revisit only if a remote zero-trust requirement
  emerges.

## Current Contract (Unchanged)

- `vault/` is one Git repository per `vault_id`; non-secret content is plaintext in the
  remote repository, while `secrets/*.enc` are `CF2` XChaCha20-Poly1305 ciphertext.
- Device identities are Ed25519 (SSH commit signing) with X25519 pairing keys derived
  from the same local seed. Commits are verified against `local/sync/trusted.toml` before
  merge; unsigned or unknown-machine commits stop the round with `unverified_changes`.
- Pending pairing requests live in `.coffer/keyshares/<machine>.request.json`; approved
  vault keys are HPKE-sealed (X25519/HKDF-SHA256/ChaCha20Poly1305) into
  `.coffer/keyshares/<machine>.bin` and deleted locally + pushed away after consumption.
- `sync.toml exclude` / `allow_large` and per-Mac `.git/info/exclude` local-only paths
  remain the escape hatch for files that should not leave a Mac.

## Phased E2E Remote Design

### Phase 1 (opt-in external transport helper)

- Keep Git as the object/history model and delegate remote transport to a user-installed
  helper such as `git-remote-gcrypt`, using a `gcrypt::` remote URL only when the helper
  is present on `PATH`.
- Coffer verifies the helper exists and refuses to fall back to plaintext if a remote is
  configured as encrypted; setup/UI copy states the compatibility and recovery
  implications (passphrase/key custody, no server-side web browsing).
- All policy checks (plaintext hold, deletion breaker, signed commits, rollback guard,
  conflict records) stay in Coffer before objects reach the encrypted transport.
- Acceptance gate: MVP sync conformance passes unchanged; a separate opt-in test covers
  setup with an encrypted helper and verifies the bare remote stores only ciphertext.

### Phase 2 (per-area remotes, e.g. `knowledge/` isolation)

- Split by store/area only if product/security explicitly asks for it: a second remote
  for an area changes the single-`vault_id` merge/conflict/deletion-breaker contract and
  needs its own history, machine descriptors and recovery flow.
- Not implemented implicitly; `local-only` paths are the per-file alternative until a
  decision is made.

## Non-Goals

- No custom cryptography, no server-side key escrow, and no silent fallback from an
  encrypted configuration to plaintext Git.
- No forced history rewrite for already-synced content.
