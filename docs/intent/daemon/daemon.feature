@daemon
Feature: The record, from one build of ctxloom to the next

  The daemon keeps the record, and each runner that of its own runs. These
  rules say what becomes of them when ctxloom is replaced by another build.
  What happens to agents that are at work meanwhile is told by RUN-PLACE-001
  and RUN-PLACE-005.

  Alice is the person. "amber-quiet-heron" is her own worker.

  @DAEMON-STORE-001 @pending
  Rule: Going back to an older build of ctxloom is not supported: an older build refuses a record that a newer one wrote, as a whole, and says so.

    An older build does not know everything that a newer one records. If it went
    on, single workers would fail, one after the other, and nobody would know
    why.

    Scenario Outline: An older build does nothing with the record of a newer one
      # new: from the owner's answer. A command that only reads, one that starts a worker, and one that goes on with a worker.
      Given a newer build of ctxloom has recorded Alice's own worker "amber-quiet-heron", and no daemon runs
      When Alice runs <a command> with an older build
      Then it is refused, saying that a newer build of ctxloom wrote the record, and that going back is not supported
      And no agent was started
      And the record is unchanged

      Examples:
        | a command                                |
        | "ctxloom worker list"                    |
        | "ctxloom run developer"                  |
        | "ctxloom worker resume amber-quiet-heron" |

    Scenario: The newer build goes on after an older one was refused
      # new: the refusal has done no harm.
      Given a newer build of ctxloom has recorded Alice's own worker "amber-quiet-heron", which has answered "check the tests"
      And an older build has refused that record
      When Alice runs "ctxloom worker resume amber-quiet-heron" with the newer build
      Then the agent of "amber-quiet-heron" goes on in the same conversation

  @DAEMON-STORE-002 @pending
  Rule: A newer build of ctxloom reads what an older one recorded, and goes on with it.

    Nobody should have to choose between an upgrade and their history. It holds
    from the first build that is installed; what was recorded before is not
    read.

    Scenario: Workers of an older build go on after an upgrade
      # new: from the owner's answer. What is read, and what was still to be done.
      Given an older build of ctxloom has recorded Alice's own worker "amber-quiet-heron", for which the message "now the docs" waits
      When ctxloom is replaced by a newer build
      Then "ctxloom worker list" shows "amber-quiet-heron"
      When Alice runs "ctxloom worker resume amber-quiet-heron"
      Then the agent of "amber-quiet-heron" goes on in the same conversation
      And "now the docs" was received once
