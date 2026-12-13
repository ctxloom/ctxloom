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

  Rule: A message the engine already received is not told to it again by the daemon that comes after a restart

    Scenario: A claude-code child is not told a received message again after its daemon is restarted
      # new: the restart of the daemon that hosts the child.
      Given an initialized ctxloom project
      And an open, idle child "brisk-copper-moth" on engine "claude-code"
      When I run 'ctxloom session send --session brisk-copper-moth wake "check the tests" --id m1'
      Then the command succeeds
      And the child received "check the tests" exactly once
      When the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then the child's engine is started again, and it received "check the tests" exactly once

    # EXPECTED RED until the loop path is deleted (unit U3 of the engines MVP
    # plan; task angelic-theater: an opencode child's messages are told from
    # the pending-messages read model, and exactly-once across a restart is
    # not held there). It is left out of the run, as every known-red scenario
    # is (`@pending`), and runs again when the tag is dropped: the unit that
    # puts opencode children under the runner (U2) drops it and turns it green.
    @pending
    Scenario: An opencode child is not told a received message again after its daemon is restarted
      # new: the restart of the daemon that hosts the child.
      Given an initialized ctxloom project
      And an open, idle child "quiet-silver-fern" on engine "opencode"
      When I run 'ctxloom session send --session quiet-silver-fern wake "check the tests" --id m1'
      Then the command succeeds
      And the child received "check the tests" exactly once
      When the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      Then the child's engine is started again, and it received "check the tests" exactly once
