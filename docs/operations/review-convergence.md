# Review & Fix Convergence Protocol

Lasting operating rules for autonomous and human-led multi-round **Review → Fix → Verify** loops in Axrel.
Its purpose is to drive real security, correctness, and craft defects to zero **without** falling into infinite nitpick churn, moving goalposts, or late-round regressions.

## 1. Objective Severity Definitions

Auditors must classify every finding strictly by empirical impact — never by aesthetic preference:

| Severity | Definition | Required Evidence |
|---|---|---|
| **P0 (Blocker)** | Exploitable security bypass within [`docs/security/threat-model.md`](../security/threat-model.md), silent data loss/corruption, crash/deadlock, broken release signing/verification, or failing hard gate. | Exact `file:line`, concrete exploit/repro path, violated invariant, minimal fix. |
| **P1 (Release-Blocking Bug)** | External contract violation (`openspec/specs/`, `docs/protocols/`), deterministic functional bug, concurrency race, broken UI flow, wrong CLI output/exit code, or false-green test hiding a broken invariant. | Exact `file:line`, concrete repro steps, expected vs. actual behavior, minimal fix. |
| **P2 (Polish / Structural Debt)** | Non-breaking hardening, decomposition/refactor, ergonomics, copy/layout polish, or extra defense-in-depth coverage. | Exact `file:line` and concrete ROI rationale. |
| **Accepted / Out-of-Scope** | Tradeoffs documented in [`docs/security/threat-model.md`](../security/threat-model.md), [`docs/decisions/README.md`](../decisions/README.md), or the run's Accepted Ledger; items requiring external credentials, hardware (e.g. live Touch ID / Apple Developer ID), or human product decisions. | Must **not** be re-flagged in later rounds unless the underlying code or threat model changed. |

## 2. Shrinking Scope Funnel (Anti-Churn Discipline)

To guarantee monotonic convergence, allowed edit scope **narrows** every round:

| Round | Audit Scope | Allowed Fix Scope |
|---|---|---|
| **Round 1 (Full Sweep)** | Full target surface (architecture, security, UI/UX, CLI/OSS, tests/supply-chain). | **P0 + P1 + high-ROI P2**. |
| **Round 2 (Deepening & Regression)** | Full surface + Round 1 diffs (skipping already-fixed items). | **P0 + P1 + low-risk P2 only** (no large structural refactors). |
| **Round 3 (Stabilization Freeze)** | Full surface + Round 2 diffs. | **P0 + P1 ONLY** (**strict P2 freeze** — log new P2s to backlog without editing). |
| **Optional Diff-Audit (Max +1 Hotfix)** | Read-only review of **Round 3 diff only** (regression check). | Only **P0/P1 regressions introduced by Round 3**. Never open new non-regression scope. |

> **Why P2 freeze matters**: Fixing late P2s widens diffs and risks introducing new contract regressions (for example, changing error codes or ID formats expected by black-box conformance tests).

## 3. Hard Stopping Rules (Terminate on First Match)

Every multi-round review/fix loop **MUST stop immediately** when **any** rule below triggers:

- **S1 — Clean Convergence (Ideal Exit)**: A read-only audit reports **`P0 == 0` AND `P1 == 0`** across all active dimensions, **and** all required hard gates pass (exit code `0`).
  - *Numeric scores are telemetry only and must never block termination once `P0 == 0 && P1 == 0`.*
- **S2 — Hard Round Budget (Ceiling Exit)**: **Maximum 3 fix rounds** (plus at most **1** regression-only hotfix if a final diff-audit finds a P0/P1 introduced by Round 3). Never start Round 4+ autonomously.
- **S3 — Non-Convergence / Oscillation Circuit Breaker (Early Handoff)**: Stop immediately and escalate to a human maintainer if any of the following occur:
  1. **No defect reduction**: `P0 + P1` fails to strictly decrease across two consecutive full rounds (`count(R_k) >= count(R_{k-1})`).
  2. **Oscillation**: The same file or behavior is edited, breaks a gate or contract, and reverts/re-flips twice across rounds.
  3. **Human boundary**: Every remaining P0/P1 requires a breaking spec/product decision, external CI secrets, or interactive hardware verification.
- **S4 — Gate Integrity Guard**: Never leave a branch with a red gate. If a fix cannot pass all required hard gates within **2 repair attempts** in the same round, revert the offending patch (or stop on a clean commit) and report the exact failing gate and root cause.

## 4. Anti-Goalpost-Drift Rules for Auditors

1. **Read prior diffs first**: Every auditor must inspect previous-round commits (`git show --stat`) and [`docs/security/threat-model.md`](../security/threat-model.md) so already-fixed or intentionally accepted items are skipped.
2. **Anchor scores to defect counts**: If numeric scores (`/10`) are reported, they must stay consistent with verified severity counts:
   - Any verified **P0** caps that dimension at **`<= 7.9`**.
   - Zero P0 and any verified **P1** caps that dimension at **`<= 8.9`**.
   - **`P0 == 0 && P1 == 0`** scores **`>= 9.0`** (with `9.5+` reserved for strong automated test/gate coverage and minimal P2 backlog).
3. **Zero synthetic findings**: Auditors are explicitly instructed that returning `P0 = 0, P1 = 0` is a valid, preferred outcome when no concrete reproducible defect exists.

## 5. Mandatory Hard Gates & Exit Handoff

Before committing any round (and before declaring termination), run the applicable verification matrix from [`CONTRIBUTING.md`](../../CONTRIBUTING.md) (`make verify`, `macos-privileged` + `--no-default-features`, `scripts/check-release-ops.sh`, `scripts/smoke-release-dual-socket.sh`, `make verify-desktop`, `make verify-e2e`, `evals/rust_v2_eval.py`, `make conformance-v2` for release-level sweeps).

Every terminated run must end with a concise handoff containing:

1. **Triggered Stopping Rule** (`S1`, `S2`, `S3`, or `S4`).
2. **Round-by-Round Defect Table** (`P0 / P1 / P2` counts and gate status per round).
3. **Commit SHAs** pushed to the working branch (never `main`, never `--force`).
4. **Deferred P2 Backlog & Human-Decision Items** (so nothing is silently dropped while keeping the loop finite).
