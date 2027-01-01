# world: base
# NOT ported: nothing; written from the rules that the owner approved on 2026-12-25.

Feature: Runs: what an agent is given while it lives, and what is kept of it

  A run is one life of an agent within a conversation. ctxloom starts the
  agent, gives it its guidance and its messages, stops it, and records all of
  it. Alice is the person. "amber-quiet-heron" is her own worker, which she
  types into in a terminal; "brisk-copper-moth" and "quiet-silver-fern" are
  children, which an orchestrator started.

  The agents are stand-ins, except in a scenario tagged @probe. An agent that
  is "held" stays where the scenario says until the scenario lets it go; one
  that is not held ends each turn by itself. A runner or a daemon "will be
  killed" at a named moment, and not before. Time passes on ctxloom's clock,
  which the scenario moves; nobody waits.

  A scenario that depends on one of ctxloom's settings sets it, and takes the
  value from its examples. "Just before" a time is one second short of it. What
  ctxloom uses unless changed is stated once, under SET-TIMES.

  A part that comes in several kinds is named as the part: "a child", "a
  container". The suite is run once with each agent program and each
  container runtime that ctxloom has an adapter for. Two tags select what
  belongs to such a run: every-agent and every-container-runtime. The rest is
  run once. Where kinds differ, the
  scenario names the ability, such as "whose agent waits out a usage limit by
  itself".

  Background:
    Given an initialized ctxloom project

  # ---- Where it lives ----

  @RUN-PLACE-001
  Rule: When the daemon crashes, is replaced by a version that speaks the same protocol, or cannot be reached, agents keep working.

    One crash or one upgrade must not cost every agent its turn. What the
    daemon learns of that time afterwards is RUN-PLACE-002's; a version that
    does not speak the protocol is RUN-PLACE-005's.

    Scenario Outline: A turn goes on without its daemon, and the next message reaches the same agent
      # new: each way of losing the daemon, for both kinds of worker, whose runners are started differently.
      Given <worker> whose agent is held in a turn on "check the tests"
      When <the daemon goes>
      And its agent is let go, writes "the tests pass" and ends its turn
      And a daemon that speaks the same protocol can be reached again
      And I run 'ctxloom worker send <name> wake "now the docs"'
      Then the command succeeds
      And the agent of "<name>" received "check the tests" and "now the docs", each exactly once
      And the agent of "<name>" has been started 1 time

      Examples:
        | worker                                 | name              | the daemon goes                                                         |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | the daemon is frozen, so that nothing can reach it                      |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | the daemon is replaced by a newer version that speaks the same protocol |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | the daemon is killed outright, and none can start                       |

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | worker                                 | name              | the daemon goes                                                         |
        | a child "brisk-copper-moth"            | brisk-copper-moth | the daemon is frozen, so that nothing can reach it                      |
        | a child "brisk-copper-moth"            | brisk-copper-moth | the daemon is replaced by a newer version that speaks the same protocol |
        | a child "brisk-copper-moth"            | brisk-copper-moth | the daemon is killed outright, and none can start                       |

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A runner that was silent for a long time, as when a computer sleeps, is not taken for lost
      # new: silence is no loss; a daemon that judged by silence would end this run.
      Given a child "brisk-copper-moth" whose agent is held in a turn on "check the tests"
      When the runner of "brisk-copper-moth" and its agent are frozen
      And 30 days pass on ctxloom's clock
      And the runner of "brisk-copper-moth" and its agent are let go
      And its agent writes "the tests pass" and ends its turn
      Then the agent of "brisk-copper-moth" has been started 1 time
      And the run of "brisk-copper-moth" has not ended

  @RUN-PLACE-005
  Rule: When a new daemon does not speak a runner's protocol version, that run is ended and its worker is started again.

    Two versions that cannot talk must not guess at each other. What a child
    in the middle of a turn is given again is WORKER-LOST's.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A child whose runner the new daemon cannot speak to goes on in a new run
      # new: the incompatible upgrade, for a child.
      Given a child "brisk-copper-moth" that has answered "check the tests" and is idle
      When the daemon is replaced by a version that does not speak the protocol of the child's runner
      Then the run of "brisk-copper-moth" is shown ended, because of an upgrade
      And its agent has exited
      When I run 'ctxloom worker send brisk-copper-moth wake "now the docs"'
      Then the agent of a new run in the same conversation received "now the docs" exactly once

    Scenario Outline: A turn that is running at an incompatible upgrade may finish first
      # new: from the owner's answer. Both kinds of worker; the run ends with the turn, neither before nor much later.
      Given a turn has <time> to finish at an incompatible upgrade
      And <worker> whose agent is held in a turn on "check the tests"
      When the daemon is replaced by a version that does not speak the protocol of the worker's runner
      And it is just before <time> after that
      Then the turn on "check the tests" goes on
      When its agent is let go, writes "the tests pass" and ends its turn
      Then its agent has exited, and the run of "<name>" is shown ended, because of an upgrade
      And "check the tests" is not given again when the worker goes on

      # pending: the setting upgrade.turn-wait is out until upgrades are built (Not now): a daemon of an incompatible version ends such a run, and the worker rests.
      @pending
      Examples:
        | worker                                 | name              | time       |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | 45 seconds |

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | worker                                 | name              | time       |
        | a child "brisk-copper-moth"            | brisk-copper-moth | 10 minutes |

    # pending: an incompatible upgrade is out until upgrades are built (Not now): a daemon of an incompatible version ends such a run, and the worker rests.
    @pending
    Scenario: Alice's own worker is ended, and she is told how to resume it
      # new: nothing can start an agent on her terminal for her, so she is told instead.
      Given Alice's own worker "amber-quiet-heron" that has answered "check the tests" and is idle
      When the daemon is replaced by a version that does not speak the protocol of the worker's runner
      Then its agent has exited, and no other agent of "amber-quiet-heron" was started
      And her terminal says that the worker was ended because of an upgrade
      And her terminal says "ctxloom worker resume amber-quiet-heron"
      When Alice runs "ctxloom worker resume amber-quiet-heron" in that terminal
      Then the agent of "amber-quiet-heron" goes on in the same conversation

  @RUN-PLACE-002
  Rule: Everything a run recorded reaches the daemon, also after the daemon was away or the runner was lost, and stays readable.

    The record is what Alice reads the next morning. When it arrives is not
    said here; following it live is RUN-WATCH-001's.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: Two turns that ended while no daemon served are read afterwards, also once the worker is closed
      # new: what was recorded without a daemon arrives, whole and in order, and outlives the worker.
      Given a child "brisk-copper-moth" whose agent is held in a turn on "check the tests"
      And the message "now the docs" waits for "brisk-copper-moth"
      When the daemon is killed outright, and none can start
      And its agent is let go, answers "check the tests" with "the tests pass", and then "now the docs" with "the docs are done"
      And a ctxloom daemon starts serving for this home
      And I run "ctxloom worker transcript show brisk-copper-moth"
      Then the output holds "the tests pass" and then "the docs are done", each once
      When I run "ctxloom worker close brisk-copper-moth"
      And I run "ctxloom worker transcript show brisk-copper-moth"
      Then the output holds "the tests pass" and then "the docs are done", each once

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: The text of a turn that was cut off by the loss of its runner is read afterwards
      # new: the text never reached a daemon and its runner is gone, so only the kept record can supply it.
      Given a child "brisk-copper-moth" whose agent is held in a turn on "check the tests"
      When the daemon is killed outright, and none can start
      And its agent writes "two of the tests" and stays held in its turn
      And the runner of "brisk-copper-moth" is killed outright just after it recorded "two of the tests"
      And a ctxloom daemon starts serving for this home
      And I run "ctxloom worker transcript show brisk-copper-moth"
      Then the output holds "two of the tests" once, in a turn shown as cut off

    Scenario: What Alice's worker did before it ended is read, though no daemon served and no runner is left
      # new: her runner exits with her agent, and nothing starts her worker again to send what is left.
      Given Alice's own worker "amber-quiet-heron" whose agent is held in a turn on "check the tests"
      When the daemon is killed outright, and none can start
      And its agent is let go, writes "the tests pass", ends its turn and exits
      And a ctxloom daemon starts serving for this home
      And I run "ctxloom worker transcript show amber-quiet-heron"
      Then the output holds "the tests pass" once
      And the run of "amber-quiet-heron" is shown ended, because its agent exited

  @RUN-PLACE-003
  Rule: An agent in a container cannot read or write a run's record.

    The record is how Alice learns what an agent did, so a contained agent
    must not be able to change it. An agent on the host runs as Alice and is
    not covered, nor is one that she started with the flag that shows it
    ctxloom's own directory, for developing ctxloom.

    @pending
    @probe @every-container-runtime
    Scenario Outline: A contained agent finds no run's record, and cannot change one
      # new: only a real container proves this; the agent in it is a stand-in that tries what it is told to.
      Given a child "brisk-copper-moth" whose agent runs in a container
      And <the other> has recorded a turn that says "the tests pass"
      When the agent in the container looks through all it can reach for the record of "<name>"
      Then it finds no file of that record
      When the agent in the container writes to the place where the host keeps that record
      And I run "ctxloom worker transcript show <name>"
      Then the output holds "the tests pass" once, and nothing that the agent in the container wrote there

      Examples:
        | the other                            | name              |
        | the child "brisk-copper-moth" itself | brisk-copper-moth |
        | another child "quiet-silver-fern"    | quiet-silver-fern |

  @RUN-PLACE-004
  Rule: Through what it is given to report with, an agent can stop no run but those of its own children, and can answer no ask.

    An agent that could answer its own ask would need nobody's yes. An agent
    on the host can still run ctxloom's commands as Alice; that is a matter
    of where it runs, not of this rule.

    Scenario Outline: What an agent holds to report with is refused for anything else
      # new: the agent has one key, for its hooks, its asks and ctxloom's tools.
      Given a child "brisk-copper-moth" whose agent waits for an answer to its ask
      And another child "quiet-silver-fern" whose agent waits for an answer to its ask
      When the agent of "brisk-copper-moth" uses its key to <act>
      Then it is refused
      And the runs of "brisk-copper-moth" and "quiet-silver-fern" go on, and both asks still wait

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | act                                   |
        | stop its own run                      |
        | answer its own ask                    |
        | stop the run of "quiet-silver-fern"   |
        | answer the ask of "quiet-silver-fern" |

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: An orchestrator stops its own child
      # new: the other side of the rule: at night somebody has to end a child that went wrong.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" whose agent is held in a turn on "check the tests"
      When the agent of "amber-quiet-heron" stops "brisk-copper-moth" with ctxloom's tool
      Then the agent of "brisk-copper-moth" has exited
      And the run of "brisk-copper-moth" is shown ended, because it was stopped

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A tool that an agent uses acts in the name of its own worker
      # new: its runner says who is calling, whatever the call itself says.
      Given a child "brisk-copper-moth" and another child "quiet-silver-fern"
      When the agent of "brisk-copper-moth" sends their orchestrator a message that claims to come from "quiet-silver-fern"
      Then no message from "quiet-silver-fern" reaches their orchestrator

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: An agent is not given the key with which its runner speaks to the daemon
      # new: that key opens every worker. An agent on the host can still find it by searching, which this rule does not cover.
      When a child "brisk-copper-moth" is launched
      Then neither the environment, the arguments nor the files that its agent was given hold that key

    @pending
    Scenario: The calls that an agent can make to its runner are these and no others
      # new: a call added later that stops a run or answers an ask fails here first.
      # This scenario speaks of ctxloom's internals, the calls of its runner's service, and not of
      # something a person observes. It is kept on purpose; it may need review or revision when
      # that service changes.
      When the calls that a runner offers to its agent are listed
      Then each of them does one of these, and each of these is offered:
        | report what the agent did or was given |
        | ask for a permission                   |
        | use one of ctxloom's tools             |

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: An agent that reports its own exit while it works ends nothing
      # new: a stop by way of a false report.
      Given a child "brisk-copper-moth" whose agent is held in a turn on "check the tests"
      When a hook of "brisk-copper-moth" reports that its agent has exited
      Then the run of "brisk-copper-moth" has not ended
      And its agent is still in its turn

  @RUN-PLACE-006
  Rule: A container is made for one run and ends with it.

    What an agent left behind in its container must not reach the next run
    unseen. Its work is in the project, which stays, and so do the program's
    own conversation files, without which no conversation could go on.

    @pending
    @probe @every-container-runtime
    Scenario: The next run of a worker has a container of its own
      # new: from the design. A file outside the project shows whether the old container was used again.
      Given a child "brisk-copper-moth" whose agent runs in a container
      And its agent has written one file in its project and one file outside of it
      When I run "ctxloom worker stop brisk-copper-moth"
      Then the container of that run is gone
      When Alice resumes "brisk-copper-moth"
      Then its agent finds the file in the project, and not the other

  # ---- Its life ----

  @RUN-LIFE-001
  Rule: Whatever ctxloom gives an agent is recorded before it is given.

    After a crash the record must say what the agent may have seen. So there
    may be a thing recorded that was never given, and never the reverse. How
    often a thing is given is RUN-FEED-001's.

    @pending
    Scenario Outline: What an agent has just been given is on record, though its runner had no moment to add it
      # new: the runner dies at the very hand-over, so a record written afterwards would be missing.
      Given a child "brisk-copper-moth" whose runner will be killed outright at the moment its agent receives <what>
      When <it is given>
      And the runner of "brisk-copper-moth" has been killed at that moment
      Then the record of that run says that its agent was given <what>

      Examples:
        | what                                   | it is given                                                 |
        | the guidance it is launched with       | "brisk-copper-moth" is started                              |
        | the message "check the tests"          | "brisk-copper-moth" is sent the wake "check the tests"      |
        | the guidance that a compaction removed | its agent compacts its conversation, which removes guidance |
        | the answer to a hook                   | a hook of its agent calls for an answer                     |

    @pending
    Scenario: What an agent was to be launched with is on record though it never started
      # new: the start that fails is when Alice most needs to see it.
      Given the program that a child runs cannot be found
      When a child "brisk-copper-moth" is launched with the guidance "be kind"
      Then the run of "brisk-copper-moth" is shown ended, because its agent could not start
      And the record of that run says that its agent was to be given "be kind"

    @pending
    Scenario: A hook that repeats its call gets the same answer, and is on record once
      # new: a repeated call must not read as a second thing given.
      Given a child "brisk-copper-moth" that is open and idle
      And the connection of its next hook will be lost after the call is recorded, before it is answered
      When that hook makes its call, and repeats it
      Then the hook gets the answer that is on record for that call
      And the call and its answer are on record once

  @RUN-LIFE-002
  Rule: A run ends once and for good, and its end says how.

    Everything that follows an end depends on how it ended. What does follow
    is told by the rules about workers.

    Scenario Outline: The end of a run says how it came about
      # new: each kind of end, a signal being a failure unless a stop was asked for.
      Given a child "brisk-copper-moth" whose agent is held in a turn on "check the tests"
      When <the end>
      Then the run that was given "check the tests" is shown ended once, <how>

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | the end                                       | how                                       |
        | its agent exits with code 0                   | because its agent exited with code 0      |
        | its agent exits with code 3                   | because its agent exited with code 3      |
        | its agent is killed by the signal SIGKILL     | as a failure, its agent killed by SIGKILL |
        | I run "ctxloom worker stop brisk-copper-moth" | because it was stopped                    |

    Scenario Outline: When a stop and an exit cross, what was recorded first stands
      # new: both orders, so that neither can be the fixed answer.
      Given a child "brisk-copper-moth" whose agent is held in a turn on "check the tests"
      And <first>
      When <second>
      Then the run that was given "check the tests" is shown ended once, <how>

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | first                                                                                       | second                                                    | how                                  |
        | its agent has exited with code 0, which its runner has recorded and is held from telling    | Alice stops "brisk-copper-moth", and its runner is let go | because its agent exited with code 0 |
        | Alice has stopped "brisk-copper-moth", which its runner has recorded and is held from doing | its agent exits with code 0, and its runner is let go     | because it was stopped               |

    @pending
    Scenario: Nothing that comes after an end changes it
      # new: "for good" against a late report and against the worker going on.
      Given a child "brisk-copper-moth" whose agent exited with code 3 in a turn on "check the tests"
      When a hook of that run reports that a turn has begun
      And "brisk-copper-moth" goes on in a new run
      Then the run that was given "check the tests" is shown ended once, because its agent exited with code 3
      And the new run of "brisk-copper-moth" has not ended

  @RUN-LIFE-004
  Rule: When the terminal of a worker that a person types into is gone, its agent is stopped.

    Nobody could see that agent or type to it any more. The worker stays, and
    can be resumed. A child has no terminal and is not covered.

    Scenario Outline: Closing the terminal ends the agent and what it started
      # new: the agent does not react to the terminal's end, so ctxloom has to stop it.
      Given Alice's own worker "amber-quiet-heron" whose agent runs <where> and is held in a turn on "check the tests"
      And its agent has started a command that is still running
      And its agent and that command ignore that their terminal is closed
      When Alice's terminal is closed
      Then the agent of "amber-quiet-heron" and that command have exited
      And the run of "amber-quiet-heron" is shown ended

      Examples:
        | where       |
        | on the host |

      @probe @every-container-runtime
      @pending
      Examples: a real container, which does not end by itself with the terminal
        | where          |
        | in a container |

  @RUN-LIFE-005
  Rule: A worker never has two running agents, busy or idle.

    Two agents for one worker would undo each other's work and both answer its
    messages. Which messages the next agent gets is told by WORKER-LOST and
    RUN-FEED-003.

    Scenario Outline: An agent whose runner is lost has exited before the next agent starts
      # new: the old agent does not end by itself, and neither does the command it started.
      Given <worker> whose agent runs <where> and is <state>
      And its agent has started a command that is still running
      And its agent and that command go on though their runner is lost
      When the runner of "<name>" is killed outright
      And <the worker goes on>
      Then a new agent of "<name>" was started
      And the old agent and that command had exited before the new agent was started

      Examples:
        | worker                                 | name              | where       | state                               | the worker goes on                                                      |
        | a child "brisk-copper-moth"            | brisk-copper-moth | on the host | held in a turn on "check the tests" | the daemon has noticed the loss, and the wait before a new start passes |
        | a child "brisk-copper-moth"            | brisk-copper-moth | on the host | idle                                | "brisk-copper-moth" is sent the wake "now the docs"                     |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | on the host | held in a turn on "check the tests" | Alice resumes "amber-quiet-heron"                                       |

      @pending
      Examples: a real container, which outlives the process that started it
        | worker                      | name              | where          | state                               | the worker goes on                                                      |
        | a child "brisk-copper-moth" | brisk-copper-moth | in a container | held in a turn on "check the tests" | the daemon has noticed the loss, and the wait before a new start passes |

    @pending
    Scenario: An old agent that has exited meanwhile holds nothing up
      # new: its exit is seen though its runner was gone when it happened.
      Given a child "brisk-copper-moth" whose runner is killed outright in a turn, while no daemon serves
      And its agent then exits by itself
      When a ctxloom daemon starts serving for this home
      Then a new agent of "brisk-copper-moth" was started
      And no process was asked to end

    Scenario Outline: An old agent that ctxloom cannot end is waited for, and Alice is told where it runs
      # new: silent for so long, it is still running; only its exit counts, not its log.
      Given <worker> whose runner was killed outright in a turn on "check the tests"
      And its old agent runs where ctxloom cannot end it, and has written nothing for 3 hours
      When <the worker would go on>
      Then no new agent of "<name>" was started
      And Alice is told that the old agent of "<name>" is still running, and where
      When the old agent exits
      And <then>
      Then a new agent of "<name>" was started

      Examples:
        | worker                                 | name              | the worker would go on            | then                              |
        | a child "brisk-copper-moth"            | brisk-copper-moth | the daemon has noticed the loss   | the daemon has noticed the exit   |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | Alice resumes "amber-quiet-heron" | Alice resumes "amber-quiet-heron" |

    @pending
    Scenario: Two resumes at once start one agent
      # new: both find the worker free; a check made apart from the start would let both through.
      Given Alice's own worker "amber-quiet-heron" that has no running agent
      And two terminals that resume "amber-quiet-heron" are both held just before their agent is started
      When both are let go
      Then one agent of "amber-quiet-heron" was started
      And the other terminal is told that "amber-quiet-heron" has a running agent

  @RUN-LIFE-006
  Rule: An agent runs where its role says, on the host or in a container, and the run's record says where it ran.

    The container is what protects Alice from her own agents, so it is never
    given up in silence. What the container lets through is not said here.

    @pending
    Scenario Outline: The role's place holds for every kind of worker, and in every run of it
      # new: the record is compared with where the agent really ran, not with the role.
      Given a role "reviewer" that says that its agent runs <where>
      When <a run is started>
      Then the agent of that run ran <where>
      And the record of that run says that it ran <where>

      Examples:
        | where          | a run is started                                                                               |
        | on the host    | an orchestrator launches a child in the role "reviewer"                                        |
        | in a container | an orchestrator launches a child in the role "reviewer"                                        |
        | on the host    | Alice starts a worker of her own in the role "reviewer"                                        |
        | in a container | Alice starts a worker of her own in the role "reviewer"                                        |
        | in a container | Alice resumes a worker of her own in the role "reviewer"                                       |
        | in a container | a child in the role "reviewer" is started again after its runner was killed outright in a turn |

    Scenario Outline: A role that does not say where its agent runs is refused
      # new: neither place is taken by accident, and the message is enough to correct the role.
      Given a role "reviewer" that does not say where its agent runs
      When <a run is asked for>
      Then it is refused, saying that the role "reviewer" has to name the host or a container
      And no agent was started

      Examples:
        | a run is asked for                                      |
        | Alice starts a worker of her own in the role "reviewer" |

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | a run is asked for                                      |
        | an orchestrator launches a child in the role "reviewer" |

    @pending
    Scenario Outline: A role that says container is refused when no container can be had
      # new: the host is never the way out.
      Given a role "reviewer" that says that its agent runs in a container
      And no container runtime is installed
      When <a run is asked for>
      Then it is refused, saying that the role "reviewer" needs a container and none can be had
      And no agent was started

      Examples:
        | a run is asked for                                      |
        | an orchestrator launches a child in the role "reviewer" |
        | Alice starts a worker of her own in the role "reviewer" |

  # ---- Handing over ----

  @RUN-FEED-001
  Rule: A message reaches the agent of a worker exactly once, also when a crash falls into the hand-over.

    An agent that is told a thing twice may do it twice, and one that is not
    told waits for ever. After a crash the agent's own conversation says what
    it took. What happens when its program cannot say it, is WORKER-LOST's and
    RUN-FEED-003's.

    @every-agent
    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: The same words sent twice are two messages, and each arrives once
      # new: the ordinary delivery too; fewer than two is a loss, more is a repeat. Each program is given messages in its own way.
      Given an open, idle child "brisk-copper-moth"
      When I run 'ctxloom worker send brisk-copper-moth wake "check the tests" --id m1'
      And I run 'ctxloom worker send brisk-copper-moth wake "check the tests" --id m2'
      And I run 'ctxloom worker send brisk-copper-moth wake "now the docs" --id m3'
      Then the agent of "brisk-copper-moth" received "check the tests" 2 times, and "now the docs" once after them

    Scenario Outline: A send that is repeated because a connection was lost arrives once
      # new: the two connections a send crosses, each cut after the send was taken and before that was said.
      Given a child "brisk-copper-moth" that is open and idle
      And <the cut>
      When I run 'ctxloom worker send brisk-copper-moth wake "check the tests"'
      And the send has been made again over a new connection
      And I run 'ctxloom worker send brisk-copper-moth wake "now the docs"'
      Then the agent of "brisk-copper-moth" received "check the tests" once, and "now the docs" once after it

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | the cut                                                                                           |
        | the daemon will be killed outright after it has taken the next message, before it says so         |

      @pending
      Examples: the runner takes the message (no part of the runner reaches the moment: it lies in the answer to the daemon's command, inside angzarr's remote command)
        | the cut                                                                                           |
        | the daemon will be killed outright after the runner has taken the next message, before it says so |

    @every-agent
    Scenario Outline: When the runner is killed before its agent has a message, the next run is given it, as new
      # new: the two moments at which the record and the agent may differ; in both the agent does not know the message.
      Given a child "brisk-copper-moth" that is open and idle
      And its runner will be killed outright <moment> "check the tests"
      When I run 'ctxloom worker send brisk-copper-moth wake "check the tests"'
      And the runner of "brisk-copper-moth" has been killed at that moment
      Then the agent of that run received "check the tests" 0 times
      And the agent of the next run received "check the tests" once, not marked as a retry

      Examples:
        | moment                                                          |
        | before it has recorded the hand-over of                         |

      @pending
      Examples: the run that was killed shows its agent as given the message (not yet examined: the moment may be reached after the hand-over)
        | moment                                                          |
        | after it has recorded, and before it has made, the hand-over of |

    @pending
    @every-agent
    Scenario: When the runner is killed just after its agent has a message, the message is not given again
      # new: the other side of the same moment; the agent has it in its conversation and goes on with it.
      Given a child "brisk-copper-moth" that is open and idle
      And its runner will be killed outright just after its agent received "check the tests"
      When I run 'ctxloom worker send brisk-copper-moth wake "check the tests"'
      And the runner of "brisk-copper-moth" has been killed at that moment
      Then the agent of the next run goes on with the turn on "check the tests", and was given no message

    @every-agent
    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A worker that is resumed much later is not given again what it has answered
      # new: a program that reads its old conversation again must not be told it as news.
      Given a child "brisk-copper-moth" that answered "check the tests" and was then stopped
      When 30 days pass on ctxloom's clock
      And Alice resumes "brisk-copper-moth"
      And I run 'ctxloom worker send brisk-copper-moth wake "now the docs"'
      Then the agent of the new run received "now the docs" once, and nothing else

  @RUN-FEED-002
  Rule: A message that its agent did not take is offered again when the agent next takes a prompt, and otherwise goes to the worker's next run.

    A message belongs to the worker, not to the agent that happened to be
    there. What an agent took and had not answered at a crash is told by
    WORKER-LOST and RUN-FEED-003.

    Scenario Outline: What the last agent did not take, the next one is given once
      # new: each way in which an agent does not take a message.
      Given <worker> whose agent is held in a turn on "check the tests"
      When <not taken>
      And Alice resumes "<name>"
      Then the agent of the next run received "now the docs" exactly once
      And the agent of the run before it began no turn on "now the docs"

      Examples:
        | worker                                 | name              | not taken                                                                                      |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | "now the docs" is sent and waits, and then its agent exits by itself                           |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | its agent exits by itself, and then "now the docs" is sent                                     |

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | worker                                 | name              | not taken                                                                                      |
        | a child "brisk-copper-moth"            | brisk-copper-moth | "now the docs" is sent and waits, and then the child is stopped                                |
        | a child "brisk-copper-moth"            | brisk-copper-moth | the child is stopped, and then "now the docs" is sent by a worker that is not its orchestrator |

      @pending
      Examples:
        | worker                      | name              | not taken                                                                                                                                        |
        | a child "brisk-copper-moth" | brisk-copper-moth | its agent is let go and ends its turn, then refuses "now the docs", and then the child is stopped                                                |
        | a child "brisk-copper-moth" | brisk-copper-moth | its agent says that it holds "now the docs" for after its turn, exits by itself before that, and the child is stopped before it is started again |

    @pending
    Scenario: A message that the agent refuses is offered again when it next takes a prompt
      # new: when that is, or whether it comes, is the agent's own; ctxloom promises no moment. Here a turn's end is that moment.
      Given a child "brisk-copper-moth" whose agent refuses every message while it is held in a turn on "check the tests"
      When "brisk-copper-moth" is sent the steer "now the docs", which its agent refuses
      And its agent is let go, ends its turn and takes messages again
      Then its agent received "now the docs" exactly once, after that turn
      And the agent of "brisk-copper-moth" has been started 1 time

    Scenario Outline: A message whose turn was cut on purpose is not given again
      # new: who cut the turn had a reason; the message is still in the conversation.
      Given <worker> whose agent is held in a turn on "check the tests"
      When <the cut>
      And Alice resumes "<name>"
      Then the agent of the next run goes on in the same conversation, and was given no message
      And Alice's inbox does not show "check the tests" as perhaps lost

      Examples:
        | worker                                 | name              | the cut                                       |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | Alice's terminal is closed                    |

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | worker                                 | name              | the cut                                       |
        | a child "brisk-copper-moth"            | brisk-copper-moth | I run "ctxloom worker stop brisk-copper-moth" |

  @RUN-FEED-003
  Rule: After a crash, a worker that a person types into waits for that person; the run she starts is given what its conversation does not hold, once, with the id it had.

    Alice is there, so nothing starts without her. What the agent's conversation shows it took is not given again; what it shows nothing
    of, or cannot be read, is given (a program's adapter that says nothing is asked as one that cannot say: "can't say is deliver"). A
    repeat is known by its id. Nothing is "perhaps lost" for want of an answer.

    Scenario Outline: Nothing starts; when she resumes, the message is given again if the conversation cannot show that the agent took it
      # changed 28 December (owner: "can't say is deliver"): this was "the message is in her inbox as perhaps lost, and she decides"; the inbox and the
      # notice to the sender stay for a message whose fate is told late, but a crash no longer leaves one there.
      Given Alice's own worker "amber-quiet-heron" that has answered "read the plan"
      And its agent is held in a turn on "check the tests"
      And its conversation cannot be read
      When <the crash>
      Then no new agent of "amber-quiet-heron" was started
      And Alice's inbox does not show "check the tests" as perhaps lost
      When Alice resumes "amber-quiet-heron"
      Then the agent of the new run received "check the tests" 1 times
      And Alice's inbox does not show "check the tests" as perhaps lost

      Examples:
        | the crash                                            |
        | the runner of "amber-quiet-heron" is killed outright |
        | its agent is killed by the signal SIGKILL            |

    Scenario Outline: What the conversation shows the agent took is not given again
      # changed 28 December: the conversation holds the message (its tag is in the record), so the adapter says "presented" and nothing is given.
      Given Alice's own worker "amber-quiet-heron" that has answered "read the plan"
      And its agent is held in a turn on "check the tests"
      When <the crash>
      Then no new agent of "amber-quiet-heron" was started
      When Alice resumes "amber-quiet-heron"
      Then the agent of the new run received "check the tests" 0 times
      And Alice's inbox does not show "check the tests" as perhaps lost

      Examples:
        | the crash                                            |
        | the runner of "amber-quiet-heron" is killed outright |

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A message that an orchestrator sent is given again to the run she starts, once
      # changed 28 December: it was "the orchestrator is told that it may have been lost"; a message that is given again is not lost.
      Given an orchestrator "steady-lunar-pike"
      And Alice's own worker "amber-quiet-heron" whose agent is held in a turn on "check the tests", sent by "steady-lunar-pike"
      And its conversation cannot be read
      When the runner of "amber-quiet-heron" is killed outright
      And Alice resumes "amber-quiet-heron"
      Then the agent of the new run received "check the tests" 1 times

  @RUN-FEED-004
  Rule: Of the messages that wait, the more urgent goes first, then the oldest; none passes a clear that was sent before it.

    The way a message is sent says how urgent it is: interrupt, then urgent,
    then steer, then wake. What each way does to a turn that is running is
    not said here.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: Five waiting messages go in the order of their urgency, and within one way the oldest first
      # new: sent in the opposite order; two wakes show the order of age. The agent has every way of delivery.
      Given an open, idle child "brisk-copper-moth" whose agent has every way of delivery
      And its runner is held, so that nothing is handed over
      When "brisk-copper-moth" is sent the wake "one", the wake "two", the steer "three", the urgent "four" and the interrupt "five", in that order
      And its runner is let go
      Then its agent received "five", "four", "three", "one" and "two", in that order, each once

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: An interrupt does not pass the clear that was sent before it
      # new: what Alice says after a clear is meant for the new conversation.
      Given a child "brisk-copper-moth" that has answered "check the tests" and is idle
      And its runner is held, so that nothing is handed over
      When I run "ctxloom worker clear brisk-copper-moth"
      And I run 'ctxloom worker send brisk-copper-moth interrupt "now the docs"'
      And its runner is let go
      Then "now the docs" was received once, in the conversation that began after the clear
      And "now the docs" was not received in the conversation before it

  @RUN-FEED-005
  Rule: A way of delivery that an agent does not have becomes the nearest less urgent one.

    A sender need not know the agent, and a message never cuts more than was
    asked for. Which ways an agent has is told by its adapter.

    Scenario Outline: A message sent in a way that the agent does not have arrives in the next gentler way
      # new: one step down, and step by step all the way down to a wake, which every agent takes; never a cut, never a refusal.
      Given <worker> whose agent is held in a turn on "check the tests"
      When I run 'ctxloom worker send <name> <way> "now the docs"'
      Then the command succeeds
      When its agent is let go, finishes a command and then ends its turn
      Then its turn on "check the tests" was not cut
      And its agent received "now the docs" once, <when>

      Examples:
        | worker                                 | name              | way       | when                                  |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | interrupt | in a new turn after "check the tests" |

      @pending
      Examples:
        | worker                                                           | name              | way    | when                                 |
        | a child "quiet-silver-fern" whose agent has steer but not urgent | quiet-silver-fern | urgent | within the turn on "check the tests" |

  @RUN-FEED-006
  Rule: When a clear or a compaction removed guidance that the agent should have, it is given that guidance again, and nothing else.

    Guidance is what the role loads: rules and instructions. It is never the
    conversation, its messages or its results. What a program removes differs
    and is told by its adapter. A clear is pinned by RUN-FEED-009, whose next
    conversation has the guidance.

    Scenario Outline: After a compaction the agent is given what the compaction removed, once
      # new: nothing removed, a part removed, everything removed. An agent given too much or too little fails a row.
      Given a child "brisk-copper-moth" that was launched with the guidance "be kind" and given the guidance "be brief" by a hook
      And its agent has answered "check the tests" with "the tests pass"
      When its agent compacts its conversation, which removes <removed>
      And I run 'ctxloom worker send brisk-copper-moth wake "now the docs"'
      Then since the compaction its agent was given <given>, and the message "now the docs", each once, and nothing else

      Examples:
        | removed                               | given                                 |
        | no guidance                           | no guidance                           |
        | the guidance "be brief"               | the guidance "be brief"               |

      @pending
      Examples:
        | removed                               | given                                 |
        | the guidance "be kind" and "be brief" | the guidance "be kind" and "be brief" |

    @pending
    @probe @every-agent
    Scenario Outline: The real program still has its guidance after it dropped its conversation
      # new: what a real program keeps cannot be shown by a stand-in.
      Given a child whose agent is the real program and whose guidance says that the code word is "heron-7f3a"
      When <the conversation is dropped>
      And the child is asked for the code word
      Then its answer holds "heron-7f3a"
      And its conversation holds that guidance once

      Examples:
        | the conversation is dropped            |
        | the program compacts its conversation  |
        | the program's own clear is typed to it |

  @RUN-FEED-009
  Rule: After a clear, the worker's next conversation begins empty, with the current guidance; the worker keeps its name, its waiting messages and its family.

    A clear is for a fresh start in the same place. The conversation before it
    stays readable (RUN-PLACE-002).

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A child that its orchestrator clears begins anew, and has its waiting message and its family
      # new: the guidance changed since the launch, so an old copy would show.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" that has a child "quiet-silver-fern" of its own
      And "brisk-copper-moth" was launched with the guidance "be kind", which the library has since changed to "be brief"
      And its agent is held in a turn on "check the tests"
      And the message "now the docs" waits for "brisk-copper-moth"
      When "amber-quiet-heron" clears "brisk-copper-moth"
      Then its turn on "check the tests" has not been cut
      When its agent is let go and ends its turn
      Then the next conversation of "brisk-copper-moth" began with the guidance "be brief", once, and without "be kind"
      And it holds nothing of the conversation before it
      And "now the docs" was received once, in the next conversation
      When I run "ctxloom worker show brisk-copper-moth"
      Then the output names "amber-quiet-heron" as its orchestrator and "quiet-silver-fern" as its child

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A clear that Alice types begins the next conversation in the same worker
      # new: here the program goes on, and ctxloom has to see the clear. Whether the old guidance is gone from it is the real program's matter (RUN-FEED-006).
      Given Alice's own worker "amber-quiet-heron" that has a child "brisk-copper-moth"
      And "amber-quiet-heron" was launched with the guidance "be kind", which the library has since changed to "be brief"
      And its agent has answered "check the tests"
      When Alice types her program's own clear in her terminal
      And "amber-quiet-heron" is sent the wake "now the docs"
      Then the next conversation of "amber-quiet-heron" was given the guidance "be brief" once, before "now the docs"
      And it holds nothing of the conversation before it
      And "now the docs" was received once, in the next conversation
      When I run "ctxloom worker show amber-quiet-heron"
      Then the output names "brisk-copper-moth" as its child

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A runner that dies between the two conversations does not bring the old one back
      # new: the way back after a crash is to resume a conversation; here that must be the new, empty one.
      Given a child "brisk-copper-moth" that has answered "check the tests" and is idle
      And its runner will be killed outright after it has ended the conversation, before the next one begins
      When I run "ctxloom worker clear brisk-copper-moth"
      And I run 'ctxloom worker send brisk-copper-moth wake "now the docs"'
      And the runner of "brisk-copper-moth" has been killed at that moment
      Then "now the docs" was received once, in a conversation that holds nothing of the one before it

  @RUN-FEED-010
  Rule: A wake waits for the next turn, a steer joins the turn that is running, an urgent message ends that turn at its next point, and an interrupt cuts it at once.

    The sender says how much of the running work the message is worth. What
    an agent without one of these ways does is RUN-FEED-005's.

    @every-agent
    Scenario Outline: What each way of sending does to a turn that is running
      # new: from the design. The command it runs separates "at once" from "at its next point".
      Given a child "brisk-copper-moth" whose agent has the way <way>, and is held in a turn on "check the tests" while a command runs
      When I run 'ctxloom worker send brisk-copper-moth <way> "now the docs"'
      Then the turn on "check the tests" <at once>
      When that command is let finish, if it still runs, and the agent is let go
      Then its agent received "now the docs" once, <when>
      And its turn on "check the tests" <in the end>

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | way       | at once            | when                                                    | in the end                           |
        | wake      | goes on            | in a new turn, after that turn                          | ended by itself                      |
        | steer     | goes on            | within that turn, after the command                     | ended by itself                      |
        | urgent    | goes on            | in a new turn, after that turn                          | was ended when the command had ended |
        | interrupt | has ended, cut off | in a new turn, though the command never ended by itself | was cut                              |

  @RUN-FEED-011
  Rule: When an item that the run loaded has changed, its agent is given that item again, once for that change, and never the conversation.

    An agent that works all day should not follow a rule that was corrected
    in the morning. What did not change is not told again.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A corrected fragment reaches a running agent once, and the rest is not repeated
      # new: from the high-level design. Two messages show that the change is told by the first and not again by the second.
      Given a child "brisk-copper-moth" that was launched with the guidance "be kind" and "write tests", and is idle
      When the library changes "be kind" to "be brief"
      And "brisk-copper-moth" is sent the wake "one", and then the wake "two"
      Then its agent was given "be brief" once, no later than "one"
      And since its launch it was given no other guidance

  @RUN-FEED-012
  Rule: An agent whose last turn was over when its run was lost is not told to go on; it takes its next message at once.

    An agent that is told to go on with nothing says nothing, and whoever
    waited for it would wait for ever. Going on with a turn that was cut is
    WORKER-LOST's.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    @every-agent
    Scenario: The runner is killed after the answer, before that is recorded
      # new: the record says that a turn runs, and the conversation says that it is over.
      Given a child "brisk-copper-moth" whose agent has answered "check the tests"
      And its runner was killed outright before it had recorded that answer
      And the wake "now the docs" waits for it
      When the next run of "brisk-copper-moth" has started
      Then its agent received "now the docs" once, and has answered it
      And it was not given "check the tests" again

  @RUN-FEED-013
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
        | Alice's own worker "amber-quiet-heron", whose agent was given "check the tests", which a hook of Alice's own did not let through                    | amber-quiet-heron |

      Examples:
        | a message lies                                                                                                                                      | name              |
        | Alice's own worker "amber-quiet-heron", whose agent was given the steer "check the tests" in a turn, and whose program never said that it took it   | amber-quiet-heron |

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | a message lies                                                                                                                                      | name              |
        | a child "brisk-copper-moth" whose runner was killed in a turn on "check the tests", and whose program does not go on with that turn in the next run | brisk-copper-moth |

  @RUN-FEED-014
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

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A steer comes too late for the turn
      # new: the other side: what the first turn answered is not held back by the second.
      Given a child "brisk-copper-moth" whose agent has answered "check the tests"
      And the steer "now the docs" came too late for that turn, and its agent is held in a new turn on it
      When the runner of "brisk-copper-moth" is killed outright
      Then "check the tests" counts as answered, and "now the docs" does not
      And the agent of the next run goes on with the turn on "now the docs", and was given no message

  @RUN-FEED-015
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
        | Alice's own worker "amber-quiet-heron" |

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | worker                                 |
        | a child "brisk-copper-moth"            |

    Scenario: A usage limit at Alice's terminal
      # new: the other side; there the program is left to itself (RUN-LIMIT-004).
      Given Alice's own worker "amber-quiet-heron" whose agent is held in a turn on "check the tests"
      And the wake "now the docs" waits for it
      When that turn ends at a usage limit
      Then its agent has not been given "now the docs"
      When the limit has lifted, and its agent has ended another turn
      Then its agent has received "now the docs" once

  @RUN-FEED-016
  Rule: With its next prompt an agent is told, once, which guidance of its role was changed, added or taken out, and that the earlier text of it no longer holds; what cannot be read counts as unchanged.

    An agent that has two texts of one rule may follow the old one. It is told
    quietly: no turn begins for it, and Alice is told nothing. That only what
    changed is given is RUN-FEED-011's. What a compaction takes is
    RUN-FEED-006's and RUN-FEED-017's.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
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

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A change is taken back after the agent was told of it
      # new: the first text is due again, though the agent had it once.
      Given a child "brisk-copper-moth" that was launched with the guidance "naming", and was told of another text of it
      When "naming" gets its first text again
      And "brisk-copper-moth" is sent the wake "one"
      Then with "one" its agent was told that every earlier text of "naming" no longer holds, and the first text

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: The runner is killed before the agent has been told
      # new: it is on record by then (RUN-LIFE-001), and the conversation does not hold it.
      Given a child "brisk-copper-moth" whose guidance "naming" has changed
      And its runner will be killed outright after it has recorded the new text of "naming", before its agent has it
      When "brisk-copper-moth" is sent the wake "one"
      And the runner of "brisk-copper-moth" has been killed at that moment
      Then the agent of the next run is told the new text of "naming" once

  @RUN-FEED-017
  Rule: What a compaction took of an agent's guidance in the middle of a turn is given to it again after its next tool call; any other change waits for the next prompt.

    The text of the start survives a compaction and a later correction does
    not, so the old rule would hold again until the turn ends.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A compaction in a long turn
      # new: from the owner's answer. The second change shows that only what was taken comes back early.
      Given a child "brisk-copper-moth" that was launched with the guidance "naming" and "errors", and was told of a new text of "naming"
      And its agent is held in a turn, and "errors" has changed since that turn began
      When its agent compacts its conversation, which removes the new text of "naming"
      And its agent makes 2 more tool calls in that turn
      Then it was told the new text of "naming" once, after the first of them, and nothing of "errors"
      When that turn has ended, and "brisk-copper-moth" is sent the wake "one"
      Then with "one" its agent was told the new text of "errors", and nothing of "naming"

  @RUN-FEED-018
  Rule: A changed text that is too long for one answer comes in parts, one with each prompt, and the earlier text holds until the last part has come.

    Half a rule is none. The program says how long an answer may be.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A text in three parts
      # new: from the trial with the real program.
      Given a child "brisk-copper-moth" that was launched with the guidance "naming"
      And "naming" gets a text that needs 3 answers of its program
      When "brisk-copper-moth" is sent the wakes "one", "two" and "three", each after the turn before it
      Then with "one" and "two" its agent was given a part each, and told that the earlier text of "naming" still holds
      And with "three" it was given the last part, and told that the new text holds and the earlier one no longer

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: The text changes again between two parts
      # new: parts of two texts must not be mixed.
      Given a child "brisk-copper-moth" that has been given the first of 3 parts of a new text of "naming"
      When "naming" gets another text, which fits into one answer
      And "brisk-copper-moth" is sent the wake "two"
      Then with "two" its agent was told that every earlier text of "naming" no longer holds, and the last text

  @RUN-FEED-019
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
        | the first prompt    |
        | Alice types "go on" |

      # pending: the row is said after the clear and speaks of what came before it; with no daemon to reach, a wake cannot be sent after the clear, and the steps run in the order they are written.
      @pending
      Examples:
        | the first prompt                                                         |
        | the wake "now the docs", which had reached the program before the clear |

  @RUN-TERMINAL-004
  Rule: A message to an agent at a terminal reaches it while the agent waits at its prompt and while it works, at the moment its way of delivery says.

    Not through hooks: a hook cannot wake a program that waits. The program's own way in is used,
    and the sender is told if the program has none for the way asked.

    # pending: a scenario tagged @probe needs a real program; the stand-in cannot show what her program does with each way of delivery, and the sender of the rows is a child, whose tool that opens one is not built (F2).
    @pending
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

    # pending: a steer is given as a wake (the launch lists only the wake, the session's `compose`), so it is not read inside the turn that runs; and the sender of the scenario is a child, whose tool that opens one is not built (F2).
    @pending
    Scenario: A steer comes while the word that the message before was given is still on its way
      # new: the turn has begun, so the steer need not wait for that word.
      Given Alice's own worker "amber-quiet-heron" has been given "check the tests", and the word of it is held on its way
      And its agent is held in a turn on "check the tests"
      When "brisk-copper-moth" sends it "now the docs" by the way steer
      Then its agent has been given "now the docs" in that turn, before that word is let go

  @RUN-TERMINAL-006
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

  @RUN-TERMINAL-007
  Rule: When Alice breaks a turn off on her program's screen, that turn is over, and the next message that waits is given.

    She ends the turn and not the work that waits. What the turn had taken is
    not given again.

    # pending: a scenario tagged @probe needs a real program; the stand-in cannot show what her program does with its own key.
    @pending
    @probe @every-agent
    Scenario: She breaks off a turn while a wake waits
      # new: a program may not report such an end as it reports others.
      Given the agent of Alice's own worker "amber-quiet-heron" is in a turn on "check the tests"
      And the wake "now the docs" waits for it
      When Alice breaks the turn off with the key that her program has for it
      Then its agent has received "now the docs" once, in a new turn
      And it was not given "check the tests" again

  # ---- Stopping ----

  @RUN-STOP-001
  Rule: A stop ends a run, whatever its runner is doing, even if it no longer reacts.

    A stop is Alice's last word, so nothing may stand in front of it. What
    may start the worker again is WORKER-STOP's.

    Scenario Outline: A stop ends the agent and everything it started
      # new: each thing a runner can be busy with, one that does not react, and Alice's own worker.
      Given an agent and its runner have <wait> to react to a stop
      And <worker> <state>
      When I start "ctxloom worker stop <name>"
      And <wait> passes on ctxloom's clock
      Then the started command succeeds
      And the agent of "<name>" and every command it started have exited
      And the run of "<name>" is shown ended once, because it was stopped
      When all that was held is let go
      Then no agent of "<name>" is running

      Examples:
        | worker                                 | name              | state                                                                                                          | wait       |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | whose agent is held in a turn and runs a command                                                               | 20 seconds |

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | worker                                 | name              | state                                                                                                          | wait       |
        | a child "brisk-copper-moth"            | brisk-copper-moth | whose start is held before its agent is launched                                                               | 20 seconds |
        | a child "brisk-copper-moth"            | brisk-copper-moth | whose agent was launched and never says that it is ready                                                       | 20 seconds |
        | a child "brisk-copper-moth"            | brisk-copper-moth | whose agent is held in a turn, runs a command, and ignores that it is asked to end                             | 20 seconds |
        | a child "brisk-copper-moth"            | brisk-copper-moth | whose agent waits for an answer to its ask                                                                     | 20 seconds |
        | a child "brisk-copper-moth"            | brisk-copper-moth | whose agent is held in a turn, which its runner lets finish because the new daemon does not speak its protocol | 20 seconds |

      @pending
      Examples:
        | worker                      | name              | state                                                                        | wait     |
        | a child "brisk-copper-moth" | brisk-copper-moth | whose agent is held in a turn and runs a command, and whose runner is frozen | 1 minute |

    Scenario: A stop that cannot be recorded for want of room on the disk ends the agent all the same
      # new: acting comes before recording here, and the record follows.
      Given a child "brisk-copper-moth" whose agent is held in a turn on "check the tests"
      And the disk has no room left for the run's record
      When I run "ctxloom worker stop brisk-copper-moth"
      Then the command succeeds
      And the agent of "brisk-copper-moth" and every command it started have exited
      When the disk has room again
      Then the run of "brisk-copper-moth" is shown ended once, because it was stopped

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A stop of a run that has ended says so and succeeds
      # new: what was wanted is already so.
      Given a child "brisk-copper-moth" that is in the middle of a turn
      When I run "ctxloom worker stop brisk-copper-moth --format text"
      And I run "ctxloom worker stop brisk-copper-moth --format text"
      Then the command succeeds
      And the output contains "no run of it to stop"

  # ---- Usage limit ----

  @RUN-LIMIT-001
  Rule: When a child reaches its provider's usage limit, the lists show until when, and its work goes on by itself when the limit lifts.

    The limit mostly comes at night, when nobody is there to resume a child.
    A worker that a person types into is left to its program.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A program that waits out its limit keeps its run, and is told nothing
      # new: a second start or a second telling would be ctxloom in the program's way.
      Given a child "brisk-copper-moth" whose agent waits out a usage limit by itself
      And its agent is held in a turn on "check the tests"
      When its agent reaches a usage limit, and its provider names the time at which it lifts
      Then the worker list and the deck show "brisk-copper-moth" at its usage limit, and the time that the provider named
      When the time that the provider named has come
      And its agent goes on by itself and ends its turn
      Then the agent of "brisk-copper-moth" has been started 1 time, and received "check the tests" once and nothing else
      And the worker list and the deck no longer show "brisk-copper-moth" at its usage limit

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A program that does not wait goes on in a new run when the limit lifts, and not before
      # new: the other kind of program.
      Given a child "brisk-copper-moth" whose agent does not wait out a usage limit
      And its agent is held in a turn on "check the tests"
      When its agent reaches a usage limit, and its provider names the time at which it lifts
      Then the run of "brisk-copper-moth" is shown ended, because of a usage limit
      And the worker list and the deck show "brisk-copper-moth" at its usage limit, and the time that the provider named
      When it is just before the time that the provider named
      Then no new agent of "brisk-copper-moth" was started
      When the time that the provider named has come
      Then a new run of "brisk-copper-moth" was started in the same conversation
      And its agent goes on with the turn on "check the tests", and is not given it again

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: Without a known time ctxloom tries again after waits that grow, until the limit has lifted
      # new: neither giving up nor asking the provider over and over.
      Given a child "brisk-copper-moth" whose agent does not wait out a usage limit
      And its agent reached a usage limit in a turn on "check the tests", and its provider named no time
      When the clock passes each wait in turn until "brisk-copper-moth" has met the limit 3 more times
      Then each of those waits was longer than the one before it
      And after each of them the worker list showed "brisk-copper-moth" at its usage limit
      When the limit has lifted, and the next wait passes
      Then the agent of "brisk-copper-moth" received "check the tests" and ended its turn

    Scenario Outline: A child that is stopped at its limit stays stopped when the limit lifts
      # new: a stop outweighs what was planned, for both kinds of program.
      Given a child "brisk-copper-moth" whose agent <kind>
      And its agent has reached a usage limit, and its provider named the time at which it lifts
      When I run "ctxloom worker stop brisk-copper-moth"
      And that time and 2 days after it have passed on ctxloom's clock
      Then no agent of "brisk-copper-moth" is running
      And no new run of "brisk-copper-moth" was started

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | kind                              |
        | waits out a usage limit by itself |
        | does not wait out a usage limit   |

    @pending
    @probe @every-agent
    Scenario: A real program that says it waits out its limit does so as a child, and says until when
      # new: for Claude Code this is known from its documentation only; the owner asked for this to be tested.
      Given a child whose agent is a real program that waits out a usage limit by itself, and whose provider answers that its usage limit is reached, and names a time soon after at which it lifts
      When the child is sent the wake "say done"
      Then the worker list shows it at its usage limit, and the time at which the provider said that it lifts
      When the provider's limit has lifted
      Then the child answers "done", in the run in which it reached the limit

  @RUN-LIMIT-004
  Rule: At a usage limit, a worker that a person types into is left to its program.

    The program tells the person itself, on its own screen, and goes on by
    itself or waits for them.

    Scenario Outline: ctxloom neither ends nor starts nor tells anything
      # new: from the design. Both kinds of program, since for a child they differ.
      Given Alice's own worker "amber-quiet-heron" whose agent <kind>
      And its agent is held in a turn on "check the tests"
      When its agent reaches a usage limit, and its provider names the time at which it lifts
      And the time that the provider named has come
      Then the run of "amber-quiet-heron" has not ended
      And its agent has been started 1 time, and was given nothing by ctxloom since it reached the limit

      Examples:
        | kind                              |
        | waits out a usage limit by itself |
        | does not wait out a usage limit   |

  @RUN-LIMIT-005
  Rule: What ctxloom asks a model for itself, such as a title, is tried again after a usage limit.

    Nobody waits for it, so it need not fail; and nobody would ask for it a
    second time.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A title that met the limit is made when the limit has lifted
      # new: from the owner's answer on one-off requests, of which this is the exception.
      Given the agent's provider will answer that its usage limit is reached, and names the time at which it lifts
      When a child "brisk-copper-moth" is due to be given a title
      Then the worker list shows "brisk-copper-moth" without a title of its own making
      When the time that the provider named has come
      Then the worker list shows "brisk-copper-moth" with the title that the model made

  @RUN-LIMIT-002
  Rule: A one-off request that meets a usage limit ends with an exit code of its own and says when the limit lifts.

    A script that calls ctxloom has to tell "try later" from "broken". A
    one-off request has no worker, so nothing goes on for it later.

    Scenario Outline: A one-off request at the limit ends at once and says until when
      # new: with a time and without one.
      Given the role "default"
      Given the agent's provider will answer that its usage limit is reached, <lifts>
      When I run 'ctxloom run --one-shot "check the tests"'
      Then the command exits with the code that means a usage limit and nothing else
      And the output says that the usage limit is reached and <said>
      And the command ended without waiting for the limit to lift
      And its agent has been started 1 time

      Examples:
        | lifts                                | said                               |
        | and names the time at which it lifts | that it lifts at that time         |
        | and names no time                    | that it is not known when it lifts |

  # ---- Asks, as far as the run goes ----

  @RUN-ASK-001
  Rule: When a child asks for a permission, its turn waits until the ask is answered or its time is over, or the turn ends.

    The agent can do nothing useful with the call until it knows. Who may
    answer is told with the rules about asks; an ask that nobody answers is RUN-ASK-002's.

    @every-agent
    Scenario Outline: The turn waits, and the answer reaches the call that waits for it
      # new: yes and no, for each way in which an agent asks.
      Given a child "brisk-copper-moth" that has asked to run "Bash" with "rm -rf build/"
      Then the child's agent has been told nothing, and its turn has not ended
      When Alice answers that ask with "ctxloom inbox answer", the ask's name and <answer>
      Then the command succeeds
      And the child's agent was told <told>
      And its turn went on

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | answer     | told            |
        | allow-once | to run the tool |
        | deny       | not to run it   |

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: An ask whose turn is interrupted waits no longer
      # new: the turn ends, so nobody is left to hear the answer.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" whose agent has asked to run "Bash" with "rm -rf build/"
      When I run 'ctxloom worker send brisk-copper-moth interrupt "now the docs"'
      Then the command succeeds
      And the child's turn in flight was interrupted, and its next turn was "now the docs"
      And the child's agent was not told to run the tool
      And no ask is waiting under "amber-quiet-heron"

  @RUN-ASK-002
  Rule: An ask that nobody answers in the time set is declined, and the agent is told that nobody answered and to go on with something else.

    An ask at night must not hold up the work until morning. ctxloom keeps no
    answer for later: the agent asks again if it still needs the permission.

    @every-agent
    Scenario Outline: An ask is declined when its time is over, and not before
      # new: every agent, since each asks in its own way.
      Given an ask waits <wait> for an answer
      And a child "brisk-copper-moth" that has asked to run "Bash" with "rm -rf build/"
      When it is just before <wait> after the ask
      Then the child's agent has been told nothing, and its turn has not ended
      When <wait> has passed since the ask
      Then the child's agent was told once that nobody has answered and to go on with something else
      And its turn went on, and the tool was not run
      And no ask of "brisk-copper-moth" waits, and its record shows this one as declined because nobody answered

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | wait      |
        | 2 minutes |
        | 1 hour    |

    Scenario Outline: An ask is declined in time though no daemon serves
      # new: the agent must not wait for a daemon to come back.
      Given an ask waits <wait> for an answer
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose agent has asked to run "Bash" with "rm -rf build/"
      When the daemon is killed outright, and none can start
      And <wait> has passed since the ask
      Then the child's agent was told once that nobody has answered and to go on with something else
      When a ctxloom daemon starts serving for this home
      Then no ask is waiting under "amber-quiet-heron"

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | wait      |
        | 2 minutes |

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A yes that comes too late allows nothing, and Alice is told
      # new: she answered an ask that was still waiting as far as she could see.
      Given a child "brisk-copper-moth" whose agent has asked to run "Bash" with "rm -rf build/"
      And its runner has declined the ask and is held before it tells the daemon
      When Alice starts "ctxloom inbox answer" with the ask's name and allow-once
      And its runner is let go
      Then the started command fails, saying that the ask was declined because nobody had answered in time
      And the child's agent was told once that nobody has answered, and was not told to run the tool
      When its agent asks to run "Bash" with "rm -rf build/" again
      Then a new ask of "brisk-copper-moth" waits for an answer

  @RUN-ASK-005
  Rule: A one-off request whose ask nobody answers in time ends with an exit code of its own and names the ask.

    There is no later turn in which a late answer could help, so it ends and
    says what it needed. The time is the one of RUN-ASK-002.

    Scenario Outline: A one-off request whose ask nobody answers says what it asked, and ends
      # new: the caller can tell this from a failure and from a usage limit.
      Given an ask waits <wait> for an answer
      Given the role "default"
      When I start 'ctxloom run --one-shot "touch hi.txt"', whose agent asks to run "Bash" with "touch hi.txt"
      And it is just before <wait> after the ask
      Then the started command has not ended
      When <wait> has passed since the ask
      Then the started command exits with the code that means an unanswered ask and nothing else
      And its output names the ask and "touch hi.txt"
      And the tool was not run, and its agent has exited

      Examples:
        | wait      |
        | 2 minutes |

    Scenario: A one-off request whose ask is answered in time goes on
      # new: an ask alone ends nothing.
      Given the role "default"
      When I start 'ctxloom run --one-shot "touch hi.txt"', whose agent asks to run "Bash" with "touch hi.txt"
      And Alice finds that ask with "ctxloom inbox list" and allows it once
      Then the started command succeeds, its agent told to run the tool

  @RUN-ASK-006
  Rule: "For this session" and "always" are passed to the agent's program, and ctxloom remembers neither.

    What such an answer covers is the program's business. If ctxloom kept it
    too, the two could disagree.

    Scenario Outline: An answer for more than one call is passed on as it is
      # new: from the design. The program that forgets shows that ctxloom does not fill in for it.
      Given a child "brisk-copper-moth" that has asked to run "Bash" with "rm -rf build/", and whose program offers the answer "<answer>"
      When Alice answers that ask with "<answer>"
      Then the child's program was told "<answer>"
      When its program forgets that answer, and its agent asks for the same again
      Then a new ask of "brisk-copper-moth" waits for an answer

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | answer           |
        | for this session |
        | always           |

  @RUN-ASK-007
  Rule: The agent of a worker that a person types into asks that person on its own screen, and ctxloom is not asked.

    The person is there, and the program's own question says best what it is
    about.

    @every-agent
    Scenario: An ask in Alice's own terminal stays there
      # new: from the design. Longer than an ask waits elsewhere, so that a decline by ctxloom would show.
      Given an ask waits 2 minutes for an answer
      And Alice's own worker "amber-quiet-heron" whose agent asks on its screen to run "Bash" with "rm -rf build/"
      When 3 minutes pass on ctxloom's clock
      Then no ask of "amber-quiet-heron" is in Alice's inbox
      And its agent still asks on its screen

  # ---- Being watched ----

  @RUN-WATCH-001
  Rule: What an agent writes can be followed while it works, as far as its program shows it, with nothing missing.

    Alice wants to see where a child is going before it gets there. How fine
    the pieces are is the program's matter.

    @every-agent
    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A child is followed piece by piece, across a restart of the daemon, from the beginning of its turn
      # new: the turn is still open at the end, so what is shown was shown live.
      Given a child "brisk-copper-moth" whose agent is held in a turn, in which it has written "one"
      When Alice follows it with "ctxloom worker transcript watch brisk-copper-moth"
      Then she is shown "one"
      When the daemon is killed outright, and none can start
      And its agent writes "two" and stays held in its turn
      And a ctxloom daemon starts serving for this home
      And its agent writes "three" and stays held in its turn
      Then she has been shown "one", "two" and "three", in that order, each once

    # pending: `ctxloom worker transcript watch` is out until it is built anew (Not now): no command follows a worker while it works.
    @pending
    Scenario: A worker that Alice types into is followed turn by turn
      # new: its program shows ctxloom a turn when it has ended.
      Given Alice's own worker "amber-quiet-heron" whose agent is held in a turn on "check the tests"
      When Alice follows it from another terminal with "ctxloom worker transcript watch amber-quiet-heron"
      And its agent writes "the tests pass" and ends its turn
      Then she is shown "the tests pass" once, while the run of "amber-quiet-heron" goes on
      When its agent is given "now the docs", writes "the docs are done" and ends its turn
      Then she is shown "the docs are done" once, after "the tests pass"

    @pending
    @probe @every-agent
    Scenario: A real program in a terminal shows what it wrote by the end of its turn
      # new: what the program lets ctxloom see in a terminal is not known yet.
      Given Alice's own worker "amber-quiet-heron" whose agent is the real program
      And Alice follows it from another terminal with "ctxloom worker transcript watch amber-quiet-heron"
      When Alice asks it to write the numbers from one to twenty as words
      And its turn has ended
      Then she has been shown the whole answer that is on its screen, once

  # ==== Rules that belong to other parts; to be moved there when that part is written ====

  @WORKER-LOST
  Rule: When a child's run is cut off in a turn by a crash of its runner or its agent, by a usage limit or by an incompatible upgrade, the worker goes on by itself in a new run: its agent goes on with that turn, and is given only what it had not taken.

    A child has nobody beside it to resume it, and work must not stop for the
    night. An agent that ends in a turn without being told to has crashed.
    ctxloom adds no words of its own to the conversation. A program
    that waits out its limit is not cut off (RUN-LIMIT-001).

    @every-agent
    Scenario Outline: A child that was cut off in a turn goes on with it, and is given nothing that it has
      # new: every way to be cut off comes to one way back; an exit that nobody asked for is a crash, whatever its code. A message that waited and was not taken must come.
      Given a child "brisk-copper-moth" whose agent has answered "read the plan"
      And its agent is held in a turn on "check the tests", which the steer "and the docs" has joined
      And "brisk-copper-moth" is sent the wake "then the notes", which its agent has not taken
      When <it is cut off>
      And the wait before a new start, if there is one, passes
      Then a new run of "brisk-copper-moth" was started in the same conversation, without anyone asking
      And the agent of the new run goes on with the turn on "check the tests"
      And the agent of the new run was given "then the notes" once, not marked as a retry, and nothing else

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | it is cut off                                                                                                                             |
        | the runner of "brisk-copper-moth" is killed outright                                                                                      |
        | its agent exits with code 1                                                                                                               |
        | its agent exits with code 0                                                                                                               |
        | its agent is killed by the signal SIGKILL                                                                                                 |
        | its agent, which does not wait out a usage limit, reaches one, and the time at which it lifts passes                                      |
        | the daemon is replaced by a version that does not speak the protocol of the child's runner, and the time that a turn has to finish passes |

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A child whose program cannot say what it took is given the cut turn's messages again, once each, with the ids they had
      # changed 28 December (owner: "can't say is deliver"; the retry mark is gone): the agent is given the message again, and the same id says that it is a repeat.
      Given a child "brisk-copper-moth" whose agent has answered "read the plan"
      And its agent is held in a turn on "check the tests", which the steer "and the docs" has joined
      And its conversation cannot be read
      When its agent is killed by the signal SIGKILL
      And the wait before a new start, if there is one, passes
      Then the agent of the new run received "check the tests" and then "and the docs", each once, not marked as a retry
      And the agent of the new run was given no other message

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A child that was idle starts again with its next message, and not before
      # new: from the owner's answer. Nothing was cut off, so nothing is started for nothing.
      Given a child "brisk-copper-moth" whose agent has answered "check the tests" and is idle
      When the runner of "brisk-copper-moth" is killed outright
      And 2 days pass on ctxloom's clock
      Then its old agent has exited, and no new agent of "brisk-copper-moth" was started
      When "brisk-copper-moth" is sent the wake "now the docs"
      Then the agent of a new run in the same conversation received "now the docs" once, and nothing else

    Scenario Outline: A child that crashes again and again is tried after growing waits, and given up in the end
      # new: both bounds: not at once each time, and not for ever.
      Given a child that keeps crashing is given up after <time>, and no wait before a new start is longer than <longest wait>
      And a child "brisk-copper-moth" whose agent crashes in every turn on "check the tests"
      When "brisk-copper-moth" is sent the wake "check the tests"
      And the clock passes each wait in turn until just before <time> after the first crash
      Then "brisk-copper-moth" was started again after each wait, and no wait was shorter than the one before it
      And the third wait was longer than the first, and none was longer than <longest wait>
      And Alice's inbox does not show "brisk-copper-moth" as given up
      When <time> has passed since the first crash
      Then Alice's inbox shows "brisk-copper-moth" as given up, once, and says "<time>"
      When another <time> passes on ctxloom's clock
      Then "brisk-copper-moth" was not started after it was given up

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | time       | longest wait |
        | 90 minutes | 3 minutes    |

      @pending
      Examples: two days, which the scenario's own clock takes over twenty minutes to pass wait by wait
        | time       | longest wait |
        | 2 days     | 10 minutes   |

    Scenario Outline: A child that was given up starts again as a stopped one does
      # new: from the owner's answer. The cause is repaired; a report from its own child is not enough.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" that has a child "quiet-silver-fern" of its own
      And "brisk-copper-moth" was given up while it crashed on "check the tests", and would not crash now
      When "quiet-silver-fern" reports "the docs are done"
      Then no agent of "brisk-copper-moth" is running
      When <the way back>
      Then a new run of "brisk-copper-moth" was started in the same conversation
      And its agent goes on with the turn on "check the tests", and is not given it again
      And Alice's inbox no longer shows "brisk-copper-moth" as given up

      Examples:
        | the way back                                                       |
        | Alice resumes "brisk-copper-moth"                                  |
        | Alice sends "brisk-copper-moth" the wake "try again"               |
        | "amber-quiet-heron" sends "brisk-copper-moth" the wake "try again" |

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: The orchestrator of a child that was given up is told, once, and why
      # new: from the owner's answer. It can go on without the child, or resume it, and need not wait for the person.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" that has a child "quiet-silver-fern" of its own
      When "brisk-copper-moth" was given up while it crashed on "check the tests", and would not crash now
      Then "amber-quiet-heron" is told once that "brisk-copper-moth" was given up, because it kept crashing
      And Alice's inbox shows "brisk-copper-moth" as given up, once, and says "20m"

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: After the machine restarted, a child goes on once a ctxloom command has started the daemon
      # new: nothing of ctxloom starts with the machine.
      Given a child "brisk-copper-moth" whose agent is held in a turn on "check the tests"
      When the machine restarts
      Then no ctxloom process and no agent is running
      When I run "ctxloom worker list"
      Then a new run of "brisk-copper-moth" was started in the same conversation, without anyone asking
      And the agent of the new run goes on with the turn on "check the tests", and is not given it again

  @WORKER-STOP
  Rule: A stopped worker starts again only when it is resumed, or when the person or its own orchestrator sends it a message.

    Who stopped a worker must not find it at work again because something else
    came in. What came in is kept, not dropped.

    Scenario Outline: What comes in for a stopped child does not start it, and waits
      # new: everything that would start a child that was not stopped.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" that has a child "quiet-silver-fern" of its own
      And <before the stop>
      And Alice has stopped "brisk-copper-moth"
      When <what comes in>
      Then no agent of "brisk-copper-moth" is running
      And <what waits>
      When Alice resumes "brisk-copper-moth"
      Then the agent of "brisk-copper-moth" received <in the end>

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | before the stop                          | what comes in                                                          | what waits                                        | in the end                       |
        | its agent has answered "check the tests" | "quiet-silver-fern" reports "the docs are done"                        | "the docs are done" waits for "brisk-copper-moth" | "the docs are done" exactly once |
        | its agent has answered "check the tests" | another worker, not its orchestrator, sends it the wake "look at this" | "look at this" waits for "brisk-copper-moth"      | "look at this" exactly once      |

    @pending
    Scenario: A stop cancels the restart that was due
      # new: the crash came first, so the stop finds no run, and still has to count.
      Given a child "brisk-copper-moth" whose agent crashed and which is due to be started again after a wait
      When I run "ctxloom worker stop brisk-copper-moth"
      Then the command succeeds
      When 30 days pass on ctxloom's clock
      Then no new run of "brisk-copper-moth" was started

    Scenario Outline: A stopped child starts again for Alice and for its own orchestrator
      # new: the only ways back.
      Given a child "brisk-copper-moth" of "amber-quiet-heron" that has been stopped
      When <the way back>
      Then a new run of "brisk-copper-moth" was started in the same conversation

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | the way back                                                          |
        | Alice resumes "brisk-copper-moth"                                     |
        | Alice sends "brisk-copper-moth" the wake "now the docs"               |
        | "amber-quiet-heron" sends "brisk-copper-moth" the wake "now the docs" |

    Scenario: A message does not start a worker that Alice types into; only a resume does
      # new: there is no terminal to start it on.
      Given Alice's own worker "amber-quiet-heron" that has been stopped
      When Alice sends "amber-quiet-heron" the wake "now the docs"
      Then no agent of "amber-quiet-heron" is running
      And "now the docs" waits for "amber-quiet-heron"
      When Alice resumes "amber-quiet-heron"
      Then the agent of "amber-quiet-heron" received "now the docs" exactly once

  @DAEMON-RESUME
  Rule: Whatever the daemon still had to do is done after it restarts.

    The daemon may be replaced at any moment, and nobody would notice what it
    forgot. When a daemon starts again is not said here.

    Scenario Outline: What was due when the daemon was killed is done by the next one
      # new: one row for each kind of thing a daemon still has to do. Nothing but the next daemon can do it.
      Given <what is due>
      When the daemon is killed outright
      And a ctxloom daemon starts serving for this home
      And <its moment comes>
      Then <it is done>

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | what is due                                                                                                                                           | its moment comes                    | it is done                                                                    |
        | a child "brisk-copper-moth" whose agent crashed and which is due to be started again after a wait                                                     | that wait passes on ctxloom's clock | a new run of "brisk-copper-moth" was started in the same conversation, once   |
        | a child "brisk-copper-moth" whose agent is held in a turn, and a stop of it that its runner, now frozen, has not received; it has 20 seconds to react | 20 seconds pass on ctxloom's clock  | its agent has exited, and its run is shown ended once, because it was stopped |
        | a child "brisk-copper-moth" that is idle, and a message "now the docs" that its runner, now frozen, has not received                                  | its runner is let go                | the agent of "brisk-copper-moth" received "now the docs" exactly once         |

      @pending
      Examples: a usage limit that ends the run (RUN-LIMIT: the runner does not yet end an agent that cannot wait it out)
        | what is due                                                                                                                                           | its moment comes                    | it is done                                                                    |
        | a child "brisk-copper-moth", not waiting by itself, whose provider named the time at which its usage limit lifts                                      | that time comes                     | a new run of "brisk-copper-moth" was started in the same conversation, once   |

    Scenario: A daemon that has nothing to do goes on serving
      # new: so nothing that is due can be forgotten by a wrong guess that nothing is.
      Given a ctxloom daemon that serves, and no worker with a running agent
      When 30 days pass on ctxloom's clock
      Then the same daemon still serves

  @WORKER-ROLE
  Rule: A worker keeps the role it began with; resuming it brings the same role back.

    Whoever writes to a worker relies on what it is. Another role needs
    another worker.

    Scenario Outline: The next run of a worker has the role of the first
      # new: nobody names the role, and everything it decides is compared; the default role differs in each of them.
      Given the roles "reviewer" and "developer", which differ in program, model, permissions and guidance, and "developer" is the default
      And <worker> that was started in the role "reviewer"
      When <the worker goes on>
      Then its agent runs with the program, the model, the permissions and the guidance of "reviewer"
      And "<name>" is shown in the role "reviewer"

      Examples:
        | worker                                 | name              | the worker goes on                                                |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | it has ended, and Alice resumes it without naming a role          |

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | worker                                 | name              | the worker goes on                                                |
        | a child "brisk-copper-moth"            | brisk-copper-moth | it has been stopped, and Alice resumes it without naming a role   |
        | a child "brisk-copper-moth"            | brisk-copper-moth | its runner is killed outright in a turn, and it goes on by itself |

  @WORKER-BUSY
  Rule: Resuming a worker whose agent is running, busy or idle, is refused, and the refusal says since when, how it was started, and how to follow or stop it.

    Alice has probably forgotten the other window. The refusal gives her what
    she needs to find it or to end it.

    Scenario Outline: A resume of a worker that is in use tells Alice what to do
      # new: both kinds of worker, busy and idle.
      Given <worker> whose agent is <state>
      When Alice resumes "<name>" from another terminal
      Then the command exits with the code for a refusal
      And the output says since when its agent has been running, as its record has it, and that it was started <how>
      And the output contains "ctxloom worker stop <name>"
      And the agent of "<name>" has been started 1 time, and is still <state>

      Examples:
        | worker                                             | name              | state          | how                                |
        | Alice's own worker "amber-quiet-heron"             | amber-quiet-heron | held in a turn | in a terminal                      |
        | Alice's own worker "amber-quiet-heron"             | amber-quiet-heron | idle           | in a terminal                      |

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | worker                                             | name              | state          | how                                |
        | a child "brisk-copper-moth" of "amber-quiet-heron" | brisk-copper-moth | held in a turn | as a child, by "amber-quiet-heron" |
        | a child "brisk-copper-moth" of "amber-quiet-heron" | brisk-copper-moth | idle           | as a child, by "amber-quiet-heron" |

    @pending
    Scenario Outline: What the refusal names stops the worker, and a resume then brings it back
      # new: the way out has to work, also when the runner of the forgotten window no longer reacts.
      Given Alice's own worker "amber-quiet-heron" that has answered "check the tests", and whose runner <reacts>
      And Alice was refused a resume of it from another terminal
      When Alice runs "ctxloom worker stop amber-quiet-heron" there
      Then its old agent has exited
      When Alice runs "ctxloom worker resume amber-quiet-heron" there
      Then the agent of "amber-quiet-heron" goes on in the same conversation

      Examples:
        | reacts           |
        | reacts           |
        | no longer reacts |

  @WORKER-STORE
  Rule: If the record of a worker's run that has not properly ended cannot be opened, nothing starts and the person is told; on their word it is set aside and the worker goes on with a new one.

    The record may be all that says what an agent was given, so ctxloom does
    not throw it away by itself.

    Scenario Outline: A damaged record keeps the worker from starting, until Alice has it set aside
      # new: both kinds of worker; the old record is kept as it was.
      Given <worker> whose agent and runner were killed, and whose run record is damaged
      When <the worker would go on>
      Then no agent of "<name>" is running
      And Alice is told that the run record of "<name>" cannot be opened
      And the damaged record is unchanged and in its place
      When Alice has the run record of "<name>" set aside, and resumes "<name>"
      Then a new agent of "<name>" was started
      And its run is on record in a new record
      And the damaged record is unchanged, and Alice was told where it is

      Examples:
        | worker                                 | name              | the worker would go on                            |
        | Alice's own worker "amber-quiet-heron" | amber-quiet-heron | Alice resumes "amber-quiet-heron"                 |

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | worker                                 | name              | the worker would go on                            |
        | a child "brisk-copper-moth"            | brisk-copper-moth | its orchestrator sends "brisk-copper-moth" a wake |

    Scenario: A resume that comes before the worker has heard of the damage starts nothing, and Alice is told to set the record aside
      # new: the policy that tells the worker is held, so that only the session has the damage; the session refuses a start by its own record.
      Given Alice's own worker "amber-quiet-heron" whose agent and runner were killed, and whose run record is damaged
      And the worker "amber-quiet-heron" is held from hearing that its run record is damaged
      When Alice resumes "amber-quiet-heron"
      Then no agent of "amber-quiet-heron" is running
      And her command says that the run record of "amber-quiet-heron" cannot be opened
      When Alice resumes "amber-quiet-heron"
      Then no agent of "amber-quiet-heron" is running
      And her command says that the run record of "amber-quiet-heron" cannot be opened
      And the damaged record is unchanged and in its place
      When the worker "amber-quiet-heron" is let hear that its run record is damaged
      And Alice has the run record of "amber-quiet-heron" set aside, and resumes "amber-quiet-heron"
      Then a new agent of "amber-quiet-heron" was started
      And its run is on record in a new record
      And the damaged record is unchanged, and Alice was told where it is

  @DAEMON-STOP
  Rule: Stopping the daemon stops no agent and says how many are still running; one option stops them all as well.

    An upgrade stops the daemon, and must not cost anyone a turn. Alice is
    told the number, because those agents work on unseen.

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: A plain stop ends the daemon alone and counts the agents
      # new: one agent busy and one idle, so that the number shows that both count.
      Given Alice's own worker "amber-quiet-heron" that is idle
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose agent is held in a turn on "check the tests"
      When I run "ctxloom daemon stop --format text"
      Then the command succeeds
      And the output says that 2 agents are still running
      And the daemon has exited, and nothing says it serves
      And the agents of "brisk-copper-moth" and "amber-quiet-heron" are running, and nothing asked them to end

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: With the option, a stop ends the agents too, and they stay stopped
      # new: an agent that came back with the next daemon would not have been stopped.
      Given Alice's own worker "amber-quiet-heron" that is idle
      And a child "brisk-copper-moth" of "amber-quiet-heron" whose agent is held in a turn on "check the tests"
      When Alice runs "ctxloom daemon stop --with-agents"
      Then the command succeeds
      And the agents of "brisk-copper-moth" and "amber-quiet-heron" have exited
      And the daemon has exited, and nothing says it serves
      When a ctxloom daemon starts serving for this home
      Then no agent of "brisk-copper-moth" is running
      And the runs of "brisk-copper-moth" and "amber-quiet-heron" are shown ended, because they were stopped

  @DAEMON-BACK
  Rule: A daemon that crashes is started again without anyone asking.

    Work goes on at night, when nobody runs a command. After the computer
    was restarted, the first command starts it (WORKER-LOST).

    @pending
    Scenario: A daemon that was killed is followed by another
      # new: from the design. No command is run in between, since a command would start one.
      Given a ctxloom daemon that serves
      When the daemon is killed outright
      Then a new ctxloom daemon serves for this home, though no ctxloom command was run

  @WORKER-ONE-OFF
  Rule: A one-off request has no worker; its session and its run are recorded.

    Nobody returns to it, and the lists show the workers that matter.

    Scenario: A one-off request is on record and in no list of workers
      # new: from the design. Looked at while it runs and after it.
      Given the role "default"
      When I start 'ctxloom run --one-shot "check the tests"', whose agent is held in its turn
      Then the worker list shows no worker for it
      When its agent is let go and answers "the tests pass"
      Then the started command succeeds, and its output holds "the tests pass"
      And the worker list shows no worker for it
      And its session and its run are on record, with what its agent was given

    Scenario: A one-off request with no role called "default" is refused and the roles are listed
      # new: the Captain's decision of 27 December.
      Given the roles "reviewer" and "developer"
      When I run 'ctxloom run --one-shot "check the tests"'
      Then the command exits with the code for a refusal
      And the output contains "default"
      And the output contains "developer"
      And the output contains "reviewer"

  @WORKER-TITLE
  Rule: A title describes the conversation; one that was set by hand stays until the next clear.

    A title that is no longer true is worse than none.

    Scenario Outline: After a clear, the title is that of the new conversation
      # new: from the design. Both origins of a title.
      Given a child "brisk-copper-moth" that was first asked to "check the tests", <titled>
      When "brisk-copper-moth" is sent the wake "and the linter"
      Then the worker list shows "brisk-copper-moth" with the title "<title>"
      When "brisk-copper-moth" is cleared, and is then asked to "write the docs"
      Then the worker list shows "brisk-copper-moth" with a title made from "write the docs"

      # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
      @pending
      Examples:
        | titled                                                     | title          |
        | and whose title "Checking tests" was made from that        | Checking tests |
        | and whose title Alice has then set by hand to "Night work" | Night work     |

    # pending: the agent's tool that opens a child is not built (F2): the child's agent never comes up on the new core.
    @pending
    Scenario: The model that makes a title is asked a question and given nothing else
      # new: the Captain's decision of 27 December: what ctxloom asks of a model for itself runs without tools.
      Given a child "brisk-copper-moth" that was first asked to "check the tests", and whose title "Checking tests" was made from that
      Then the model of a title was given no tool, no server, no hook, no session and no login file, and the request on its input

  @SET-TIMES
  Rule: Every time after which ctxloom acts by itself is a setting, and a message that names it says it as it is set.

    Nobody can know beforehand how long is right for each person's work. That
    a changed time counts is shown by the scenarios that set one.

    Scenario Outline: Unless changed, each time is this
      # new: the only place that states what ctxloom uses by itself.
      Given a home and a project that set no times
      When I run "ctxloom config show"
      Then the output says that <the time> is <value>, by ctxloom's own choice

      Examples:
        | the time                                                      | value      |
        | the time that an ask waits for an answer                      | 5 minutes  |
        | the time after which a child that keeps crashing is given up  | 24 hours   |
        | the longest wait before a new start                           | 5 minutes  |
        | the time that an agent and its runner have to react to a stop | 10 seconds |

  @WORKER-MAIL-001
  Rule: After a clear, the new conversation is given what no turn had answered before it, once, and nothing that was answered.

    The new conversation knows nothing of the old one, so an agent that is told
    an answered thing there would do it again. That the new conversation begins
    empty is RUN-FEED-009's.

    Accepted exceptions, in which it can be given a message again: the message
    was answered, but the runner was killed before that was recorded, and then
    came the clear. And at a terminal: nobody can tell whether the message had
    reached the program or still waited in it, or the disk was full at that
    moment.

    # pending: no moment of the run's report to hold: what is held "on its way" is the word of a turn's end and of a run's beginning, and the program has no named moment for either. One put before the body tells the record would hold the program's own hook too, for the word is told on the hook's thread and the program waits for the hook's answer: the turn would not end, and the clear could not be typed.
    @pending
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

  @WORKER-MAIL-004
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

      Examples:
        | holds it or not  | how often |
        | holds it         | 0 times   |

  @WORKER-GOON-001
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

  @SESSION-START-002
  Rule: No agent is started with a server whose entry is not the one that was judged; the start is made anew, and if the entry differs each time it is refused, naming that server.

    Between the judging and the start the entry can change, and it says what is run
    on the machine. Three starts at most `[inferred]`. An entry can hold a secret, so
    nothing of it is shown.

    # pending: the agent that is started is a child's, whose tool that opens one is not built (F2); and no moment of the runner is there between the judging and the runner's own read of the entry, at which a test could change it.
    @pending
    Scenario Outline: A server's entry changes between the judging and the start
      # new: a change that is over by the next start, and one that never ends.
      Given the role of "brisk-copper-moth" brings the server "search", whose entry holds "made-up" as a secret
      When "brisk-copper-moth" is started, and the entry of "search" is changed after the judging <how often>
      Then <what follows>
      And no agent was started with an entry that had not been judged
      And "made-up" stands in nothing that Alice reads of it

      Examples:
        | how often           | what follows                                                                  |
        | once                | its agent is started with the entry as it is now                              |
        | at each of 3 starts | the start is refused, and the inbox says that the server "search" had changed |
