@workers
Feature: Workers: whose messages wait, who is asked for an answer, when a child has finished, and how a person's own worker is used

  A worker is a name that can be written to. These rules say what becomes of a
  message that is not answered yet, what ctxloom does when a spawned worker says
  nothing to the worker that spawned it or says that it has finished, how a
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
  Rule: What a spawned worker sends to its spawning worker, its word that it has finished, and a stop, a clear or a close of it, end the wait; an alarm that comes late changes nothing.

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
        | the agent of "brisk-copper-moth" says that it has finished           |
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

  @WORKER-MAIL-001 @pending
  Rule: After a clear, the new conversation is given what no turn had answered before it, once, and nothing that was answered.

    The new conversation knows nothing of the old one, so an agent that is told
    an answered thing there would do it again. That the new conversation begins
    empty is RUN-FEED-009's.

    Accepted exceptions, in which it can be given a message again: the message
    was answered, but the runner was killed before that was recorded, and then
    came the clear. And at a terminal: nobody can tell whether the message had
    reached the program or still waited in it, or the disk was full at that
    moment.

    Scenario Outline: Alice types a clear just after an answer, and the word of the answer comes late
      # new: the new conversation is known before the old one has told what it answered. The program goes on through a clear that is typed.
      Given Alice's own worker "amber-quiet-heron", whose agent has answered "check the tests"
      And "now the docs" waits for it
      And <what comes late>
      When Alice types her program's own clear in her terminal
      And what was held is let go
      Then the agent received "now the docs" once, in the new conversation
      And it was not given "check the tests" in the new conversation

      Examples:
        | what comes late                                                 |
        | the word that "check the tests" is answered is held on its way  |
        | the word that the new conversation has begun is held on its way |

    Scenario: The program itself takes a message along into the new conversation
      # new: a message that was handed over just as Alice pressed Enter waits in the program, and outlives the clear.
      Given Alice's own worker "amber-quiet-heron", whose program holds "now the docs" for after its turn
      When Alice types her program's own clear in her terminal
      And its agent begins a turn on "now the docs" in the new conversation, before ctxloom gives it anything there
      Then the agent received "now the docs" once in all

    Scenario: The old conversation has read a message and not answered it
      # new: that the old conversation holds it is not enough; the new one knows nothing of it.
      Given Alice's own worker "amber-quiet-heron", whose turn on "check the tests" has failed with an error of the provider
      When Alice types her program's own clear in her terminal
      Then the agent received "check the tests" once in the new conversation

  @WORKER-MAIL-002 @pending
  Rule: A message that is sent to a child whose agent is being ended is given to its next run, and that run starts for it.

    Nobody can see from outside how far an ending has got. Who may start a
    stopped worker by a message is not said here.

    Scenario Outline: The message comes while the agent is being ended
      # new: a stop and a clear; and a stop so early that the daemon has not yet heard that the agent was started.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" <in this state>
      When "amber-quiet-heron" <ends it>
      And "amber-quiet-heron" sends it "now the docs" before its agent has ended
      Then the agent that was being ended has not received "now the docs"
      And a new run of "brisk-copper-moth" starts without anyone asking
      And its agent received "now the docs" once

      Examples:
        | in this state                                                      | ends it   |
        | whose agent is held in a turn on "check the tests"                 | stops it  |
        | whose agent is held in a turn on "check the tests"                 | clears it |
        | whose agent was just started, the word of which is held on its way | stops it  |

  @WORKER-MAIL-003 @pending
  Rule: A message that waits does not shorten the waits between the starts of a child whose agent dies at each start, and does not start one that was given up or stopped after it was sent.

    An agent that dies before it is given anything would otherwise be started
    again at once, all night.

    Scenario Outline: The agent dies before it is given its message
      # new: the waits are set to values that ctxloom does not use itself.
      Given a child that keeps crashing is given up after <time>, and no wait before a new start is longer than <longest wait>
      And a child "brisk-copper-moth" whose agent dies at each start, before it is given a message
      When "brisk-copper-moth" is sent "check the tests"
      And the clock passes each wait in turn until just before <time> after the first crash
      Then it was started again after each wait, and no wait was shorter than the one before it
      When <time> has passed since the first crash
      Then "brisk-copper-moth" is given up, and "check the tests" waits for it
      When another <time> passes
      Then it was not started again

      Examples:
        | time       | longest wait |
        | 90 minutes | 3 minutes    |

    Scenario: A stop holds against a message that was sent before it
      # new: the message was on its way to an agent that had died already.
      Given a child "brisk-copper-moth" whose agent has died, which the daemon has not heard yet
      When "brisk-copper-moth" is sent "check the tests"
      And Alice stops it before that message has started it again
      Then no agent of "brisk-copper-moth" is running
      And "check the tests" waits for it

  @WORKER-MAIL-004 @pending
  Rule: A message that no turn had taken when its worker was stopped goes to the worker's next run, unless the conversation holds it; then it is not given again.

    She stopped the work, not the message. What a turn had taken when it was
    cut is not given again: whoever stopped it had a reason (RUN-FEED-002).

    Scenario Outline: Alice stops the worker just after her message
      # new: from the owner's answer. The program has the message, and no turn has begun on it.
      Given Alice's own worker "amber-quiet-heron", whose agent has been given "now the docs"
      And no turn has begun on it, and the conversation <holds it or not>
      When Alice stops "amber-quiet-heron", and then resumes it
      Then the agent of the next run received "now the docs" <how often>

      Examples:
        | holds it or not  | how often |
        | does not hold it | 1 times   |
        | holds it         | 0 times   |

  @WORKER-MAIL-005 @pending
  Rule: A message larger than 512 KiB is refused at once, and its sender is told its size, the limit, and to put the text into a file.

    One message must fit into what the agent can hold in its conversation. How
    many messages wait for a worker has no limit.

    Scenario Outline: The message is too large
      # new: from the owner's answer. The person at her command, and an agent by its tool. The limit is stated here, once.
      When <who sends> "brisk-copper-moth" a message of 600 KiB
      Then <what is refused>, saying that the message has 600 KiB, that at most 512 KiB are taken, and to put the text into a file
      And no message waits for "brisk-copper-moth", and its agent received none

      Examples:
        | who sends                              | what is refused                 |
        | Alice sends                            | her command is refused          |
        | the agent of "amber-quiet-heron" sends | the call of its tool is refused |

  @WORKER-FINISH-001 @pending
  Rule: When a child says that it has finished, the lists show that it thinks so and its spawning worker is asked, once; it stays open until that one agrees.

    The agent judges its own work, and it can be wrong about what was asked of
    it. Whoever gave the work decides.

    Scenario Outline: The child says so, and nothing is closed
      # new: from the owner's answer. Without and with open children of its own.
      Given a child "brisk-copper-moth" of "amber-quiet-heron", <with children or not>
      When its agent says that it has finished, with the last words "the docs are done"
      Then "ctxloom worker list" shows that "brisk-copper-moth" thinks it has finished
      And "amber-quiet-heron" is asked "brisk-copper-moth thinks that it has finished: the docs are done.", and told how to agree and what to do if it does not
      And <what the question adds>
      And "brisk-copper-moth" is still open, and its agent has not been ended

      Examples:
        | with children or not                         | what the question adds                                       |
        | which has no children                        | the question names no open children                          |
        | which has the open child "quiet-silver-fern" | the question says that it still has "quiet-silver-fern" open |

    Scenario: The child says so twice
      # new: the same claim repeated, with nothing new in between.
      Given the agent of "brisk-copper-moth" has said that it has finished
      When it says so again, and has been given nothing meanwhile
      Then "amber-quiet-heron" has been asked once

    Scenario: The child says so while the daemon is away
      # new: the child does not wait for the daemon, and what it sent before arrives before.
      Given the daemon is away
      When the agent of "brisk-copper-moth" sends "amber-quiet-heron" "tests are green", and then says that it has finished
      Then its agent is told at once that this was taken
      When the daemon is back
      Then "amber-quiet-heron" received "tests are green", and after it the question whether "brisk-copper-moth" has finished, each once

  @WORKER-FINISH-002 @pending
  Rule: When the spawning worker agrees that a child has finished, the child may end its turn, its agent ends, and it is closed and shown as finished.

    What happens to its worktree and to its own children is that of every close.

    Scenario Outline: The spawning worker agrees
      # new: from the owner's answer. In a turn, at rest, and stopped.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" whose agent has said that it has finished
      And <its state>
      When "amber-quiet-heron" agrees
      Then <what comes first>
      And "brisk-copper-moth" is closed, no agent of it is running, and "ctxloom worker list" with the closed ones shows it as finished

      Examples:
        | its state                       | what comes first                  |
        | its agent is still in that turn | that turn ends by itself, not cut |
        | its agent waits at its prompt   | its agent is ended                |
        | it has been stopped since       | no agent of it is started         |

    Scenario: The turn does not end
      # new: the time is set to a value that ctxloom does not use itself.
      Given a close has 20 seconds to take
      And a child "brisk-copper-moth" whose agent has said that it has finished, and whose turn does not end
      When "amber-quiet-heron" agrees, and 20 seconds pass
      Then its agent is ended all the same, and "brisk-copper-moth" is closed

    Scenario: The spawning worker agrees twice
      # new: the same yes repeated.
      Given a child "brisk-copper-moth" whose agent has said that it has finished, and is still in that turn
      When "amber-quiet-heron" agrees, and agrees again before that turn has ended
      Then neither is refused, and the turn is not cut
      And "brisk-copper-moth" is closed once

    Scenario: The child still has an open child
      # new: as at a close.
      Given a child "brisk-copper-moth" that has the open child "quiet-silver-fern", and whose agent has said that it has finished
      When "amber-quiet-heron" agrees
      Then it is refused, naming "quiet-silver-fern", and both are open
      When "amber-quiet-heron" agrees, and asks for its children to be closed too
      Then both are closed

  @WORKER-FINISH-003 @pending
  Rule: A child that is sent something after it said that it has finished no longer counts as finished; a yes that comes then is refused, says so, and closes nothing.

    The child is at work again, and a yes to what it said before would end that
    work.

    Scenario Outline: Something new came before the yes
      # new: from the design: whoever sends it, the child works again.
      Given the agent of "brisk-copper-moth" has said that it has finished, and "amber-quiet-heron" has been asked
      When <who sends> it "one thing is missing"
      Then "ctxloom worker list" no longer shows that "brisk-copper-moth" thinks it has finished
      When "amber-quiet-heron" agrees to what it was asked
      Then it is refused, saying that "brisk-copper-moth" has been given something new since
      And "brisk-copper-moth" is open, and its agent received "one thing is missing" once

      Examples:
        | who sends                 |
        | "amber-quiet-heron" sends |
        | Alice sends               |

    Scenario: New work was on its way when the child said that it has finished
      # new: the child did not know of it yet.
      Given "amber-quiet-heron" has sent "brisk-copper-moth" "and the notes", which its agent has not been given yet
      When the agent of "brisk-copper-moth" says that it has finished
      Then "amber-quiet-heron" is not asked whether it has finished
      And the agent of "brisk-copper-moth" received "and the notes" once
      When it says that it has finished after that
      Then "amber-quiet-heron" is asked, once

    Scenario: Work that comes after the yes
      # new: the other order: it is closing already.
      Given "amber-quiet-heron" has agreed that "brisk-copper-moth" has finished, and its turn has not ended yet
      When Alice sends it "one thing is missing"
      Then her command is refused, saying that "brisk-copper-moth" is closing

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
