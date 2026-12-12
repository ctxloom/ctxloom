# world: base
# NOT ported: nothing; new (P5, owner rulings 2026-11-25 "Liveness: LEASES, in P5", pattern 3 of the messages-only design).

@doc
Feature: leases — a runner holds its run by recorded facts, its stop and notices are commands it follows, and a watch is a recorded fact

  LIVENESS AND CONTROL ARE FACTS (the messages-only design, pattern 3). A run
  is held by a LEASE: its holder (the launcher that owes it a runner, then
  the runner's frontend or the daemon that hosts it) records that it is
  alive (`LeaseTaken`, `LeaseRenewed`, `LeaseReleased` on the run's stream)
  and the scheduler's alarm `run-lease:<run>` ends a run whose holder stopped
  saying so (a started run for runner loss, one still owed a runner
  orphaned). Nothing probes an advisory file lock, a pid or a file. A daemon
  that has just started grants every open lease one more period
  (`LeaseGraced`), so a holder that was alive while no daemon served can
  renew to the new one. A frontend is stopped and told by commands on its
  run's stream (`StopRequested`, `HolderNotified`), never by a `<pid>.stop`
  or `<pid>.notice` file; a session is WAKEABLE while a watch of it is
  recorded open (`WatchOpened`, `WatchClosed` on the session's stream).

  The scenarios read the record (`ctxloom test record`, every stream of the
  one store). `CTXLOOM_TEST_LEASE_SECONDS` (test-support) is the lease's time
  in seconds, passed on to the daemon a command starts, so a scenario waits
  seconds, bounded, never the sixty a lease lasts (renewed every twenty, owner ruling 2026-11-27). The one scenario that
  stands for a lease's time passing moves the daemon's clock on instead of waiting for it
  (`test-clock-skew` in the daemon's directory, test-support), so the lapse is the daemon's next round
  and never a race against a loaded machine. What a lock probe could do
  that a lease cannot (see `.plan/messages-only.design.md`, "P5") is the cost
  the design states: a holder that died is noticed within the lease's time,
  not at once.

  A renewal is delivered to the daemon serving or dropped, never held in the
  fact-spool (a held renewal flushed late would extend a lease on stale
  evidence). With no daemon serving, `ctxloom daemon stop` starts none (a
  daemon it started would be the running binary's and receive old holds), so
  there is nothing to ask.

  Rule: A run whose holder stopped renewing is ended by its lease's alarm

    Scenario: A frontend that stopped renewing ends its run for runner loss though its session's lock is still held
      # new: P5 (replaces the sweep's probe of the session's lock: `RunLocks::session`, `Sweeper`).
      Given the lease of a run lasts 3600 seconds
      And an interactive session "amber-swift-owl" whose assistant is running on its terminal
      And the session's run records a lease taken by its frontend
      And the session's run records its runner started
      When the session's frontend is frozen, its file locks still held
      And the daemon's clock passes the lease's time
      Then within 30 seconds the session's run is ended for runner loss, its detail saying the lease expired
      And the run's stream records no lease released

    Scenario: An orderly end releases the lease before the run ends, so no lapse is ever recorded
      # new: P5 (replaces the run's own lock let go "once RecordRunnerStarted is recorded" and the session's lock let go "after the exit is reported").
      Given the lease of a run lasts 3 seconds
      And an interactive session "amber-swift-owl" whose assistant is running on its terminal
      And the session's run records a lease taken by its frontend
      When I run "ctxloom daemon stop now"
      Then the command succeeds
      And the run's stream records the lease released, then the run's end for its runner's exit

  Rule: A renewed lease keeps a run live across a daemon restart

    Scenario: A daemon that starts adopts the open lease, and its live holder keeps the run past the lease's time without recording anything
      # new: P5 (replaces the start-up sweep's and the adoption's probe of the locks: `Sweeper`, `adopt.rs`).
      Given the lease of a run lasts 3 seconds
      And an interactive session "amber-swift-owl" whose assistant is running on its terminal
      And the session's run records a lease taken by its frontend
      When the daemon is killed and the next command starts another
      Then the session's run is still not ended after 7 seconds
      And the session's run records no renewal and no grace

  Rule: A frontend is stopped and told by commands on its run's stream

    Scenario: A drain tells a live frontend and then asks it to stop, as commands, in that order
      # new: P5 (replaces `<pid>.notice` and `<pid>.stop`, `FrontendLocks::{tell,ask_to_stop}`).
      Given an interactive session "amber-swift-owl" is running in a terminal
      When I run "ctxloom daemon stop 2s"
      Then the command succeeds
      And the session's human was told at once "ctxloom is shutting down: this session will be stopped in 2s; finish and exit"
      And the session's run records the holder told, then the stop requested, in that order

  Rule: A session of an engine no runner hosts is wakeable while a watch of it is recorded open

    # A claude primary is wakeable with no watch (its run's feed holds a message's turn until a
    # client attaches), so these scenarios run on an opencode primary, whose wakeability still
    # rides on the watch. The server that opens the watch is given claude's socket, the only
    # wake an engine exports today: the watch's recording does not depend on the session's engine.
    Scenario: A server's watch is a recorded fact, and it makes the session wakeable
      # new: P5 (replaces `SessionWatches`: the daemon's in-memory count of open `WatchSession` calls).
      Given an initialized ctxloom project
      And Alice's opencode session "amber-quiet-heron" is running
      And Alice's session "amber-quiet-heron" is idle in her terminal, the ctxloom MCP server its engine started watching it
      Then the session's stream records a watch opened
      And "amber-quiet-heron" is wakeable

    Scenario: A watch that ends is recorded closed, and the session is no longer wakeable
      # new: P5 (replaces `SessionWatches`).
      Given an initialized ctxloom project
      And Alice's opencode session "amber-quiet-heron" is running
      And Alice's session "amber-quiet-heron" is idle in her terminal, the ctxloom MCP server its engine started watching it
      When her engine ends and its server's input closes
      Then the session's stream records that watch closed
      And "amber-quiet-heron" is not wakeable

  Rule: A session of an engine a runner hosts is wakeable with no watch

    Scenario: A claude primary is wakeable before any watch of it is recorded
      # new: the run client feeds a claude terminal, so acceptance does not wait on a watch.
      Given an initialized ctxloom project
      And Alice's session "amber-quiet-heron" is running
      Then "amber-quiet-heron" is wakeable
      And the session's stream records no watch opened

  Rule: A daemon that starts closes the watches the daemon before it left open

    Scenario: A daemon that starts closes the watches the daemon before it left open
      # new: P5 (a watch's stream dies with its daemon; the recorded fact must not outlive it).
      Given an initialized ctxloom project
      And Alice's opencode session "amber-quiet-heron" is running
      And Alice's session "amber-quiet-heron" is idle in her terminal, the ctxloom MCP server its engine started watching it
      When the daemon is killed and the next command starts another
      Then the session's stream records that watch closed by the daemon's start
