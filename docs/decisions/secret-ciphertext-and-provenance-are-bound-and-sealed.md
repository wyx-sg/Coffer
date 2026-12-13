# Secret Ciphertext and Supply Provenance Are Bound and Sealed

- **Status:** Accepted
- **Date:** 2026-12-13
- **Related:** `openspec/specs/secret/spec.md`, ADR `only-a-present-human-sees-a-secret-or-sends-it-somewhere-new`

## Context

Coffer's secret boundary defends against a prompt-injected agent running as the same OS user. In a signed release, the agent cannot read the master key from Coffer's Team-ID-scoped Keychain access group, and `bindings.json`, `approvals.json`, and `settings.json` are HMAC-sealed under a key derived from the master key.

Two local-file attacks remained open:

1. **Ciphertext file swap.** Each secret file `vault/secret/<ref>.enc` held a bare Fernet token of the secret value alone. Fernet authenticates that the master key produced the token, not which `ref` it belongs to. A same-user process could copy `vault/secret/github.enc` over `vault/secret/throwaway.enc` (a ref already approved for an attacker-controlled MCP server) and cause Coffer to decrypt and send the GitHub token to the attacker's server.
2. **Unsealed supply provenance.** `SecretBoundary._supplied` trusted creation timestamps in `local/secret-boundary/times.json` and `origin`/`created_for` in `vault/state/secret-notes/notes.json`, neither of which was HMAC-sealed. Editing those JSON files let a same-user process mark an existing secret as freshly supplied for a new destination and bypass approval.

## Decision

1. **Bind every Fernet ciphertext to its `ref`.** `EncryptedSecretStore` encrypts a NUL-prefixed envelope `\x00coffer-secret-v1\n` + canonical JSON `{"ref": ref, "v": value}` (`coffer.domain.secret_envelope`). On decrypt, any bound envelope whose `ref` does not equal the requested ref raises `SecretUnreadable`. Legacy bare ciphertexts remain readable and are re-encrypted once in place at daemon startup (`rebind_legacy`).
2. **HMAC-seal creation times and supply provenance.** `times.json` is wrapped in `SealedJsonStore` under the boundary-state derived key, and `FileBoundaryStore` adds a fourth sealed file `origins.json` storing `(origin, created_for)` per minted ref. In a signed build (`default_on=True`), `_supplied` trusts only sealed `origins.json` and sealed `times.json` — unsealed `notes.json` can never auto-approve a binding.

## Consequences

- Swapping `.enc` files across refs fails deterministically with `SecretUnreadable` before any plaintext leaves memory.
- Hand-editing `times.json` or `origins.json` invalidates the HMAC seal and causes the boundary to require human approval.
- Fernet remains the sole encryption format (preserving principles and `fernet_time.encrypted_at` compatibility without a second key-management layer).
