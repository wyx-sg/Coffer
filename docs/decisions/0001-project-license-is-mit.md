# ADR-0001: Project License Is MIT (`v1.0.0+`)

- **Status**: Accepted (supersedes historical AGPL-3.0 licensing on `v0.x` for Coffer v2 / `v1.0.0+`)
- **Date**: 2026-12-16

## Context

Coffer is a local-first AI agent control plane and secret vault designed to run on both personal and corporate developer workstations. Under `AGPL-3.0-or-later`, many enterprise legal and security reviews automatically block local developer tooling due to copyleft compliance policies, even when the tool runs entirely locally without network service redistribution.

## Decision

Starting with the clean-slate Rust `v2` architecture (shipping as `v1.0.0`), Coffer is licensed under the **MIT License** (`LICENSE`, `[workspace.package].license = "MIT"`).

- The frozen historical `v0.x` branch (`v0.x-freeze`) retains its `AGPL-3.0-or-later` license.
- `cargo-deny` (`deny.toml`) is enforced in CI to reject GPL/AGPL transitive dependencies across the Rust workspace.

## Consequences

- **Positive**: Removes legal friction for individual developers and enterprise workstations adopting Coffer, aligning with peer open-source developer tools.
- **Negative / Trade-off**: Permits proprietary forks without source-sharing obligations; third-party crates must be vetted for permissive licenses via `cargo-deny`.
