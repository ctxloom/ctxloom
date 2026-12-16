# world: base
# NOT ported: nothing; the noun is new.

@doc
Feature: home-write — the user narrows the home writes a run is given

  A run is enqueued with a footprint: what its tree may write. The home
  write set is the part of it declared in code and nowhere a run can write
  to: today one entry, `distill-target`, a distill run's own target, replace
  only, one change. The user may leave an entry out, and nothing else about
  the set: there is no scope and no grant to edit.

  Surfaces covered here:

    ctxloom home-write [list]          (each entry, its operations and limit, enabled or not)
    ctxloom home-write disable <entry>
    ctxloom home-write enable <entry>

  A narrowing applies to runs enqueued AFTER it; a run already enqueued keeps
  its footprint. Enabling an entry takes the narrowing back. Disabling an
  entry that is disabled, or enabling one that is enabled, records nothing
  and succeeds. An entry the set does not hold is refused, naming the ones it
  holds. The command is the user's alone: it acts on her daemon, in no
  project, and every write carries an id the command chose, so a resend is
  not a second change.

  Rule: The set is listed with its state

    Scenario: A fresh home lists the one entry enabled
      # new: the listing reads the settings stream the enqueue reads.
      Given an initialized ctxloom project
      When I run "ctxloom home-write list --format text"
      Then the command succeeds
      And the output contains "distill-target"
      And the output contains "replace-file"
      And the output contains "enabled"
      And the output does not contain "disabled"

    Scenario: The bare noun lists
      # new: every bare noun with a list verb runs it.
      Given an initialized ctxloom project
      When I run "ctxloom home-write --format text"
      Then the command succeeds
      And the output contains "distill-target"

    Scenario: The listing as JSON names the entry and whether it is disabled
      # new: --format json prints the daemon's answer.
      Given an initialized ctxloom project
      When I run "ctxloom home-write list --format json"
      Then the command succeeds
      And the output contains "home_writes"
      And the output contains "distill-target"

  Rule: Disabling and enabling an entry change what the listing says

    Scenario: Disabling an entry, then listing, shows it disabled; enabling restores it
      # new: the narrowing is a fact on the settings stream.
      Given an initialized ctxloom project
      When I run "ctxloom home-write disable distill-target --format text"
      Then the command succeeds
      And the output contains "disabled"
      When I run "ctxloom home-write list --format text"
      Then the command succeeds
      And the output contains "disabled"
      When I run "ctxloom home-write enable distill-target --format text"
      Then the command succeeds
      When I run "ctxloom home-write list --format text"
      Then the command succeeds
      And the output does not contain "disabled"

    Scenario: The same command twice is a no-op success
      # new: a narrowing is recorded only when it changes what the stream holds.
      Given an initialized ctxloom project
      When I run "ctxloom home-write disable distill-target --format text"
      Then the command succeeds
      When I run "ctxloom home-write disable distill-target --format text"
      Then the command succeeds
      And the output contains "disabled"
      When I run "ctxloom home-write enable distill-target --format text"
      Then the command succeeds
      When I run "ctxloom home-write enable distill-target --format text"
      Then the command succeeds
      And the output does not contain "disabled"

  Rule: An entry the set does not hold is refused

    Scenario: An unknown entry is refused, naming the entries the set holds
      # new: the daemon refuses it under its own code.
      Given an initialized ctxloom project
      When I run "ctxloom home-write disable everything --format json"
      Then the command exits with code 48
      And the refusal is "daemon-api-contract-unknown-home-write"
      And the output contains "distill-target"
