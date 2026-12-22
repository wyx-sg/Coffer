<!--
PR title must follow Conventional Commits:
  <type>(<scope>): <subject>
Examples:
  feat(tools): add offline TOML validation
  fix(macos): delete Data Protection Keychain keys on purge
-->

## What

<!-- Brief summary of what changed. -->

## Why

<!-- Motivation, linked issue, or architectural context. -->

## How to test

<!-- Commands executed and scenarios verified locally. -->

## Spec & ADR references

<!-- List updated `openspec/specs/<capability>/spec.md` or `docs/decisions/NNNN-*.md` files, or N/A. -->

## Screenshots

<!-- Required for desktop UI changes. Delete this section otherwise. -->

## Breaking changes

<!-- Call out any breaking change explicitly. Delete if none. -->

---

- [ ] `make verify-fast` is green locally
- [ ] `make verify-desktop` is green locally (if `crates/coffer-desktop/` changed)
- [ ] `make conformance-v2` passes with `--strict-capabilities` (if CLI, UDS IPC, sync, KB, or security flows changed)
- [ ] `openspec/specs/` updated if any external contract changed (Requirement `<= 400` chars)
- [ ] Numbered ADR added in `docs/decisions/` if a security boundary, crypto primitive, or major scope decision changed
- [ ] PR title follows Conventional Commits
