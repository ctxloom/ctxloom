---
tags:
  - domain
  - build
  - purge
---
# Two builds: destructive and non-destructive

ctxloom ships TWO builds from one source tree, and so does every member of the family that can destroy data (angzarr's Purge API, taskloom's `prune`). Owner rulings, 2026-11-26 and 2026-11-27.

- **The non-destructive build** (the default, `ctxloom`) cannot destroy event-store history.
  - The code that would is REMOVED AT COMPILE TIME, behind the cargo feature `purge`: no handler, no store call. (The destroying code is absent, not merely disabled.)
  - Its CLI SHOWS the destroy verbs, `session remove` (which removes a named session or, with none named, sweeps by age), `session prune` (which removes the stored records of every session whose data directory is gone) and `project key import --replace`. Their help says "Not available in the default `ctxloom` build; this verb exists only in `ctxloom-purge`." Running one exits 48 with a typed diagnostic (`session-cli-not-in-this-build`, `key-cli-not-in-this-build`) and destroys and sends nothing: it refuses before a home is opened or the daemon is asked.
  - Its daemon still answers the destroy RPCs (`DeleteSession`, `SweepSessions`, `PruneSessions`) with the generated UNIMPLEMENTED, and the user allowlist does not carry the commands (R-purge-plain).
  - `scripts/plain-destroy-check.sh` holds the plain binary to this: the verbs are listed with their disclaimer, refuse, and make nothing.
- **The destructive build** (`ctxloom-purge`, `--features purge`) runs them.
  - `scripts/purge-present-check.sh` holds the purge binary to RUNNING the verbs, not refusing them.
- **Both are built, tested and released.**

## What counts as destruction

The purge build is about destroying EVENT STORES (owner ruling, 2026-12-03): purging a stream or a store, tombstoning streams, and removing anything whose only record is the event store. Library deletes are NOT destruction: bundle remove, trash purge and the library `Delete*` RPCs act on content tracked in git, so no recorded history is lost, and they belong in the default build. The test is "does this destroy event-store history?", not "does this delete a file?".

When you add anything that destroys event-store history (a verb, an RPC, a store purge), it goes behind `purge` in every crate it touches. The default build must still compile and pass without it. Never add a runtime switch that turns destruction on.

## Documentation is unified

There is ONE set of documentation for both builds. That covers help text, `docs/`, the README, CLAUDE.md, feature files and tool descriptions. Do not write a second set per build.

Every delete or destroy action documented there carries a disclaimer: it is unsupported on the non-destructive build and needs the destructive one. A verb the default build shows but refuses carries the disclaimer in its help too. For example: "Not available in the default `ctxloom` build; this verb exists only in `ctxloom-purge`."

## Testing

- The full suite and the mutation run (weekly on CI) are built WITH `purge`, so purge code is fully tested and mutated.
- The non-destructive build is tested only on the purge diff. That means what proves the exclusion: the plain-build checks, the compile_fail tests, and the scenarios a plain build answers differently (`@plain`, run under `CTXLOOM_TEST_FLAVOUR=plain`: the refusal).
