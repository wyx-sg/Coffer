# Axrel Documentation & ADR Principles

> Companion to [principles.md](./principles.md) and [design-principles.md](./design-principles.md). Every document in this repository is written as source material for Axrel's public documentation site and must remain accurate, concise, and verifiable against code.

## 1. Documentation Taxonomy (Single Source of Truth)

Every piece of knowledge belongs in **one** canonical layer so docs never drift or contradict each other:

| Layer | Location | Audience | Responsibility |
|---|---|---|---|
| **1. Constitution & Bars** | `docs/architecture/principles.md`, `design-principles.md`, `documentation-principles.md` | Contributors, maintainers, agents | Lasting values, UI/UX bar, and doc/ADR standards. Wins when anything disagrees. |
| **2. System Architecture** | `docs/architecture/overview.md` | Engineers, reviewers, docs-site readers | Current runtime topology, trust boundaries, crate DAG, local stores, and ADR summary table. |
| **3. Architecture Decisions (ADRs)** | `docs/decisions/NNNN-*.md` + `README.md` | Engineers, security auditors, future self | **Why** Axrel chose X over Y, rejected alternatives, and accepted trade-offs. |
| **4. Behavioral Contracts (OpenSpec)** | `openspec/specs/<capability>/spec.md` | Maintainers, conformance suite, agents | Terse normative `SHALL`/`MAY` contracts (`<= 400` chars per requirement, checked by `scripts/check_specs.py`). |
| **5. Security & Wire Protocols** | `docs/security/*`, `docs/protocols/*` | Security auditors, integrators, CLI/bridge authors | Exact threat model, audit scope, file/crypto framing, HTTP tools schema, NDJSON bridge, and error codes. |
| **6. Guides & Operations** | `docs/guides/*`, `docs/operations/*`, `README.md`, `CONTRIBUTING.md`, `RELEASING.md` | End users, contributors, release operators | Task-oriented walkthroughs, troubleshooting, migration/cutover, and review/release runbooks. |

## 2. Writing Principles

1. **Explain the "why", not just the "what"**: Code already shows *what* happens; architecture docs and ADRs exist so a reader six months later understands *why* this design exists and what breaks if it is changed casually.
2. **Honesty about boundaries and non-goals**: Explicitly document known limits (for example, `tool_reach` is UX filtering rather than same-UID isolation, or E2E encrypted Git remotes are deferred). Never market a soft guard as a hard security boundary.
3. **One source of truth, link don't copy**: Do not duplicate full schemas, error tables, or threat lists across `README.md`, guides, and ADRs — define them once in the canonical layer and link to them with relative Markdown links.
4. **Update docs in the same commit as code**: Any PR that changes a security boundary, CLI flag, IPC route, file format, or product scope must update the matching OpenSpec, protocol doc, or ADR in the same commit.
5. **Prefer diagrams and tables over walls of prose**: Use Mermaid `flowchart`/`sequenceDiagram` blocks and compact comparison tables so complex topologies and trade-offs scan in seconds on GitHub and a docs site.
6. **Machine-checked hygiene**: `scripts/check_docs.py` verifies relative links, ADR indexing/required sections, and removed-term blacklists; `scripts/check_specs.py` enforces OpenSpec structure and the 400-character requirement cap.

## 3. ADR Governance

### When You MUST Write an ADR

Create a new numbered ADR (`docs/decisions/NNNN-short-kebab-title.md`) and index it in [docs/decisions/README.md](../decisions/README.md) whenever a change:

- **Changes a security or trust boundary**: privilege splits, cryptographic primitives, key custody/hierarchy, peer attestation, presence/Touch ID gates, or sandbox/process isolation.
- **Changes a durable contract or format**: on-disk vault layout, crypto framing, sync conflict/trust rules, wire protocols, or database concurrency model.
- **Changes product scope or platform targets**: adding, removing, or intentionally deferring a major pillar, supported OS/arch, or agent host model.
- **Introduces a workspace-wide engineering constraint**: license policy, crate dependency DAG rules, or mandatory CI/release gates.

### When You Should NOT Write an ADR

Do **not** create an ADR for:

- Routine bug fixes or edge-case hardening that uphold an existing decision (unless they alter the trust boundary itself, as in [ADR-0011](../decisions/0011-keychain-isolated-hpke-pairing-and-transactional-key-rotation.md)).
- Internal module refactors, file splits (`<= 400` lines), or library version bumps with no architectural impact.
- Coding style rules or day-to-day agent workflow instructions (those belong in `AGENTS.md` or automated lints).
- Speculative brainstorms or unapproved feature pitches.

### How to Write a Great ADR

Benchmark every ADR against top-tier open-source engineering records (such as Oxide RFDs and Tailscale design docs): a reader must be able to **see our architectural and product-scope thinking** — the competing constraints, why each rejected option failed for Axrel's specific threat model or UX bar, and what would make us revisit the decision.

Follow the numbered MADR format enforced by `scripts/check_docs.py`:

```markdown
# ADR-NNNN: Concise Decision Title

- **Status**: Proposed | Accepted | Deferred | Superseded by ADR-XXXX
- **Date**: YYYY-MM-DD

## Context

State the concrete problem, constraints, and competing forces in 1–2 short paragraphs.
Include `### Decision Drivers` naming the specific security, ergonomics, or scope tensions
that made the choice non-obvious.

## Decision

State the chosen design concretely and verifiably (cite exact crates, files, primitives,
or invariants where helpful).

## Alternatives Considered

- **Option A**: When Option A would be attractive, and the exact failure mode or trade-off
  that ruled it out for Axrel.
- **Option B**: When Option B would be attractive, and the exact failure mode or trade-off
  that ruled it out for Axrel.

## Consequences

- **Positive**: Concrete benefits gained.
- **Negative / Trade-off**: Honest costs, limitations, or future migration obligations.
- **Revisit Trigger**: What change in requirements or platform primitives would justify
  opening a superseding ADR.
```

### ADR Lifecycle Rules

- **Immutable numbering**: Once merged, ADR numbers are never reused or renumbered so links in code, issues, and the docs site stay permanent.
- **Never silently rewrite history**: If a later decision changes part of an accepted ADR, write a new ADR referencing the earlier number and add a short forward cross-reference in the original ADR (see [ADR-0005](../decisions/0005-vault-sync-git-transport-and-newer-wins.md) → [ADR-0011](../decisions/0011-keychain-isolated-hpke-pairing-and-transactional-key-rotation.md)).
- **Document deferred choices too**: If a frequently requested feature is intentionally out of scope for the current release (such as [ADR-0007](../decisions/0007-sync-e2e-encrypted-remote-deferred.md)), record it with `Status: Deferred` so contributors and users know it was evaluated rather than overlooked.
