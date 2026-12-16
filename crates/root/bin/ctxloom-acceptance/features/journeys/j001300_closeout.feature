# world: base
# Ported from journeys/j001300_closeout.feature (rev f36e8dfb2)
# NOT ported: nothing.

@doc @purge
Feature: The close-out — the end of a workstream

  The feature shipped on Monday. The next week the debris is real, and none of it is
  interesting enough that anyone will deal with it voluntarily: stale
  worktrees, several holding work that was never merged; a pile of finished
  sessions; and design notes nobody filed.

  Alice closes the workstream out with one command, `ctxloom session remove
  --older-than <age>`. First she sees what it would do: every old session's
  fate, decided the same way every time, and nothing touched. Then she lets
  it run. It takes what it can prove is safe, a purged session is gone, and
  it says why it left each of the rest. What it left is hers to deal with:
  work she has not saved, a session she marked to keep. Notes she never
  filed it names in the preview, before anything is destroyed, so she files
  them first. Once she has dealt with them, the same command takes the rest.
  Her own long-lived worktrees were never ctxloom's to take; doctor tells her which
  are merged and how to remove them herself.

  Background:
    # substitution: told as the user's flow, with the commands she runs.
    Given the feature shipped on Monday and Alice is closing the workstream out the next week

  # She looks before anything is destroyed.
  Scenario: The sweep reports every session's fate before it changes anything
    # substitution: the verb is `session remove --older-than` (owner ruling 98); without --yes off a terminal it exits 4.
    #   and Go's 4 is, by rulings 149, 152, 153, a preview that would change something: the success 1, said only under --detailed-exitcode.
    Given a finished session "amber-quiet-heron" whose transcript retention has passed
    And a finished session "brisk-copper-moth" whose transcript retention has passed
    And every session has been idle for 120 days
    When I run "ctxloom session remove --older-than 90d --detailed-exitcode"
    Then the command exits with code 17
    And the sweep report names "amber-quiet-heron" and "brisk-copper-moth"
    And every byte of every session is still on disk

  # She lets it run. A running session, and one nothing can prove has ended,
  # are left alone. A session holding work she has not saved is left whole,
  # the work where she left it. A session she marked to keep is left, and she
  # is told how to release it. The rest are gone, and gone from the listing.
  Scenario: The sweep removes only what it can prove is safe, and says why it left the rest
    # substitution: the verb is `session remove --older-than` (owner ruling 98); a purged session is gone from the listing.
    Given a finished session "amber-quiet-heron" whose transcript retention has passed
    And a finished session "brisk-copper-moth" marked keep
    And an internal one-shot session "gray-oneshot-wisp" that finished an hour ago
    And a finished session "olive-dirty-finch" whose transcript retention has passed
    And session "olive-dirty-finch" left a clean scratch worktree
    And session "olive-dirty-finch" left a scratch worktree holding uncommitted work
    And a session "teal-running-wren" that is still running
    And session "teal-running-wren" left a scratch worktree of its own
    And a session "slate-unproven-vole" nothing can prove the liveness of
    And session "slate-unproven-vole" left a scratch worktree of its own
    And every session has been idle for 120 days
    When I run "ctxloom session remove --older-than 90d --yes"
    Then the sweep skipped "teal-running-wren" and "slate-unproven-vole" without touching either
    And the uncommitted work is still there, spared in place
    And the report says why each spared worktree was left alone
    And the machine-written bulk of "amber-quiet-heron" is gone
    And the machine-written bulk of "gray-oneshot-wisp" is gone
    And the sweep kept the transcript of "brisk-copper-moth" and named "ctxloom session keep brisk-copper-moth --undo"
    And the sweep kept the transcript of "olive-dirty-finch" and named "wip"
    When I run "ctxloom session list --ended --all"
    Then the output does not contain "amber-quiet-heron"
    And the output does not contain "gray-oneshot-wisp"
    And the output contains "olive-dirty-finch"

  # She deals with what it named, then runs it again.
  Scenario: Once she has dealt with what it named, the same command takes the rest
    # new: the close-out's second pass, after Alice has acted on the first one's report; reworded to owner ruling 104 (a destroy of authored files warns, then destroys).
    Given a finished session "olive-dirty-finch" whose transcript retention has passed
    And session "olive-dirty-finch" left a scratch worktree holding uncommitted work
    And a finished session "amber-quiet-heron" carrying design notes nobody filed, whose transcript retention has passed
    And every session has been idle for 120 days
    When I run "ctxloom session remove --older-than 90d"
    Then the preview warns it would destroy the design notes of "amber-quiet-heron", naming each
    When Alice files her design notes into the output dir of "amber-quiet-heron"
    And I run "ctxloom session remove --older-than 90d --yes"
    Then the machine-written bulk of "amber-quiet-heron" is gone
    And her filed design notes are in the output dir of "amber-quiet-heron"
    And the sweep kept the transcript of "olive-dirty-finch" and named "wip"
    When Alice saves the work she wants out of the scratch worktree of "olive-dirty-finch"
    And I run "ctxloom session remove --older-than 90d --yes"
    Then the command succeeds
    And the machine-written bulk of "olive-dirty-finch" is gone

  # Her own long-lived worktrees were never ctxloom's to take. Doctor tells her
  # which are unmerged or hold work, and the commands she would run to remove
  # them herself.
  Scenario: Worktrees ctxloom did not create are reported, never touched
    Given a long-lived worktree "stale-feature" of her own, outside the sessions root, with unmerged work
    When I run "ctxloom doctor"
    Then the checks name the foreign worktree, that it is unmerged and dirty, and the exact commands to remove it
