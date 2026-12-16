# world: base
# NOT ported: nothing; the noun is new (runner-io S24, owner 2026-12-12), and Go had no station.

Feature: station — look at this machine's station

  `ctxloom station status` says what the daemon records of the site's station
  (whether a station holds it) and, on its own line, whether a station is
  running here: whether one holds the site's lock and published an address. The
  record and the probe can differ. Which process is the site's station is
  decided by an OS lock the station holds for its life (R-station-flock), which
  the system frees at its death, so there is no takeover verb: a hung station is
  ended by killing its process. The command destroys no record, so it is in
  every build.

    ctxloom station status [--site SITE]

  Rule: A site nothing attached to says so, and no station is running

    Scenario: A fresh home has no station and no endpoint
      # new: runner-io S24.
      Given an initialized ctxloom project
      When I run "ctxloom station status --format text"
      Then the command succeeds
      And the output contains "no station holds it"
      And the output contains "none running"

  Rule: The station has no takeover verb, and status takes no force flag

    Scenario: Takeover is not a station verb
      # new: R-station-flock.
      Given an initialized ctxloom project
      When I run "ctxloom station takeover"
      Then the command fails

    Scenario: Status does not know even-if-live
      # new: runner-io S24.
      Given an initialized ctxloom project
      When I run "ctxloom station status --even-if-live"
      Then the command fails
