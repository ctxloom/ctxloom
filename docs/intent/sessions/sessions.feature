@sessions
Feature: Sessions: when an agent is started, and when a start is given up

  A session is one conversation with an agent. These rules say when ctxloom
  takes a start for failed.

  "brisk-copper-moth" is a child of Alice's own worker "amber-quiet-heron".

  Background:
    Given an initialized ctxloom project

  @SESSION-START-001 @pending
  Rule: A start whose time runs out while the daemon is away or the computer sleeps is not given up for that: its whole time begins anew when the daemon is back or the computer awake.

    While the daemon is away or the computer sleeps, an agent can start and
    nobody hears of it. A stop and a clear are another matter: they do not take
    longer because the daemon was away.

    Scenario Outline: The agent has started, and nobody could hear of it
      # new: from the owner's answer. The time is set to a value that ctxloom does not use itself; the word of the start comes only after the alarm.
      Given a child's agent has 40 seconds to start
      And "brisk-copper-moth" is being started
      When <nobody can hear>, and its agent starts meanwhile
      And 10 minutes later <it is over>, and the word of the start comes 30 seconds after that
      Then the agent of "brisk-copper-moth" has not been ended, and works on
      And it has been started 1 time

      Examples:
        | nobody can hear           | it is over            |
        | the daemon is killed      | the daemon is back    |
        | the computer falls asleep | the computer is awake |

    Scenario: The daemon is killed a second time
      # new: the time begins anew each time.
      Given a child's agent has 40 seconds to start
      And the daemon was killed while "brisk-copper-moth" was being started, and its agent started meanwhile
      When the daemon is back for 30 seconds, is killed again, and is back after 10 minutes
      And the word of the start comes 30 seconds after that
      Then the agent of "brisk-copper-moth" has not been ended, and works on

    Scenario: The start has really failed
      # new: the other side: it is noticed later, and it is noticed.
      Given a child's agent has 40 seconds to start
      And the daemon was killed while "brisk-copper-moth" was being started, and its agent never starts
      When the daemon is back after 10 minutes, and 39 seconds pass
      Then the start of "brisk-copper-moth" is not given up yet
      When 1 more minute passes
      Then that start is given up, and what is left of it is ended

    @pending
    Scenario: A stop does not take longer because the daemon was away
      # new: marked [inferred] in the design.
      Given an agent and its runner have 20 seconds to react to a stop
      And Alice has stopped "brisk-copper-moth", whose runner does not react
      When the daemon is killed, and is back after 10 minutes
      Then the agent of "brisk-copper-moth" is ended as soon as the runners have had their short time to connect
