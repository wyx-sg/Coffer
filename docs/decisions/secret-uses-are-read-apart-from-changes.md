# Secret Uses Are Read Apart From Changes

**Status**: Accepted
**Date**: 2026-12-18
**Deciders**: Yuxing Wu
**Related**: [Audit Every Change With Its Actor, Log Every Invocation, Prune Per Table](audit-and-retention.md),
[Only a Present Human Sees a Secret or Sends It Somewhere New](only-a-present-human-sees-a-secret-or-sends-it-somewhere-new.md),
[Standalone Secrets Are Named References Injected Into One Child](standalone-secrets-are-named-references-injected-into-one-child.md),
[Coffer Drops Activity, Overview and the Agent Config Tabs](coffer-drops-activity-overview-and-agent-config-tabs.md),
spec resource-framework "Tell a secret's use from a change in the audit log",
architecture [observability](../../docs-site/architecture/observability.md)

## Context

The audit log records two different things in one table:

- **Changes.** Something in the vault became different: a server was added, a
  secret rotated, a setting switched. These are rare and each one matters.
- **Secret uses.** A secret's value left the vault and nothing changed:
  `secret_resolved` (Coffer handed the value to a server it started, or to a
  `coffer run` child) and `secret_revealed` (a person looked at it). Coffer
  writes one each time it starts a server that needs a secret, rate-limited to
  once a minute per secret, destination and slot.

On a machine where a few servers restart now and then, the uses outnumber the
changes many times over. The global Activity page that once showed them is
gone, but the same question reaches every reader of the audit log: per-resource
history, a future reader and retention all need to tell a use from a change.
Even correctly worded uses would bury the changes by their number if a reader
showed them together.

The forces:

- **Every use stays recorded.** Who got a secret's value, and when, is the
  question an audit log exists to answer. Nothing may drop or merge rows in
  storage.
- **Changes must stay findable.** A reader of the audit log must be able to
  ask for changes alone without paging through uses.
- **Paging and counts must stay honest.** An audit query pages with a cursor
  and can count; a filter applied after paging leaves short or empty pages and
  wrong counts.
- **Old rows must read right.** The split cannot depend on a migration of rows
  already written.

How comparable products separate the two (from their public docs; not
re-verified for this decision):

- **1Password Business** keeps the *Activity Log* (vault and item changes,
  member changes) apart from *Item Usage* reports (who viewed, copied or filled
  an item).
- **Doppler** has *Activity logs* for config and secret changes and separate
  *Access logs* for reads of secrets.
- **HashiCorp Vault** writes every request to the audit device; audit views
  count client use and do not mix it into a change history.
- **GitHub's audit log** keeps one stream but every row names actor, action,
  target and via, and its filters are by action category.

## Options

### A. Separate uses from changes by event type in every audit query (chosen)

`SECRET_USE_EVENTS` in `domain/audit.py` names the secret-use events;
`AuditService.query`, `page` and `count` take `nature=change|use`, applied in
the query and bound into the cursor. `AuditService` and `AuditEventType` keep
this split for internal and future readers. The Activity page's *Changes* and
*Secret use* tabs, the `GET /api/v1/audit` route with its `nature` parameter and
`coffer log audit --nature` were removed with the Activity page; the data model
and query split stay. Display-only folding of repeated uses is gone with the
page.

- **Good:** Changes hold only changes, with honest pages and counts, without a
  schema change or migration; every old row already has its event type. Uses
  remain separately addressable whenever a reader returns.
- **Costs:** the set of use events is a list the code has to keep current when
  an event is added, and today no product surface reads it.

### B. Keep uses in Changes behind a "hide secret uses" toggle

One list, with a switch (on by default) that hides the use events.

- **Good:** no new filter; the uses stay next to the changes they relate to.
- **Lost because:** a hidden-by-default switch is a filter people forget is
  on, and the uses then seem to be missing. It needs the same server-side
  filter as A to keep pages honest, so it saves no work.

### C. Leave the uses in Changes and only fix the sentences

Rewrite each row to name its object and destination, change nothing else.

- **Good:** smallest change.
- **Lost because:** the sentences are part of fix, but by themselves they
  leave the volume problem: changes stay buried under a page of correctly
  worded hand-offs.

### D. Record uses in their own table (or split the event type)

Write uses to a new `secret_uses` table, or rename the events so the split is
structural.

- **Good:** the cleanest separation in storage; uses could get their own
  retention.
- **Lost because:** it needs a migration of existing rows (or leaves old rows
  on the wrong side), another table to prune and export, and a second source
  for the same kind of record. The event type already says which side a row is
  on, so the query can split it without moving any data.

## Decision

Option A. The audit log stays one table; secret-use events are named by
`SECRET_USE_EVENTS` and every audit query can read changes and uses apart by
event type through `nature`, applied before paging and counting and bound into
the cursor. The global Activity tabs, audit route and `coffer log audit` that
displayed the split are gone; the classification and query split remain in the
audit domain and service.

## Consequences

- A new event in which a secret's value is used without changing anything must
  be added to `SECRET_USE_EVENTS`, or it is classified as a change.
- Retention is unchanged: uses and changes prune together under the audit
  table's policy.
- `AuditNature` and the `nature` filter remain on `AuditService`/the repository
  for internal and future readers even though no route exposes them today.
