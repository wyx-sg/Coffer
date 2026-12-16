# Project License Is MIT (v2 / v1.0.0+)

- **Status**: Accepted (supersedes `project-license-is-agpl-3-0.md` for Coffer v2 / v1.0.0+)
- **Date**: 2026-12-16

## Context

Coffer is a local-first AI agent control plane and secret vault designed to run on personal and corporate developer workstations. Under `AGPL-3.0-or-later`, many enterprise security/legal reviews block local developer tooling automatically because of copyleft compliance policies, even when the tool is purely local.

## Decision

Starting with the clean-slate Rust `v2` architecture (shipping as `v1.0.0`), Coffer is licensed under the **MIT License**.

- The frozen historical `v0.x` branch (`v0.x-freeze`) retains its `AGPL-3.0-or-later` license.
- `cargo-deny` (`deny.toml`) enforces in CI that no GPL/AGPL transitive dependency can enter the Rust workspace.

## Consequences

- Zero legal friction for individual developers and enterprise workstations adopting Coffer.
- Aligns Coffer with flagship open-source developer tools (Ghostty, uv, Raycast extensions, etc.).
