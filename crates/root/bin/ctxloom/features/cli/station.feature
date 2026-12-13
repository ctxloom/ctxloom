# world: base
# NOT ported: nothing; the noun is new (runner-io S24, owner 2026-12-12), and Go had no station.

Feature: station — look at this machine's station, and take it over when it hangs

  `ctxloom station status` says what the daemon records of the site's station
  (its epoch, whether a station holds it, when its holder last renewed) and, on
  its own line, whether anything answers at the address the station published:
  the record and the probe can differ. `ctxloom station takeover` attaches a
  new station to the site, ending the old one's attachment: at once when the
  holder has lapsed, and from a holder still inside its time only with
  `--even-if-live`. Taking over destroys no record, so both verbs are in every
  build.

    ctxloom station status
    ctxloom station takeover [--even-if-live]

  Rule: A site nothing attached to says so, and its address says it published none

    Scenario: A fresh home has no station and no endpoint
      # new: runner-io S24.
      Given an initialized ctxloom project
      When I run "ctxloom station status --format text"
      Then the command succeeds
      And the output contains "none ever attached"
      And the output contains "none published"

  Rule: A takeover attaches the next epoch, and a holder inside its time is taken from only when forced

    # The station a takeover starts never renews here (its process cannot attach before the
    # gate admits it), so the daemon has not heard it: the second takeover is refused by the
    # attachment's own fence, the daemon's start plus the lease's time. The lease lasts an hour,
    # so the scenario is inside the fence however slow the machine is.
    Scenario: A takeover attaches, a second is refused with its fix, and a forced one takes the site
      # new: runner-io S24.
      Given an initialized ctxloom project
      And the lease of a run lasts 3600 seconds
      When I run "ctxloom station takeover --format text"
      Then the command succeeds
      And the output contains "epoch 1"
      When I run "ctxloom station status --format text"
      Then the output contains "a station holds it at epoch 1"
      When I run "ctxloom station takeover --format text"
      Then the command fails
      And the output contains "another station holds"
      And the output contains "Wait for it to exit"
      When I run "ctxloom station takeover --even-if-live --format text"
      Then the command succeeds
      And the output contains "epoch 2"

  Rule: A holder past its time is replaced without force

    # The lease lasts two seconds: the daemon's watch lapses the station that never renews,
    # and the next takeover finds the site free.
    Scenario: A takeover after the holder lapsed needs no force
      # new: runner-io S24.
      Given an initialized ctxloom project
      And the lease of a run lasts 2 seconds
      When I run "ctxloom station takeover --format text"
      Then the command succeeds
      When the daemon has lapsed the site's station
      And I run "ctxloom station takeover --format text"
      Then the command succeeds
      And the output contains "epoch 2"

  Rule: Neither verb takes the other's flag

    Scenario: Status does not know even-if-live
      # new: runner-io S24.
      Given an initialized ctxloom project
      When I run "ctxloom station status --even-if-live"
      Then the command fails
