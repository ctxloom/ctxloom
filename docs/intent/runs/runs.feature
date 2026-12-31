@runs
Feature: Runs: the agent at a person's terminal, and what a run leaves behind

  A run is one life of an agent. These rules say how a person's own worker is
  used at her terminal: what she may do while the program starts, what a signal
  means, what the command says while the agent runs and when it ends, and how a
  message reaches an agent that waits at its prompt. They say, too, that each run has a record of
  its own, and what time counts while an ask waits.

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
