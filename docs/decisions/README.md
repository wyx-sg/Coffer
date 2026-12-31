# Architecture Decision Records (ADRs)

Axrel uses concise, numbered [MADR](https://adr.github.io/madr/)-style records to document lasting architectural, security, and product-scope decisions.

## Index

| ADR | Title | Status | Date |
|---|---|---|---|
| [0001](./0001-project-license-is-mit.md) | Project License Is MIT (`v1.0.0+`) | Accepted | 2026-12-16 |
| [0002](./0002-apple-silicon-macos-only.md) | Official Releases Target macOS on Apple Silicon Only | Accepted | 2026-12-18 |
| [0003](./0003-macos-privilege-split-and-proxy-socketpair.md) | macOS Privilege Split and Anonymous `socketpair()` Proxy Injection | Accepted | 2026-12-16 |
| [0004](./0004-pull-not-push-tool-gateway-and-no-memory.md) | Pull-Not-Push Tool Gateway, No Memory Subsystem, No Built-In Editors | Accepted | 2026-12-16 |
| [0005](./0005-vault-sync-git-transport-and-newer-wins.md) | Multi-Machine Vault Sync via Single Git Repo, Newer-Wins, and Device Trust | Accepted | 2026-12-18 |
| [0006](./0006-sync-local-only-boundaries.md) | Sync Local-Only Boundaries and `backup/*.sql` Exclusion | Accepted | 2026-12-18 |
| [0007](./0007-sync-e2e-encrypted-remote-deferred.md) | End-to-End Encrypted Sync Remote Deferred | Deferred | 2026-12-18 |
| [0008](./0008-crypto-framing-cf2-and-sealed-local-policy.md) | `CF2\x01` AEAD Secret Framing and HMAC-Sealed Local Policy | Accepted | 2026-12-16 |
| [0009](./0009-channels-isolation-and-external-bridge.md) | Channels Isolation, External NDJSON Bridge, and Local Presence Boundary | Accepted | 2026-12-18 |
| [0010](./0010-triple-uds-control-plane-and-bidirectional-peer-attestation.md) | Triple-Socket UDS Control Plane and Bidirectional Peer Attestation | Accepted | 2027-01-01 |
| [0011](./0011-keychain-isolated-hpke-pairing-and-transactional-key-rotation.md) | Keychain-Isolated HPKE Pairing and Transactional Master-Key Rotation | Accepted | 2027-01-01 |
| [0012](./0012-rust-workspace-layering-and-single-writer-sqlite.md) | Rust 9-Crate Layering, Single-Writer SQLite, and Native Tauri 2 Shell | Accepted | 2027-01-01 |
| [0013](./0013-non-invasive-agent-reconciliation-and-bm25f-tool-discovery.md) | Non-Invasive Agent Reconciliation and In-Process BM25F-Lite Discovery | Accepted | 2027-01-01 |
| [0014](./0014-zero-copy-loopback-llm-proxy-without-protocol-translation.md) | Zero-Copy Loopback LLM Proxy Without Protocol Translation or Price Tables | Accepted | 2027-01-01 |

## When a New ADR Is Required

Add a new numbered file (`NNNN-short-kebab-title.md`) and update the table above whenever a change:

- Alters a security trust boundary, cryptographic primitive, key hierarchy, or platform privilege split.
- Changes an on-disk vault format, sync transport contract, or wire protocol (`openspec/specs/`).
- Adds, removes, or intentionally defers a major product pillar, host target, or release platform.
- Introduces a workspace-wide engineering constraint (license policy, crate boundary, build requirement).

Each ADR must contain `Status`, `Date`, `Context`, `Decision`, `Alternatives Considered` (explaining why rejected options were not chosen), and `Consequences` sections (verified by `scripts/check_docs.py`). Never overwrite an accepted historical decision silently — supersede it with a new ADR that references the prior number. See [docs/architecture/documentation-principles.md](../architecture/documentation-principles.md) for the full documentation taxonomy, ADR template, and authoring rules.
