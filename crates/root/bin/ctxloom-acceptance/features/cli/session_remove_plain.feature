# world: base
# NOT ported: nothing
# new: the default build shows `session remove` and its sweep form and refuses them
#   (owner ruling 2026-12-12, amending "absent, not merely disabled"). The destroying
#   scenarios are session_remove.feature's, run only by the `purge` flavour; these run
#   only by the default one (`CTXLOOM_TEST_FLAVOUR=plain`).
@plain
Feature: the destroy verbs in the default build — shown, and refused

  `project key import --replace` is held to the same: it installs a key over a project's own,
  so what the old key sealed no longer opens.

  `session prune` is held to the same (owner ruling 2026-12-18: one convention for the destroy verbs).

  The default `ctxloom` build lists `session remove` in its help with the line that says it
  exists only in `ctxloom-purge`. Run, either form exits 48 with that line as its diagnostic,
  asks the daemon nothing, and destroys nothing.

  Rule: The verb is shown with its disclaimer

    Scenario: The session help lists remove and says where it exists
      # new: the default build shows and refuses the destroy verbs (owner ruling 2026-12-12)
      Given an initialized ctxloom project
      When I run "ctxloom session --help"
      Then the command succeeds
      And the output contains "remove"
      And the output contains "this verb exists only in `ctxloom-purge`"
      And the output contains "prune"

  Rule: Running it refuses and destroys nothing

    Scenario: Removing one session is refused and the session stays
      # new: the default build shows and refuses the destroy verbs (owner ruling 2026-12-12)
      Given a finished session "amber-swift-owl" with a transcript
      When I run "ctxloom session remove --session amber-swift-owl --yes"
      Then the command exits with code 48
      And the output contains "not available in the default `ctxloom` build; this verb exists only in `ctxloom-purge`."
      When I run "ctxloom session list --ended --all"
      Then the output contains "amber-swift-owl"

    Scenario: The sweep form is refused too
      # new: the default build shows and refuses the destroy verbs (owner ruling 2026-12-12)
      Given a finished session "amber-swift-owl" with a transcript
      When I run "ctxloom session remove --older-than 90d --yes"
      Then the command exits with code 48
      And the output contains "this verb exists only in `ctxloom-purge`."
      When I run "ctxloom session list --ended --all"
      Then the output contains "amber-swift-owl"

    Scenario: Pruning is refused and the session stays
      # new: the default build shows and refuses the destroy verbs (owner ruling 2026-12-18)
      Given a finished session "amber-swift-owl" with a transcript
      When I run "ctxloom session prune --all --yes"
      Then the command exits with code 48
      And the output contains "session prune: not available in the default `ctxloom` build; this verb exists only in `ctxloom-purge`."
      When I run "ctxloom session list --ended --all"
      Then the output contains "amber-swift-owl"

    Scenario: The key import help shows --replace and says where it exists
      # new: the default build shows and refuses the destroy verbs (owner ruling 2026-12-12)
      Given an initialized ctxloom project
      When I run "ctxloom project key import --help"
      Then the command succeeds
      And the output contains "--replace"
      And the output contains "this verb exists only in `ctxloom-purge`"

    Scenario: Replacing a key is refused
      # new: the default build shows and refuses the destroy verbs (owner ruling 2026-12-12)
      Given an initialized ctxloom project
      When I run "ctxloom project key import --replace /nonexistent/demo.key"
      Then the command exits with code 48
      And the output contains "project key import --replace: not available in the default `ctxloom` build; this verb exists only in `ctxloom-purge`."
