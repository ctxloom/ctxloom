# world: base
# NOT ported: nothing; the scenarios are new.

@doc
Feature: a message sent to a child reaches its engine once, on every engine

  A message sent to a child (`ctxloom session send --session <harp>
  {wake|steer|interrupt} "<text>" --id <id>`) is told to the child's engine
  exactly once: one turn on the message, never two, whichever delivery it was
  sent with, whichever engine hosts the child, and whether or not the daemon
  that hosts the child was restarted after the engine took it.

  The engine is what differs and nothing else: the same sends, the same
  assertion, over claude-code (a stand-in `claude`, one stream-json turn per
  prompt) and opencode (a stand-in `opencode acp`, one ACP `session/prompt`
  per prompt). Each stand-in records every prompt it receives, one line each,
  and the steps count the lines that hold the message.

  Rule: A message to an idle child is received once, whatever its delivery and its engine

    Scenario Outline: A message to an idle child is received exactly once
      # new: the same send over both engines.
      Given an initialized ctxloom project
      And an open, idle child "<child>" on engine "<engine>"
      When I run 'ctxloom session send --session <child> <delivery> "check the tests" --id m1'
      Then the command succeeds
      And the child received "check the tests" exactly once

      Examples:
        | engine      | child             | delivery  |
        | claude-code | brisk-copper-moth | wake      |
        | claude-code | brisk-copper-moth | steer     |
        | claude-code | brisk-copper-moth | interrupt |
        | opencode    | quiet-silver-fern | wake      |
        | opencode    | quiet-silver-fern | steer     |
        | opencode    | quiet-silver-fern | interrupt |

  Rule: A child runs under a runner process, whatever its engine

    Scenario Outline: A child's run issued a bootstrap credential to its runner
      # new: the one hosting path for every engine; a child the daemon hosted itself issues none.
      Given an initialized ctxloom project
      And an open, idle child "<child>" on engine "<engine>"
      Then the run of "<child>" issued its runner a bootstrap credential

      Examples:
        | engine      | child             |
        | claude-code | brisk-copper-moth |
        | opencode    | quiet-silver-fern |

  Rule: A message the engine already received is not told to it again by the daemon that comes after a restart

    Scenario: A claude-code child is not told a received message again after its daemon is restarted
      # new: the restart of the daemon that hosts the child.
      Given an initialized ctxloom project
      And an open, idle child "brisk-copper-moth" on engine "claude-code"
      When I run 'ctxloom session send --session brisk-copper-moth wake "check the tests" --id m1'
      Then the command succeeds
      And the child received "check the tests" exactly once
      When the number of times the child's engine was started is noted
      And the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then the child's run is hosted by the next daemon, its engine was not started again, and it received "check the tests" exactly once

    Scenario: An opencode child is not told a received message again after its daemon is restarted
      # new: the restart of the daemon that hosts the child.
      Given an initialized ctxloom project
      And an open, idle child "quiet-silver-fern" on engine "opencode"
      When I run 'ctxloom session send --session quiet-silver-fern wake "check the tests" --id m1'
      Then the command succeeds
      And the child received "check the tests" exactly once
      When the number of times the child's engine was started is noted
      And the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then the child's run is hosted by the next daemon, its engine was not started again, and it received "check the tests" exactly once

  Rule: A message whose turn was in flight when the daemon was killed is not told again by the daemon that comes after

    Scenario: A claude-code child is not told a message again whose turn was in flight when its daemon was killed
      # new: the restart of the daemon that hosts the child, mid-turn.
      Given an initialized ctxloom project
      And an open, idle child "brisk-copper-moth" on engine "claude-code"
      And the child's engine holds the turn of its next prompt open
      When I run 'ctxloom session send --session brisk-copper-moth wake "check the tests" --id m1'
      Then the command succeeds
      And the child received "check the tests" exactly once
      When the number of times the child's engine was started is noted
      And the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then the child's run is hosted by the next daemon, its engine was not started again, and it received "check the tests" exactly once

    Scenario: An opencode child is not told a message again whose turn was in flight when its daemon was killed
      # new: the restart of the daemon that hosts the child, mid-turn.
      Given an initialized ctxloom project
      And an open, idle child "quiet-silver-fern" on engine "opencode"
      And the child's engine holds the turn of its next prompt open
      When I run 'ctxloom session send --session quiet-silver-fern wake "check the tests" --id m1'
      Then the command succeeds
      And the child received "check the tests" exactly once
      When the number of times the child's engine was started is noted
      And the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then the child's run is hosted by the next daemon, its engine was not started again, and it received "check the tests" exactly once

  Rule: A message waiting for a turn when the daemon was killed is told once by the daemon that comes after

    Scenario Outline: A message waiting behind a turn in flight is told once after the daemon is killed and another comes
      # rewritten: the child's runner outlives the daemon, so its turn is still in flight under the next one, which holds the
      # message as the first did. The turn is lost only with its runner: the run's lease lapses, its incarnation ends once, and
      # the mail it owed is told once by the incarnation after it (a later interrupt cannot cut the turn: the feed tells a run's
      # items in order, and the interrupt is behind the message waiting).
      Given an initialized ctxloom project
      And an open, idle child "<child>" on engine "<engine>"
      And the child's engine holds the turn of its next prompt open
      When I run 'ctxloom session send --session <child> wake "the first one" --id m1'
      Then the command succeeds
      And the child received "the first one" exactly once
      When I run 'ctxloom session send --session <child> wake "check the tests" --id m2'
      Then the command succeeds
      And the child has not received "check the tests"
      When the number of times the child's engine was started is noted
      And the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then the child's run is hosted by the next daemon, and its engine was not started again
      And the child has not received "check the tests"
      When the child's runner is killed outright
      And the daemon's clock passes the lease's time of the child's run
      Then the child's engine is started again, and it received "check the tests" exactly once

      Examples:
        | engine      | child             |
        | claude-code | brisk-copper-moth |
        | opencode    | quiet-silver-fern |

  Rule: A message sent to a child whose runner is gone is told once by the daemon that comes after

    Scenario Outline: A message sent to a child with no runner and no turn in flight is told once after the daemon is killed, and not again after another
      # rewritten: a run no runner serves is judged by its lease, which the daemon's clock passing ends; its next incarnation is told once.
      Given an initialized ctxloom project
      And an open, idle child "<child>" on engine "<engine>"
      And the daemon's rounds are held
      And the child's runner is killed outright
      When I run 'ctxloom session send --session <child> wake "check the tests" --id m1'
      Then the command succeeds
      And "<child>"'s stream records "check the tests" sent, and its engine has not received it
      When the daemon is killed outright
      And the daemon's rounds are let go
      And a ctxloom daemon starts serving for this home
      And the daemon's clock passes the lease's time of the child's run
      Then the child's engine is started again, and it received "check the tests" exactly once
      # its second runner outlives the daemon killed next, so no third start is made.
      When the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then the child's engine has been started 2 times, and it received "check the tests" exactly once

      Examples:
        | engine      | child             |
        | claude-code | brisk-copper-moth |
        | opencode    | quiet-silver-fern |

  Rule: What the engine replays when its session is loaded again is history, never a message to tell again

    Scenario: An opencode child whose session is loaded again, its history replayed, is told no message again
      # new: opencode replays the session's history on session/load.
      Given an initialized ctxloom project
      And an open, idle child "quiet-silver-fern" on engine "opencode"
      When I run 'ctxloom session send --session quiet-silver-fern wake "check the tests" --id m1'
      Then the command succeeds
      And the child received "check the tests" exactly once
      When the child's runner is killed outright
      And the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      And the daemon's clock passes the lease's time of the child's run
      Then the child's engine is started again, and it received "check the tests" exactly once
      And the child's engine loaded its session again, and replayed what it had received

  Rule: A prompt the engine answered with an error is told to it once and never again

    Scenario: An opencode child whose engine failed a message is not told it again at its later turns' ends
      # new: a failed turn is a told turn (at most once); later turns end, and nothing hands the message back.
      Given an initialized ctxloom project
      And an open, idle child "quiet-silver-fern" on engine "opencode"
      And the child's engine refuses its next 5 prompts holding "check the tests"
      When I run 'ctxloom session send --session quiet-silver-fern wake "check the tests" --id m1'
      Then the command succeeds
      And the child's engine refused "check the tests" 1 times
      When I run 'ctxloom session send --session quiet-silver-fern wake "second" --id m2'
      Then the command succeeds
      And the child received "second" exactly once
      When I run 'ctxloom session send --session quiet-silver-fern wake "third" --id m3'
      Then the command succeeds
      And the child received "third" exactly once
      And the child's engine refused "check the tests" 1 times
      And the child has not received "check the tests"
