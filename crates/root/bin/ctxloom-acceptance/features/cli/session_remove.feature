# world: base
# Ported from cli/session.feature
# Ported from journeys/j001300_closeout.feature
# NOT ported: Go's other session destroyers. `session purge` (owner ruling
#   98: one deleting verb), `session transcript purge` and `session worktrees
#   purge` are retired: `session remove` is the one destroyer, and a removed
#   session is gone, from the store and from disk. The age form (`session
#   remove --older-than <age>`, `session sweep`'s rows by that age) is
#   journeys/j001300_closeout.feature's, not here. The
#   earlier design of this file (a `--force` override; a session holding a
#   person's files refused whole) is dropped (owner ruling 104): the built
#   verb's one override is `--even-if-live`, and a person's files go with the
#   session after a warning that names each. `session remove` runs only
#   with the `purge` feature, which the acceptance tests turn on; the default build shows
#   it and refuses it (session_remove_plain.feature).
@purge
Feature: session remove — the one destroyer, and a removed session is gone

  `ctxloom session remove --session <harp>` destroys one session: its events and its
  runs' in the store, and its directory with its lock inside it
  (`locks/<harp>.lock`). The removal is a command of the
  project's own stream, so a removal whose daemon died under it is answered,
  on its retry, as the removal it was. Afterwards it is not in
  `session list`, and its name is never given to another session. The
  session's output dir (its plans, any summary) is the human's and is never
  touched.

  Without `--yes` remove only reports: it changes nothing and names the exact
  command that would.

  Background:
    # new: Rust's own Background, stating the Given each scenario shares.
    Given an initialized ctxloom project

  Rule: With no session named, remove sweeps by an age

    # new: cli-ux-review F2 (accepted): `session sweep` was the same destroy by
    # rule. `session remove --older-than <age>` is that sweep, `--all` takes
    # every project's, and with neither a session nor an age the configured
    # `session_purge_age` is the age; none configured, nothing is purged.
    Scenario: With no age configured, a bare remove reports and purges nothing
      Given an initialized ctxloom project
      When I run "ctxloom session remove --format text"
      Then the command succeeds
      And the output contains "purges are held"

    Scenario: session sweep is no verb
      Given an initialized ctxloom project
      When I run "ctxloom session sweep"
      Then the command fails
      And the output contains "unknown command"

  Rule: Remove reports first, and with --yes the session is gone

    Scenario: Remove reports before it destroys
      # new: the report-only run of the built verb; it changes nothing and names the command that applies it.
      Given a finished session "amber-swift-owl" with a transcript
      When I run "ctxloom session remove --session amber-swift-owl"
      Then the command succeeds
      And the output contains "this is a preview"
      And the output contains "ctxloom session remove --session amber-swift-owl --yes"
      When I run "ctxloom session list --ended --all"
      Then the output contains "amber-swift-owl"

    Scenario: --yes destroys the session and leaves its output dir
      # new: the destroy (owner rulings 94b, 98): its lock goes with it, the output dir is the human's.
      # substitution: landlock design 8A, the session's directory and its lock are in the ctxloom home, and a removal takes both.
      Given a finished session "amber-swift-owl" with a transcript and a summary an older ctxloom left
      When I run "ctxloom session remove --session amber-swift-owl --yes"
      Then the command succeeds
      And the lock of session "amber-swift-owl" does not exist
      And the directory of session "amber-swift-owl" does not exist
      And nothing is left under ".ctxloom/state/trash"
      And the output file "essence.md" of session "amber-swift-owl" exists
      When I run "ctxloom session list --ended --all"
      Then the output does not contain "amber-swift-owl"

    Scenario: A removal whose daemon is killed before it answers is answered as applied on its retry
      # new: step 10 O2, the removal is a command on the project's stream, so its request id outlives the session's purged stream.
      Given a finished session "amber-swift-owl" with a transcript
      And the daemon will be killed outright after the write is applied, before it is answered
      When I run "ctxloom session remove --session amber-swift-owl --yes"
      Then the command succeeds
      And the command started a new daemon and sent the write once more, under the same id
      And the write was applied once, and its second delivery was a duplicate
      And the output does not contain "sessions-session-unknown"
      When I run "ctxloom session list --ended --all"
      Then the output does not contain "amber-swift-owl"

  Rule: Only a session whose record proves it ended is removed, unless --even-if-live

    The run record only ever refuses. An end on record proves the owner dead;
    an open run, or neither a run nor an end (a session started by hand through
    hooks has no run), refuses: "cannot determine" is never permission. The refusal names the exact command that removes it
    deliberately, `--even-if-live`.

    Scenario: A session the record cannot prove finished is refused, and the escape is named
      # new: the built refusal; `--even-if-live` is the one override (owner ruling 104).
      Given a session "amber-swift-owl" with no run and no end on record
      When I run "ctxloom session remove --session amber-swift-owl --yes --format text"
      Then the command exits with code 48
      And the output contains "cannot be proven dead"
      And the output contains "ctxloom session remove --session amber-swift-owl --yes --even-if-live"
      When I run "ctxloom session list --ended --all"
      Then the output contains "amber-swift-owl"

    Scenario: --even-if-live removes it anyway
      # new: the override, applied.
      Given a session "amber-swift-owl" with no run and no end on record
      When I run "ctxloom session remove --session amber-swift-owl --yes --even-if-live"
      Then the command succeeds
      When I run "ctxloom session list --ended --all"
      Then the output does not contain "amber-swift-owl"

    Scenario: A session running again is refused
      # new: the index says ended; the run record says running, and the record wins.
      Given a session "amber-swift-owl" with a transcript that is running again
      When I run "ctxloom session remove --session amber-swift-owl --yes --format text"
      Then the command exits with code 48
      And the output contains "owner is alive"
      And the output contains "--even-if-live"

  Rule: A transcript is the session's record, kept until its retention passes

    Engines compact their own sessions, so a session's transcript is its only
    record. Remove refuses a session that ended within
    session_transcript_retention (30 days unless configured), and one marked
    keep at any age. No flag overrides it: `ctxloom session keep <harp> --undo`
    releases a kept one, and time releases the rest.

    Scenario: A session within its retention is refused
      # new: the built retention refusal.
      Given a session "brisk-copper-moth" with a transcript that finished an hour ago
      When I run "ctxloom session remove --session brisk-copper-moth --yes --format text"
      Then the command exits with code 48
      And the output contains "retention"
      When I run "ctxloom session list --ended --all"
      Then the output contains "brisk-copper-moth"

    Scenario: A kept session is refused at any age, and --undo releases it
      # new: keep and its release, then the removal.
      Given a finished session "amber-swift-owl" marked keep
      When I run "ctxloom session remove --session amber-swift-owl --yes --format text"
      Then the command exits with code 48
      And the output contains "ctxloom session keep amber-swift-owl --undo"
      When I run "ctxloom session keep amber-swift-owl --undo"
      Then the command succeeds
      When I run "ctxloom session remove --session amber-swift-owl --yes"
      Then the command succeeds

  Rule: A person's files go with the session, and remove names each first

    A session's directory may hold files a person wrote (notes nobody filed).
    Remove takes them with the session, so it warns first, naming each: in the
    report, on --yes, and with --even-if-live alike. The warning is a notice,
    never a refusal (owner ruling 104).

    Scenario: Removing a session that holds a person's file warns, naming it
      # new: owner ruling 104.
      Given a finished session "amber-quiet-heron" with a transcript
      And session "amber-quiet-heron" holds a file "design-notes.md" a person wrote
      When I run "ctxloom session remove --session amber-quiet-heron --yes"
      Then the command succeeds
      And the output contains "a person wrote"
      And the output contains "design-notes.md"
      And the file "design-notes.md" of session "amber-quiet-heron" does not exist

    Scenario: The report warns of them too, and destroys nothing
      # new: owner ruling 104, report-only.
      Given a finished session "amber-quiet-heron" with a transcript
      And session "amber-quiet-heron" holds a file "design-notes.md" a person wrote
      When I run "ctxloom session remove --session amber-quiet-heron"
      Then the command succeeds
      And the output contains "a person wrote"
      And the file "design-notes.md" of session "amber-quiet-heron" exists

    Scenario: --even-if-live warns the same before it destroys them
      # new: owner ruling 104: the override does not silence the warning.
      Given a session "amber-quiet-heron" with no run and no end on record
      And session "amber-quiet-heron" holds a file "design-notes.md" a person wrote
      When I run "ctxloom session remove --session amber-quiet-heron --yes --even-if-live"
      Then the command succeeds
      And the output contains "a person wrote"
      And the output contains "design-notes.md"
      And the file "design-notes.md" of session "amber-quiet-heron" does not exist
