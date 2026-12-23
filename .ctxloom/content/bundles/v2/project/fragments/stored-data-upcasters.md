---
tags:
  - domain
  - persistence
  - upcasting
---
# Stored data: upcast, don't break (overrides prototype mode)

**Until the straw-man build is first installed, its store is empty: change
stored shapes directly, reserve removed field numbers, and write no upcaster
(owner ruling 2026-12-22). From that install on, the rule below applies.**

Owner ruling, 2026-12-04. In this project, prototype mode's data-migration
rule is OFF. Prototype mode's "Migration = someone else's problem" and "no
legacy accommodation" do not apply to stored data.

When a change breaks a data store, a proto or a stored event (any shape
already written to disk), ship a **tidemark upcaster** that lifts the old
shape to the new one. Register it in the daemon's one upcaster list,
`domain_upcasters`. Do
not hard-migrate. Do not refuse the old shape. Do not leave it unread.

Why: this is how we get a handle on tidemark and prove it works, on real
data, before relying on it.

These upcasters are expected to be churned or removed before an actual
release, and the data behind them may be lost then. That is accepted. Until
then, every break of a persisted shape carries its upcaster and a test that
reads the old shape.

One exception: a persisted projection (a read model's own file) is derived
data, not a source of truth. When its shape breaks, ship a clearing migration
that empties it so it refolds from the events. It gets no upcaster.

Prototype mode still governs code: APIs, signatures and CLI surfaces break
cleanly, with no shims.
