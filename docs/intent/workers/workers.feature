@workers
Feature: Workers: who is asked for an answer, and how a person's own worker is used

  A worker is a name that can be written to. These rules say what ctxloom does
  when a spawned worker says nothing to the worker that spawned it, how a
  person's own worker is resumed, and what it is given when it goes on. Words:
  spawning and spawned name the relation between two workers, whatever their
  roles; a child is a spawned worker.

  Alice is the person. "amber-quiet-heron" is her own worker, the spawning one;
  "brisk-copper-moth" is its child.

  Background:
    Given an initialized ctxloom project

  @WORKER-ANSWER-001 @pending
  Rule: When the agent of a spawned worker that owes its spawning worker an answer is silent for the time set, it is asked for its status, or, if its turn is over with a plain answer, that answer goes to the spawning worker; after the same silence again it is asked a second time, and after the same silence once more the spawning worker is told that there was no answer, and nothing more is done until it writes again.

    Silence is the time since the agent's last output: text, a tool call or a
    tool result. An agent that shows such signs of life is never asked, however
    long it works. The spawning agent has no turn that waits for its child, and
    a child that ends its turn without a message would be silent for ever. What
    the agent of the child does with the question is its own affair.

    Scenario Outline: The child is asked twice, and then the spawning worker is told how it stands
      # new: from the owner's answer. The time is set to a value that ctxloom does not use itself; the state in the message is one row for each kind.
      Given the time for an answer is set to 20 minutes
      And "brisk-copper-moth" <is in this state>
      When "amber-quiet-heron" sends it "now the docs"
      And 20 minutes pass, in silence
      Then its agent is asked for its status, as a message from ctxloom, at its next step if it is in a turn
      And the message says "ctxloom, for amber-quiet-heron: nothing from you has reached amber-quiet-heron for 20 minutes. Send amber-quiet-heron your status with message_send: done, still working on what, or blocked by what. Then go on."
      And "amber-quiet-heron" is told nothing yet
      When 20 minutes pass again, in silence
      Then its agent is asked a second time, in the same words but for 40 minutes, the time since its message
      And "amber-quiet-heron" is told nothing yet
      When 20 minutes pass again, in silence
      Then "amber-quiet-heron" is told that "brisk-copper-moth" has not answered, and <what it says>
      And nothing more is said to "amber-quiet-heron" or to "brisk-copper-moth" until "amber-quiet-heron" writes to it again

      Examples:
        | is in this state                                 | what it says                          |
        | is at work, in a turn since 10:05                | that it is at work since 10:05        |
        | is at rest, its agent not running                | that it is at rest                    |
        | is waiting for a yes of the person               | that it waits for a yes               |
        | is waiting for a usage limit that lifts at 14:00 | that it waits for a limit until 14:00 |

    Scenario: The message holds the child's last plain answer, if it has one
      # new: from the owner's answer. The last answer comes from the transcript, and a child that never answered has none.
      Given the time for an answer is set to 20 minutes
      And "brisk-copper-moth" has written "tests are red" as its last plain answer
      When "amber-quiet-heron" sends it "now the docs", and 60 minutes pass in silence
      Then "amber-quiet-heron" is told that it has not answered, and that its last plain answer was "tests are red"

    Scenario: A sign of life begins the count anew
      # new: from the owner's answer: aliveness resets the timer, and there is no upper limit.
      Given the time for an answer is set to 20 minutes
      When "amber-quiet-heron" sends "brisk-copper-moth" "now the docs"
      And 15 minutes pass, and the agent of "brisk-copper-moth" writes a tool call
      And 15 minutes pass in silence
      Then its agent has not been asked for its status
      When 5 more minutes pass in silence
      Then its agent is asked for its status
      When its agent writes a tool result every 10 minutes for 10 hours
      Then it is not asked again, and "amber-quiet-heron" is told nothing

    Scenario: A turn that is over with a plain answer passes that answer on, and asks nothing
      # new: from the owner's answer. Whole, marked, and never twice.
      Given the time for an answer is set to 20 minutes
      And the turn of "brisk-copper-moth" is over, with the plain answer "tests are red"
      When "amber-quiet-heron" sends it "now the docs", and 20 minutes pass in silence
      Then "amber-quiet-heron" is told "tests are red", whole, as the last answer of "brisk-copper-moth" that it did not send itself
      And its agent has not been asked for its status
      When 100 minutes pass in silence
      Then "amber-quiet-heron" is not told the same answer again

    @pending
    Scenario: The agent works again later and has still sent nothing
      # new: marked [inferred] in the design. Woken by one of its own children, say.
      Given the answer "tests are red" was passed on to "amber-quiet-heron"
      When the agent of "brisk-copper-moth" works again, ends the turn with the plain answer "tests are green", and is silent for 20 minutes
      Then "amber-quiet-heron" is told "tests are green", whole, as the last answer that it did not send itself

    Scenario: The runner cannot be reached
      # new: marked [inferred] in the design.
      Given the time for an answer is set to 20 minutes
      And the runner of "brisk-copper-moth" cannot be reached
      When "amber-quiet-heron" sends it "now the docs", and 20 minutes pass
      Then its agent has not been asked for its status
      When 20 more minutes pass, and the runner is still out of reach
      Then its agent is asked for its status

    Scenario: Without a setting the time is 30 minutes
      # new: what ctxloom uses unless changed, stated once.
      When "amber-quiet-heron" sends "brisk-copper-moth" "now the docs"
      And 29 minutes pass in silence
      Then its agent has not been asked for its status
      When 1 more minute passes
      Then its agent is asked for its status

  @WORKER-ANSWER-002 @pending
  Rule: What a spawned worker sends to its spawning worker, and a stop, a clear or a close of it, end the wait; an alarm that comes late changes nothing.

    One answer is enough, whatever it says. Whoever stopped a worker does not
    want it asked, and a daemon that was away must not ask twice.

    Scenario Outline: Nothing is asked after the wait has ended
      # new: from the owner's answer. One row for each way that the wait ends.
      Given the time for an answer is set to 20 minutes
      When "amber-quiet-heron" sends "brisk-copper-moth" "now the docs"
      And <what ends it>
      And 100 minutes pass
      Then its agent has not been asked for its status
      And "amber-quiet-heron" is not told that it has not answered

      Examples:
        | what ends it                                                         |
        | the agent of "brisk-copper-moth" sends "amber-quiet-heron" a message |
        | "amber-quiet-heron" stops "brisk-copper-moth"                        |
        | "amber-quiet-heron" clears "brisk-copper-moth"                       |
        | "amber-quiet-heron" closes "brisk-copper-moth"                       |

    Scenario: A message that crosses with the question ends the wait all the same
      # new: the order in which the two are recorded decides nothing more than that.
      Given the time for an answer is set to 20 minutes
      And its agent has been asked for its status once
      When the agent of "brisk-copper-moth" sends "amber-quiet-heron" a message
      And 20 minutes pass
      Then "amber-quiet-heron" is not told that it has not answered

    Scenario: The daemon is away when the time is due
      # new: from the owner's answer. The time of the second question counts from the first one.
      Given the time for an answer is set to 20 minutes
      When "amber-quiet-heron" sends "brisk-copper-moth" "now the docs"
      And the daemon is away for 50 minutes and then comes back
      Then its agent has not been asked for its status, since the time that the daemon was away counts nothing
      When 20 minutes pass in silence
      Then its agent is asked for its status
      When 20 minutes pass in silence
      Then its agent is asked a second time
      When 20 minutes pass in silence
      Then "amber-quiet-heron" is told that it has not answered

  @WORKER-ANSWER-003 @pending
  Rule: Only a message of the spawning worker starts the wait, and each one starts it anew.

    The person writes to a child as she likes; the spawning worker is the one
    that waits for an answer.

    Scenario: A second message starts the time again
      # new: the first message's time is not counted on.
      Given the time for an answer is set to 20 minutes
      When "amber-quiet-heron" sends "brisk-copper-moth" "now the docs"
      And 15 minutes pass, and "amber-quiet-heron" sends it "and the tests"
      And 15 minutes pass in silence
      Then its agent has not been asked for its status
      When 5 more minutes pass
      Then its agent is asked for its status

    Scenario: A message of the person starts no wait
      # new: from the owner's answer: a message of the spawning agent.
      Given the time for an answer is set to 20 minutes
      When Alice sends "brisk-copper-moth" "how far are you?"
      And 100 minutes pass in silence
      Then its agent has not been asked for its status

  @WORKER-SESSION-001 @pending
  Rule: A worker has one agent at work at a time, and a resume of one that is in use is refused at once, saying since when and where it runs and how to follow it.

    That is a rule of the worker for now, and no law of the design: each
    conversation has its own record, and nothing that is stored counts on there
    being one. A message, a stop and a clear need only the worker's name, and
    one agent has the worktree.

    Scenario: A second terminal is refused
      # new: from the owner's answer.
      Given Alice's own worker "amber-quiet-heron" runs in her terminal since 09:12
      When she runs "ctxloom worker resume amber-quiet-heron" in a second terminal
      Then the command is refused at once
      And it says that the worker runs since 09:12, and where, and how to follow it
      And the first terminal is not disturbed

  @WORKER-RESUME-001 @pending
  Rule: A person's own worker is resumed from any directory and works in its own; if that directory is gone, the start is refused and names it.

    Where she types the command says nothing about where the work is.

    Scenario Outline: Alice resumes from elsewhere
      # new: from today's way, as the owner has it for the first cut.
      Given Alice's own worker "amber-quiet-heron" works in its directory <directory>, and has been stopped
      When Alice runs "ctxloom worker resume amber-quiet-heron" in another directory
      Then <what follows>

      Examples:
        | directory             | what follows                                                          |
        | that exists           | its agent works in that directory                                     |
        | that no longer exists | the start is refused, naming that directory, and no agent was started |

  @WORKER-RESUME-002 @pending
  Rule: A command that opens or resumes a worker waits while a run before it is still being cleaned up, and says so; `ctxloom run` where one of her workers runs already opens another worker, and says that it does.

    Opening and resuming are one command, `ctxloom run`, as today.

    Scenario: The earlier run is not done yet
      # new: from the owner's answer.
      Given the run before Alice's resume of "amber-quiet-heron" is still being cleaned up
      When Alice runs "ctxloom worker resume amber-quiet-heron"
      Then the command says that it waits for that
      And the agent starts when the cleaning up is done

    Scenario: A second worker in the same role
      # new: from the owner's answer.
      Given Alice's own worker "amber-quiet-heron" in the role "developer" runs
      When Alice runs "ctxloom run developer" in another terminal
      Then a new worker is opened and its agent starts
      And the terminal says that it is another worker than "amber-quiet-heron"

  @WORKER-GOON-001 @pending
  Rule: When a worker goes on, its permissions are those of its role as it is now, and its model and effort those that it was opened with.

    A permission that was tightened should reach a worker that is open; a model
    is the one that the person chose.

    Scenario: The role changed meanwhile
      # new: from the owner's answer. Permissions, model and effort each in one row.
      Given a worker in the role "developer", opened with the model "sonnet" and the effort "low"
      And the role is then edited to give the model "opus", the effort "high" and one more permission to deny
      When the worker is resumed
      Then its agent has the model "sonnet" and the effort "low"
      And its agent has the permission that was added

    Scenario: The guidance changed meanwhile
      # new: from the owner's answer. Guidance, skills and servers as they are now, and what changed is said.
      Given a worker in the role "developer" whose fragment "naming" was edited, and whose server "search" was removed, since it was opened
      When the worker is resumed
      Then its agent is given the fragment "naming" as it is now, and has no server "search"
      And it is told that "naming" changed and that "search" is gone

  @WORKER-GOON-002 @pending
  Rule: A worker whose role is refused when it goes on is stopped only for safety: a guard that its program cannot carry, or prompts that are off; for any other refusal it goes on, and the person is told.

    The night must not be lost for a thing that is no danger.

    Scenario Outline: A refusal of the role, and what it does to a child that crashed
      # new: from the owner's answer. One row for each kind.
      Given a child "brisk-copper-moth" that crashed, and whose role was edited meanwhile so that <the fault>
      When it is started again
      Then <what follows>

      Examples:
        | the fault                                   | what follows                                          |
        | a hook that says `on_failure: deny` is lost | nothing starts, and the inbox says why and what to do |
        | its prompts are off where that is refused   | nothing starts, and the inbox says why and what to do |
        | a fragment of its profile is gone           | it starts without it, and the inbox says so           |
        | its role is gone                            | nothing starts, and the refusal names the role        |


  @WORKER-GOON-003 @pending
  Rule: When a worker goes on and its conversation is gone or cannot be read, it starts with a new conversation and says so; its role, name, directory and messages stay.

    The work is in the worktree and the messages are the worker's own; only the
    conversation is lost.

    Scenario Outline: The conversation is lost
      # new: from the owner's answer. The person at her terminal, and a spawned worker whose spawning worker is told.
      Given <a worker> that has been stopped, and whose conversation is gone
      When it is resumed
      Then its agent starts with a new conversation, and its role, name, directory and waiting messages are as they were
      And <who is told> that its conversation was gone, and that it began a new one

      Examples:
        | a worker                      | who is told                             |
        | Alice's own worker            | Alice, at her terminal,                 |
        | the child "brisk-copper-moth" | its spawning worker "amber-quiet-heron" |
