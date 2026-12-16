# world: base
# NOT ported: nothing; the noun is new (owner, 2026-11-15, OD-62), and Go had no daemon.

Feature: daemon stop — ask the user's daemon to stop, or to drain within a time, and get the terminal back

  `ctxloom daemon status|stop [DURATION]` (UX ruling 6, 2026-12-03) is the
  one way to stop the daemon; the verb it replaced is gone. With a DURATION (`15m`, `1h30m`, `now`) the daemon
  DRAINS: it tells each live interactive session at once that it will be
  stopped then, hands what it hosts over to the next daemon within the time,
  asks what remains to stop, and exits. The command only SCHEDULES that: it
  asks the daemon, says when the drain ends, and returns. It waits for no
  frontend, no drain and no exit, and it flushes nothing: held facts are
  delivered by their session's next hook, by every command on its way in,
  and by a starting daemon. Nothing is killed. An install asks only the
  daemon, a plain `ctxloom daemon stop`, which ends no frontend
  (`scripts/install-shutdown.sh`).

    ctxloom daemon stop [<duration> | now | --drain | --even-if-live]

  Without a DURATION the daemon stops at once, refused while it hosts live
  runs unless `--even-if-live`; `--drain` drains within the home config's
  `daemon.drain_timeout`.

  Rule: A stop with a time schedules a drain within it, then returns

    Scenario: With nothing running, a stop says so and starts nothing
      # new: OD-62/OD-63 and UX ruling 6 (owner, 2026-12-03).
      Given an initialized ctxloom project
      And no ctxloom daemon is serving for this home
      When I run "ctxloom daemon stop now --format text"
      Then the command succeeds
      And the output contains "nothing to stop"
      And no ctxloom daemon was started

    Scenario: A stop with a time drains within it, and the next daemon resumes what was handed over
      # new: OD-62/OD-63 and UX ruling 6 (owner, 2026-12-03).
      Given a ctxloom daemon is serving for this home, hosting a child "brisk-copper-moth" that does not end its turn
      When I run "ctxloom daemon stop 2s"
      Then the command succeeds
      And after two seconds the child's turn in flight was cut and the daemon has exited
      And the next daemon hosts the child again, resuming its own conversation

    Scenario: A drain stop drains within the configured daemon.drain_timeout
      # new: OD-62/OD-63 and UX ruling 6 (owner, 2026-12-03).
      Given the home config says "daemon.drain_timeout: 1s"
      And a ctxloom daemon is serving for this home, hosting a child "brisk-copper-moth" that does not end its turn
      When I run "ctxloom daemon stop --drain"
      Then the command succeeds
      And after one second the child's turn in flight was cut and the daemon has exited

    Scenario: A stop even if live stops everything at once, its engines asked to stop
      # new: OD-62/OD-63 and UX ruling 6 (owner, 2026-12-03).
      Given an initialized ctxloom project
      And a ctxloom daemon is serving for this home, hosting a child "brisk-copper-moth"
      When I run "ctxloom daemon stop --even-if-live"
      Then the command succeeds
      And the hosted engines were ended cleanly before the daemon exited
      And the daemon has exited, and nothing says it serves

    Scenario: A live interactive session is told at once, left to its human for the drain's time, then asked to stop
      # new: OD-62/OD-63 and UX ruling 6 (owner, 2026-12-03).
      Given an interactive session "amber-swift-owl" is running in a terminal
      When I run "ctxloom daemon stop 2s"
      Then the command succeeds
      And the session's human was told at once "ctxloom is shutting down: this session will be stopped in 2s; finish and exit"
      And the session's engine was stopped and its end recorded

    Scenario: A time that is no duration is refused, and nothing is asked to stop
      # new: OD-62/OD-63 and UX ruling 6 (owner, 2026-12-03).
      Given a ctxloom daemon is serving for this home
      When I run "ctxloom daemon stop soon"
      Then the command exits with code 48
      And the error names "soon"
      And the daemon still serves

    Scenario: A plain stop kills a daemon that holds the store and does not answer, after a grace
      # new: stuck-boil (owner ruling D14c, 2026-12-04): a stalled daemon is a running daemon, and its pid is killed.
      Given a ctxloom daemon is serving for this home whose loop is stalled
      When I run "ctxloom daemon stop --format text"
      Then the command exits with code 0
      And the output says the stalled daemon was killed
      And the stalled daemon's process was killed

    Scenario: A drain asks, so a stalled daemon that cannot hear it is named, not killed
      # new: stuck-boil (owner ruling D14c, 2026-12-04): only the plain stop kills.
      Given a ctxloom daemon is serving for this home whose loop is stalled
      When I run "ctxloom daemon stop --drain"
      Then the command exits with code 32
      And the error names the daemon's pid
      And the stalled daemon's process still runs

  Rule: A SIGTERM to the daemon is a drain within the configured time, and a draining daemon takes no new work

    Scenario: A SIGTERM drains the daemon, which refuses new invocations meanwhile
      # new: OD-62/OD-63, `ctxloom daemon stop` and the SIGTERM drain (owner, 2026-11-15).
      Given the home config says "daemon.drain_timeout: 1h"
      And a ctxloom daemon is serving for this home, hosting a child "brisk-copper-moth" that does not end its turn
      When the daemon is sent SIGTERM
      Then "ctxloom daemon status --format json" reports it draining
      And "ctxloom session list" exits with code 48, naming "daemon-api-contract-draining"

    Scenario: A changed drain timeout lands while the daemon drains, and the drain honours it
      # new: OD-62/OD-63, `ctxloom daemon stop` and the SIGTERM drain (owner, 2026-11-15).
      Given the home config says "daemon.drain_timeout: 1h"
      And a ctxloom daemon is serving for this home, hosting a child "brisk-copper-moth" that does not end its turn
      When the daemon is sent SIGTERM
      And the home config is changed to say "daemon.drain_timeout: 1s"
      Then "ctxloom config show" succeeds and shows the new timeout
      And within a few seconds the child's turn in flight was cut and the daemon has exited

    Scenario: A second SIGTERM is the plain stop
      # new: OD-62/OD-63, `ctxloom daemon stop` and the SIGTERM drain (owner, 2026-11-15).
      Given a ctxloom daemon is serving for this home, hosting a child "brisk-copper-moth" that does not end its turn
      When the daemon is sent SIGTERM twice
      Then the hosted engines were ended cleanly before the daemon exited
