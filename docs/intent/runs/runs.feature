@runs
Feature: Runs: the agent at a person's terminal, and what a run leaves behind

  A run is one life of an agent. These rules say how a person's own worker is
  used at her terminal: what she may do while the program starts, what a signal
  means, what the command says while the agent runs and when it ends, and how and when
  a message reaches her agent. They say which messages count as answered, and
  that one which was not taken up holds up no other; and how an agent at work
  learns that its guidance has changed. They say, too, that each run has a record of its own, and what time counts while an ask waits.

  Alice is the person. "amber-quiet-heron" is her own worker.

  Background:
    Given an initialized ctxloom project

  @RUN-TERMINAL-001 @pending
  Rule: At a terminal there is no time limit until the agent's program has started.

    She may be sitting before a login or a dialog of the program. What a child
    is given as a time for its start does not apply to her.

    Scenario: The program waits for her
      # new: from the owner's answer. A time that is longer than any that ctxloom sets for a child's start.
      Given a time of 10 seconds is set for the start of a child's agent
      And Alice runs "ctxloom run developer", and the program asks her to log in
      When she answers it after 20 minutes
      Then the program starts, and the command has not ended or refused meanwhile

  @RUN-TERMINAL-002 @pending
  Rule: Ctrl-C belongs to the program; a SIGTERM or a SIGHUP to the command is a stop, as closing the terminal is.

    The program knows what Ctrl-C means on its screen. A signal to the command
    says that nobody sees the screen any more.

    Scenario Outline: What Alice or her window does
      # new: from the owner's answer. One row for each.
      Given Alice's own worker "amber-quiet-heron" runs in her terminal
      When <she or the window does this>
      Then <what follows>

      Examples:
        | she or the window does this | what follows                                                     |
        | Alice presses Ctrl-C        | the program receives it, and the run goes on if the program does |
        | the command gets a SIGTERM  | the run is stopped, and the worker rests                         |
        | the command gets a SIGHUP   | the run is stopped, and the worker rests                         |

  @RUN-TERMINAL-003 @pending
  Rule: When the agent at her terminal ends, the command says in one line why and how to resume, except when she closed the terminal herself; its exit code is the program's, 128 and the signal if it was stopped by one, and 1 for a refusal.

    She finds out at the shell what happened and what to type. A script finds out
    by the code.

    Scenario Outline: How the agent ended
      # new: from the owner's answer. One row for each kind of end.
      Given Alice runs "ctxloom run developer"
      When <the agent ends this way>
      Then the command's last line says why, and that "ctxloom worker resume amber-quiet-heron" resumes it
      And the command returns <the code>

      Examples:
        | the agent ends this way                      | the code                         |
        | the program exits with the code 3            | 3                                |
        | the worker is stopped by a SIGTERM           | 143, which is 128 and the signal |
        | the start is refused for a missing directory | 1                                |

    Scenario: She closes the terminal herself
      # new: the one end that says nothing, since nobody reads it.
      Given Alice runs "ctxloom run developer" in a terminal
      When she closes that terminal
      Then the run is stopped, and no line is written

  @RUN-TERMINAL-004 @pending
  Rule: A message to an agent at a terminal reaches it while the agent waits at its prompt and while it works, at the moment its way of delivery says.

    Not through hooks: a hook cannot wake a program that waits. The program's own way in is used,
    and the sender is told if the program has none for the way asked.

    @probe @every-agent
    Scenario Outline: The agent is at its prompt, or in a turn
      # new: from the owner's answer. One row for each way and each state.
      Given Alice's own worker "amber-quiet-heron" at her terminal, <in this state>
      When "brisk-copper-moth" sends it "now the docs" by the way <the way>
      Then its agent has <what it has> "now the docs"

      Examples:
        | in this state         | the way   | what it has                                              |
        | waiting at its prompt | wake      | begun a turn with                                        |
        | in a turn             | wake      | been given, after that turn,                             |
        | in a turn             | steer     | been given, at its next step,                            |
        | in a turn             | urgent    | been given, at once, ending that turn at its next point, |
        | in a turn             | interrupt | been given, at once, with that turn cut,                 |

    Scenario: A steer comes while the word that the message before was given is still on its way
      # new: the turn has begun, so the steer need not wait for that word.
      Given Alice's own worker "amber-quiet-heron" has been given "check the tests", and the word of it is held on its way
      And its agent is held in a turn on "check the tests"
      When "brisk-copper-moth" sends it "now the docs" by the way steer
      Then its agent has been given "now the docs" in that turn, before that word is let go

  @RUN-TERMINAL-005 @pending
  Rule: While an agent runs, ctxloom writes nothing about its own connection to the person's terminal; it goes into a log beside the run's record, and after the end she is told in one plain sentence only what concerns her.

    A line would be written over the program's screen, and she could do nothing
    about it: the agent works on without the daemon (RUN-PLACE-001).

    Scenario Outline: The daemon goes away while the agent runs, and comes back
      # new: from the owner's answer. A worker at a terminal, and a one-off request.
      Given <what Alice has started>, and its agent is at work
      When the daemon is killed, and is back after 2 minutes
      Then ctxloom has written nothing to her terminal meanwhile
      And the log beside the record of that run says that the daemon could not be reached
      When everything has been told to the daemon, and the agent ends
      Then her terminal says nothing of the connection

      Examples:
        | what Alice has started        |
        | Alice's own worker            |
        | a one-off request on the host |

    Scenario: The record could not be delivered
      # new: the one thing of these that concerns her. A request has no next run that could deliver it later.
      Given Alice has made a one-off request, and its agent is at work
      When the daemon is killed, and none can start
      And the agent has given its answer and ended
      Then her terminal says once, after the end and apart from the answer, that the record of this run was not told to the daemon

  @RUN-TERMINAL-006 @pending
  Rule: A wake for an agent that is in a turn at a terminal waits in ctxloom until that turn is over, and shows as waiting until then.

    What is still in ctxloom's hands is not lost with the program. If ctxloom
    misses the end of a turn, the wake waits longer; that is accepted.

    Scenario Outline: The turn ends, or the program does
      # new: from the owner's answer. Both ways in which the wait ends.
      Given the agent of Alice's own worker "amber-quiet-heron" is held in a turn on "check the tests"
      When "amber-quiet-heron" is sent the wake "now the docs"
      Then its program has not been given "now the docs"
      And "ctxloom worker show amber-quiet-heron" shows "now the docs" as waiting
      When <what ends the wait>
      Then <which agent> has received "now the docs" once

      Examples:
        | what ends the wait                                           | which agent               |
        | its agent is let go and ends its turn                        | the same agent            |
        | its program is killed, and Alice resumes "amber-quiet-heron" | the agent of the next run |

    Scenario Outline: ctxloom does not hear that the turn has ended
      # new: the accepted cost, and what ends it.
      Given the agent of Alice's own worker "amber-quiet-heron" has ended a turn, and the word of that end was lost
      And the wake "now the docs" waits for it
      When <what is heard next>
      Then its agent has received "now the docs" once

      Examples:
        | what is heard next                                  |
        | its program says that it is idle                    |
        | Alice types "go on", and the turn on that has ended |

  @RUN-TERMINAL-007 @pending
  Rule: When Alice breaks a turn off on her program's screen, that turn is over, and the next message that waits is given.

    She ends the turn and not the work that waits. What the turn had taken is
    not given again.

    @probe @every-agent
    Scenario: She breaks off a turn while a wake waits
      # new: a program may not report such an end as it reports others.
      Given the agent of Alice's own worker "amber-quiet-heron" is in a turn on "check the tests"
      And the wake "now the docs" waits for it
      When Alice breaks the turn off with the key that her program has for it
      Then its agent has received "now the docs" once, in a new turn
      And it was not given "check the tests" again

  @RUN-FEED-012 @pending
  Rule: An agent whose last turn was over when its run was lost is not told to go on; it takes its next message at once.

    An agent that is told to go on with nothing says nothing, and whoever
    waited for it would wait for ever. Going on with a turn that was cut is
    WORKER-LOST's.

    @every-agent
    Scenario: The runner is killed after the answer, before that is recorded
      # new: the record says that a turn runs, and the conversation says that it is over.
      Given a child "brisk-copper-moth" whose agent has answered "check the tests"
      And its runner was killed outright before it had recorded that answer
      And the wake "now the docs" waits for it
      When the next run of "brisk-copper-moth" has started
      Then its agent received "now the docs" once, and has answered it
      And it was not given "check the tests" again

  @RUN-FEED-013 @pending
  Rule: A message that an agent has and does not take up holds up no other message, and is not given again in the same conversation.

    Why a program leaves a message lying is its own affair. The agent has it
    in its conversation and sees it with the next one.

    Scenario Outline: One message lies, and the next one comes
      # new: one row for each way in which a message is left lying.
      Given <a message lies>
      When "<name>" is sent the wake "now the docs"
      Then its agent received "now the docs" once, and has answered it
      And "check the tests" was given to it 1 time in all

      Examples:
        | a message lies                                                                                                                                      | name              |
        | a child "brisk-copper-moth" whose runner was killed in a turn on "check the tests", and whose program does not go on with that turn in the next run | brisk-copper-moth |
        | Alice's own worker "amber-quiet-heron", whose agent was given the steer "check the tests" in a turn, and whose program never said that it took it   | amber-quiet-heron |
        | Alice's own worker "amber-quiet-heron", whose agent was given "check the tests", which a hook of Alice's own did not let through                    | amber-quiet-heron |

  @RUN-FEED-014 @pending
  Rule: When a turn ends, only the messages that it had taken count as answered; one that the agent was given and has not read is still owed.

    Otherwise a crash just after that turn would lose it. What happens to the
    messages of a turn that was cut is RUN-FEED-002's and WORKER-LOST's.

    Scenario: Alice presses Enter at the moment at which a message is handed over
      # new: her turn began without the message, and its end must not cross it off.
      Given Alice's own worker "amber-quiet-heron" whose agent waits at its prompt
      And the wake "now the docs" was handed over just as Alice sent "check the tests", and waits in the program
      When the turn on "check the tests" has ended, and the program is killed before it takes up "now the docs"
      And Alice resumes "amber-quiet-heron"
      Then the agent of the next run received "now the docs" once
      And it was not given "check the tests"

    Scenario: A steer comes too late for the turn
      # new: the other side: what the first turn answered is not held back by the second.
      Given a child "brisk-copper-moth" whose agent has answered "check the tests"
      And the steer "now the docs" came too late for that turn, and its agent is held in a new turn on it
      When the runner of "brisk-copper-moth" is killed outright
      Then "check the tests" counts as answered, and "now the docs" does not
      And the agent of the next run goes on with the turn on "now the docs", and was given no message

  @RUN-FEED-015 @pending
  Rule: After a turn that failed, an agent that is still there is given the next message that waits; after a usage limit it is not, until a turn has ended again.

    A failed turn says nothing about the next one. A limit does. A program
    that waits out its limit does so within the turn (RUN-LIMIT-001).

    Scenario Outline: The turn fails while a message waits
      # new: from the owner's answer. A child, and a worker at a terminal.
      Given <worker> whose agent is held in a turn on "check the tests"
      And the wake "now the docs" waits for it
      When that turn fails with an error of the provider, and its agent is still there
      Then its agent has received "now the docs" once
      And its agent has been started 1 time

      Examples:
        | worker                                 |
        | a child "brisk-copper-moth"            |
        | Alice's own worker "amber-quiet-heron" |

    Scenario: A usage limit at Alice's terminal
      # new: the other side; there the program is left to itself (RUN-LIMIT-004).
      Given Alice's own worker "amber-quiet-heron" whose agent is held in a turn on "check the tests"
      And the wake "now the docs" waits for it
      When that turn ends at a usage limit
      Then its agent has not been given "now the docs"
      When the limit has lifted, and its agent has ended another turn
      Then its agent has received "now the docs" once

  @RUN-FEED-016 @pending
  Rule: With its next prompt an agent is told, once, which guidance of its role was changed, added or taken out, and that the earlier text of it no longer holds; what cannot be read counts as unchanged.

    An agent that has two texts of one rule may follow the old one. It is told
    quietly: no turn begins for it, and Alice is told nothing. That only what
    changed is given is RUN-FEED-011's. What a compaction takes is
    RUN-FEED-006's and RUN-FEED-017's.

    Scenario Outline: The library changes while the agent is idle
      # new: from the owner's answer. One row for each kind of change, and one for what is no change. Two prompts show that it is told once.
      Given a child "brisk-copper-moth" that was launched with the guidance "naming" and "errors", and is idle
      When <the library changes>
      Then no turn of its agent begins
      When "brisk-copper-moth" is sent the wake "one", and after that turn the wake "two"
      Then with "one" its agent was told <what it is told>
      And with "two" it was told nothing of its guidance

      Examples:
        | the library changes                                  | what it is told                                                      |
        | "naming" gets another text                           | that every earlier text of "naming" no longer holds, and the new one |
        | "naming" gets another text, and then its first again | nothing of its guidance                                              |
        | "tests" is added to the role                         | that "tests" is new and holds from now on, and its text              |
        | "errors" is taken out of the role                    | that "errors" no longer holds and that nothing replaces it           |
        | the bundle of "errors" can no longer be read         | nothing of its guidance                                              |

    Scenario: A change is taken back after the agent was told of it
      # new: the first text is due again, though the agent had it once.
      Given a child "brisk-copper-moth" that was launched with the guidance "naming", and was told of another text of it
      When "naming" gets its first text again
      And "brisk-copper-moth" is sent the wake "one"
      Then with "one" its agent was told that every earlier text of "naming" no longer holds, and the first text

    Scenario: The runner is killed before the agent has been told
      # new: it is on record by then (RUN-LIFE-001), and the conversation does not hold it.
      Given a child "brisk-copper-moth" whose guidance "naming" has changed
      And its runner will be killed outright after it has recorded the new text of "naming", before its agent has it
      When "brisk-copper-moth" is sent the wake "one"
      And the runner of "brisk-copper-moth" has been killed at that moment
      Then the agent of the next run is told the new text of "naming" once

  @RUN-FEED-017 @pending
  Rule: What a compaction took of an agent's guidance in the middle of a turn is given to it again after its next tool call; any other change waits for the next prompt.

    The text of the start survives a compaction and a later correction does
    not, so the old rule would hold again until the turn ends.

    Scenario: A compaction in a long turn
      # new: from the owner's answer. The second change shows that only what was taken comes back early.
      Given a child "brisk-copper-moth" that was launched with the guidance "naming" and "errors", and was told of a new text of "naming"
      And its agent is held in a turn, and "errors" has changed since that turn began
      When its agent compacts its conversation, which removes the new text of "naming"
      And its agent makes 2 more tool calls in that turn
      Then it was told the new text of "naming" once, after the first of them, and nothing of "errors"
      When that turn has ended, and "brisk-copper-moth" is sent the wake "one"
      Then with "one" its agent was told the new text of "errors", and nothing of "naming"

  @RUN-FEED-018 @pending
  Rule: A changed text that is too long for one answer comes in parts, one with each prompt, and the earlier text holds until the last part has come.

    Half a rule is none. The program says how long an answer may be.

    Scenario: A text in three parts
      # new: from the trial with the real program.
      Given a child "brisk-copper-moth" that was launched with the guidance "naming"
      And "naming" gets a text that needs 3 answers of its program
      When "brisk-copper-moth" is sent the wakes "one", "two" and "three", each after the turn before it
      Then with "one" and "two" its agent was given a part each, and told that the earlier text of "naming" still holds
      And with "three" it was given the last part, and told that the new text holds and the earlier one no longer

    Scenario: The text changes again between two parts
      # new: parts of two texts must not be mixed.
      Given a child "brisk-copper-moth" that has been given the first of 3 parts of a new text of "naming"
      When "naming" gets another text, which fits into one answer
      And "brisk-copper-moth" is sent the wake "two"
      Then with "two" its agent was told that every earlier text of "naming" no longer holds, and the last text

  @RUN-FEED-019 @pending
  Rule: After a clear that Alice types, the first prompt of the new conversation brings the guidance that has changed since her agent was started, and no message waits for it.

    The program goes on with the guidance that it was started with. That the new
    conversation begins empty is RUN-FEED-009's.

    Scenario Outline: The first prompt after the clear
      # new: a prompt of Alice's and a message, and the daemon is not needed for either.
      Given Alice's own worker "amber-quiet-heron" whose guidance "naming" has changed since its agent was started
      And its agent was told of that before the clear
      When Alice types her program's own clear in her terminal, and the daemon cannot be reached
      And <the first prompt>
      Then with it the agent was told the new text of "naming" once

      Examples:
        | the first prompt                                                        |
        | Alice types "go on"                                                     |
        | the wake "now the docs", which had reached the program before the clear |

  @RUN-ASK-008 @pending
  Rule: Time in which the computer sleeps does not count towards the time that an ask waits for an answer.

    Nobody could answer meanwhile. What happens when the time is over is
    RUN-ASK-002's.

    Scenario Outline: The computer sleeps while an ask waits
      # new: from the owner's answer. The time is set to a value that ctxloom does not use itself.
      Given an ask waits <wait> for an answer
      And a child "brisk-copper-moth" whose agent has asked for a permission
      When 1 minute passes, and the computer then sleeps for 8 hours
      Then the inbox still shows the ask as open when the computer wakes, and Alice can answer it
      When it has waited <wait> in all, without the sleep, and nobody has answered
      Then it is declined

      Examples:
        | wait      |
        | 3 minutes |

  @RUN-STORE-001 @pending
  Rule: Each run has a record of its own, and only removing its worker removes it.

    A worker that was resumed or cleared has many runs, and each is kept as it
    was. The record of a one-off request goes by age.

    Scenario: A worker with two runs
      # new: from how it is built.
      Given Alice's own worker "amber-quiet-heron" has had two runs
      Then each run has a record of its own
      When Alice closes "amber-quiet-heron"
      Then both records are still there
      When Alice removes the closed worker "amber-quiet-heron"
      Then both are gone
