# world: base
# NOT ported: nothing; the idle close is new (the daemon retires a session no one is using).
Feature: idle sessions are closed — the daemon retires what no one is using

  A session quiet past its period (no turn in flight, no message or ask owed,
  no frontend attached) is closed by the daemon, orphan or not, with the
  cause `idle`. A child whose owner has ended waits the shorter orphan period;
  a session with no owner, the primary one. `ctxloom session keep` pins a
  session, and a pinned session is never closed. A close keeps the session's
  branches, worktrees and output directory and destroys no history, so it is
  in every build; it is terminal: a closed session cannot be resumed unless it
  is reopened explicitly. `session_idle_close`, `session_idle_close_orphan`
  and `session_idle_close_primary` set the periods (default 48h, 12h, 30d);
  `off` disables one. The scenarios wait for what the daemon records, and
  never sleep: a periods's second is real time.

  Scenario: An orphaned child idle past the period is closed, its work kept
    # new: the idle close.
    Given the idle periods are "30d" for a child, "2s" for an orphan and "30d" for a primary
    And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
    And its owner "amber-quiet-heron" has ended
    And the output directory of "brisk-copper-moth" holds a plan of the person's
    When the daemon has closed "brisk-copper-moth" for being idle
    Then "brisk-copper-moth" is closed with the cause "idle"
    And the output directory of "brisk-copper-moth" still holds that plan
    And "amber-quiet-heron" is told once that "brisk-copper-moth" was closed as idle

  Scenario: A primary with an attached terminal is never closed
    # new: the idle close.
    Given a child is closed after "8s" idle
    And a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
    And the primary "amber-quiet-heron" is attached on a terminal
    And the primary idle period is then shortened to "2s"
    When the daemon has closed "brisk-copper-moth" for being idle
    Then "amber-quiet-heron" is still open

  Scenario: A kept session is never closed
    # new: the idle close.
    # The period is shortened only once both sessions stand and one is kept: building them
    # takes as long as the machine is loaded, and a session idle meanwhile would be closed
    # before it could be kept.
    Given a child "brisk-copper-moth" of "amber-quiet-heron" that is open and idle
    And another child "olive-quiet-finch" of "amber-quiet-heron" that is open and idle
    And the session "brisk-copper-moth" is kept
    And the child idle period is then shortened to "2s"
    When the daemon has closed "olive-quiet-finch" for being idle
    Then "brisk-copper-moth" is still open

  Scenario: A session mid-turn is never closed
    # new: the idle close.
    Given a child is closed after "8s" idle
    And a child "brisk-copper-moth" that is in the middle of a turn
    And another child "olive-quiet-finch" of "amber-quiet-heron" that is open and idle
    When the daemon has closed "olive-quiet-finch" for being idle
    Then "brisk-copper-moth" is still open
