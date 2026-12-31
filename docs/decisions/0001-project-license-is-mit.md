# ADR-0001: Project License Is MIT (`v1.0.0+`)

- **Status**: Accepted (supersedes historical AGPL-3.0 licensing on `v0.x` for Axrel v2 / `v1.0.0+`)
- **Date**: 2026-12-16

## Context

Axrel is a local-first AI agent control plane and secret vault designed to run on both personal and corporate developer workstations. Under `AGPL-3.0-or-later`, many enterprise legal and security reviews automatically block local developer tooling due to copyleft compliance policies, even when the tool runs entirely locally without network service redistribution.

### Decision Drivers

- **Zero-friction workstation adoption**: Individual engineers must be able to install Axrel on corporate MacBooks without triggering a months-long legal review.
- **Simple contributor & dependency hygiene**: Contributors and downstream packagers should face zero license-compatibility ambiguity across Rust crates and UI packages.
- **Clear separation from historical `v0.x`**: The clean-slate Rust rewrite (`v1.0.0+`) has zero code lineage from the legacy Python `v0.x` prototype.

## Decision

Starting with the clean-slate Rust `v2` architecture (shipping as `v1.0.0`), Axrel is licensed under the **MIT License** (`LICENSE`, `[workspace.package].license = "MIT"`).

- The frozen historical `v0.x` branch (`v0.x-freeze`) retains its `AGPL-3.0-or-later` license.
- `cargo-deny` (`deny.toml`) is enforced in CI to reject GPL/AGPL transitive dependencies across the Rust workspace.

## Alternatives Considered

- **Retain `AGPL-3.0-or-later` from `v0.x`**: Attractive for preventing closed-source SaaS forks, but rejected because Axrel is local-first workstation software (not a hosted cloud service) — AGPL primarily hurts legitimate corporate developer adoption while protecting a cloud-hosting threat model Axrel intentionally rejects.
- **Apache-2.0 or dual `Apache-2.0 OR MIT`**: Offers an explicit patent grant, but adds NOTICE-file compliance overhead for small downstream integrators. MIT was chosen for maximum legal simplicity, while `cargo-deny` still permits standard `Apache-2.0`/`MIT`/`BSD` crates in the Rust dependency tree.
- **BSL / source-available licensing**: Rejected outright; Axrel is committed to OSI-approved open-source purity (Principle #5).

## Consequences

- **Positive**: Removes legal friction for individual developers and enterprise workstations adopting Axrel, aligning with peer open-source developer tools.
- **Negative / Trade-off**: Permits proprietary forks without source-sharing obligations; every transitive Rust crate must pass `cargo-deny` permissive-license vetting.
- **Revisit Trigger**: Not expected to change; a license change would require consent from all copyright holders and a superseding ADR.
