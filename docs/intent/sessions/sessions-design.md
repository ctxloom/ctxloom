---
parent: high-level-design
prefix: SESSION
---
# Sessions

One conversation with an agent, through crashes, limits, upgrades and resumes. A clear ends it, and so does the close of its worker. Its aggregate lives in the daemon.

The cut into domains is the owner's (29 December 2026). The single messages are proposed and stand as `[inferred]` as a whole until the owner has confirmed the page.

## Its name and its life
A session is `<worker>.<number>`, such as `brisk-copper-moth.2`; its runs are `brisk-copper-moth.2.1`, `.2.2`. Numbers only go up: the worker gives the next one, and after a clear that a person typed the runner takes it. A one-off request has a session without a worker, named by its call, which ends with its one run.

```mermaid
stateDiagram-v2
  [*] --> Resting: SessionOpened
  Resting --> Making: StartWanted
  Making --> Ready: StartReady
  Making --> Resting: StartRefused, StopAsked
  Ready --> Live: RunnerConnected
  Ready --> Ending: RunnerEndWanted
  Live --> Ending: RunnerEndWanted
  Live --> Settling: RunnerLost
  Ready --> Settling: RunnerLost
  Ending --> Settling: RunnerLost
  Settling --> Waiting: RunEnded, RestartPlanned
  Live --> Waiting: RunEnded, RestartPlanned
  Waiting --> Making: alarm
  Live --> Resting: RunEnded
  Settling --> Resting: RunEnded, SessionGivenUp
  Resting --> [*]: SessionEnded
```

## What it decides
Whether a run is wanted now, and what it is given; what is still owed to the agent when a run has ended; when to try again and when to give up; when a runner has taken too long; its title. **Not** whether its worker may work at all: stopped, a damaged store and the person's yes are the worker's, since they outlive a clear.

**It holds in mind:** what SessionOpened said · the program's own id for the conversation · messages lent by the worker and not answered, with text, and which of them were handed over · program, model, effort and permissions, from its opening or from its first start · the person's yes for the host and whether it may start without what is missing, both until a stop · whether it sleeps after a stop, and whether a start waits for the end of a run · the present run: number, phase, process, whether its runner is connected, whether a turn runs or was cut · what is waited for: a stop, a clear, an end, and until when · ends in a row by cause, and since when · the waiting times of the last start · open and ended asks of the present run · the beginning of the first message, for a title · its title. **Not** the text of a start and not the text of turns: those stand in the events, and the fold passes over them.

**A message** is everywhere the same: id, text, urgency, who sent it, when the worker accepted it, and whether it may wake a session that sleeps; the worker decides that. The more urgent goes first, then the one accepted first.

**The session of a person's own worker is started by a resume only,** never by a message or an alarm: its agent needs her terminal. Where a row below says that a start is wanted or planned, it rests instead.

A fact about a run that is not the present one, or that comes after SessionEnded, records nothing unless its row says otherwise.

## Commands
`?` is recorded only where the state asks for it, `*` once for each.

| Command | From | Carries | Records | Refused as |
|---|---|---|---|---|
| **OpenSession** | worker (policy); the person's door for a one-off request | what SessionOpened says; the title, if there is one; messages; whether it sleeps, starts with a message, or starts at once; until when a stop may take | SessionOpened, TitleSet?, MessageTaken*, StartWanted?. If it is open already: only the messages it lacks, and StopAsked if it is to sleep and a run lives | SessionIsOver |
| **TakeMessage** | worker (policy) | the message | MessageTaken, TitleWanted?, then StartWanted?; if it may wake while a run ends: StartAwaited, and RunnerLost if that run could not be settled | SessionIsOver, TooMuchWaiting |
| **StartSession** | worker (policy): a resume, the person's yes, a store set aside | why; the person's yes, if there is one; whether it may start without what is missing | StartWanted; while a run still ends or is settled: StartAwaited; while one could not be settled: StartAwaited and RunnerLost, to try that again | InUse, SessionIsOver |
| **StopSession** | worker (policy) | until when it may take | StopAsked | SessionIsOver |
| **ClearSession** | worker (policy) | | ClearAsked; with no run at once SessionEnded; with one that could not be settled also RunnerLost, to try that again | SessionIsOver |
| **EndSession** | worker (policy), when it closes, and again while it waits | until when it may take | EndAsked; with no run at once SessionEnded; with one that could not be settled also RunnerLost, to try that again | SessionIsOver |
| **Retitle** | the person's door | the title, or none for a new one; whether a model is set for titles | TitleSet, or TitleWanted | NoModelForTitles, SessionIsOver |

## Facts

| Fact | From | Carries | Records |
|---|---|---|---|
| **RecordStartMade** | reactor `start-maker` | the run it is for, and everything of StartReady that comes from the files | StartReady, TitleWanted?; nothing if that start is no longer wanted |
| **RecordStartRefused** | reactor `start-maker` | the run, why, what to do, and what the person's yes would allow | StartRefused; for a one-off request also SessionEnded |
| **RecordRunnerStarted** | reactor `runner-processes` | run, process with its start time | RunnerStarted; nothing once the runner has connected |
| **RecordRunnerConnected** | the runner, when it connects and its protocol fits | run, process | RunnerConnected; nothing if that run was lost |
| **RecordRunTakenOver** | run (policy), after a typed clear | run, process, the program's id, the guidance that the run holds, by content id; what SessionOpened says | SessionOpened if it is not open, RunTakenOver |
| **RecordMessagesHeld** | run (policy) | run, ids of messages that the conversation holds and has answered | MessagesSettled |
| **RecordAgentStarted** | run (policy) | run, the program's id for the conversation | AgentStarted |
| **RecordTurnStarted** | run (policy) | run, turn, the ids it took, what the person typed, when | TurnStarted |
| **RecordTurnEnded** | run (policy) | run, turn, how: completed, interrupted by the person, cut, or stopped by a limit; the ids it settles, text, whether it goes on by itself, when | TurnEnded, once for each turn |
| **RecordLimitWaiting** | run (policy) | run, until when | LimitWaiting |
| **RecordStopTaken**, **RecordClearTaken** | run (policy) | run | StopTaken, ClearTaken |
| **RecordAsked** | run (policy) | run, call, tool, input, options, when, until when | AskRaised |
| **RecordAskAnswered** | the person's door, from what the inbox shows | call, option, who | AskAnswered; nothing if the ask is over or answered already, and the door says how and when from the inbox |
| **RecordAskEnded** | run (policy) | run, call, how, option, when | AskEnded |
| **RecordRunEnded** | run (policy); the runner itself, when its store takes nothing or cannot be read; reactor `runner-processes` when no process could be started | run, how and with what code or signal, the run that goes on after a typed clear, whether the store is damaged and what cannot be read, until when a limit holds, which server differs, ids handed over and not answered, whether they were cut on purpose, the one that was on its way, when | RunEnded, AskEnded*, then one of: StartWanted, RestartPlanned, SessionGivenUp, StartRefused, SessionEnded, nothing |
| **RecordNotSettled** | the runner that settles | run, why: the old agent still runs and cannot be ended, and where | SessionGivenUp |
| **RecordRunnerGone** | the daemon's look at the runner's lock | run | RunnerLost; the third time for one run: SessionGivenUp |
| **RecordTitle** | run (policy), from the program; the short run that asks a model | title, from whom | TitleSet; nothing if one was set by hand |
| **RecordTitleCalled**, **RecordTitleFailed** | the short run that asks a model | the try, and until when it may take; why, and when to try again or never | TitleCalled; TitleFailed |
| **RecordGuidanceMade** | reactor `start-maker`, after a typed clear | run, the present guidance that the run does not have, or none | GuidanceReady |
| an alarm: `runner`, `restart`, `title` | angzarr's scheduler | which one | `runner`: RunnerEndWanted, or StartRefused if nothing came of a start; `restart`: StartWanted; `title`: TitleWanted; nothing if it no longer counts |

## Events

| Event | Carries | What the fold does with it | Who acts on it |
|---|---|---|---|
| **SessionOpened** | worker or none, kind, role, orchestrator and whether that one's agent is in a container, project, folder and whether it is the worker's own, branch; program, model, effort, permissions and which of them a project gave, or none before its first start; the person's yes; whether it may start without what is missing; whether it sleeps; the run that goes on in it after a typed clear, or none | sets them. With a run: phase "live" with that one | |
| **MessageTaken** | the message; for the policy the present run, if it is to have it now: from StartReady on, and not while guidance is being made or the run ends | adds it to what is owed; if it may wake: sleeps no more | run |
| **StartWanted** | run, why; for the reactor, which knows nothing else: what SessionOpened said, the four of the first start, the yes, whether it may start without what is missing; whether it goes on with a conversation, and with a cut turn; until when | phase "making"; nothing is planned any more; sleeps no more; keeps the yes and what may be missing. By a person or a message: no ends in a row | `start-maker`; alarm `runner` |
| **StartAwaited** | why; the yes; whether it may start without what is missing | keeps them; starts as soon as the run has ended; sleeps no more | |
| **StartReady** | run, the launch (below), until when the runner has to connect | phase "ready", or "live" if the runner is there already; keeps the waiting times, whether titles are asked for, and program, model, effort and permissions if it had none; **not** the text. The messages listed count as sent to that run | `runner-processes` for a child; run; worker; alarm `runner` |
| **StartRefused** | run, why, what to do, what a yes would allow | phase "resting"; sleeps; no ends in a row | worker |
| **RunnerStarted** | process | keeps it | |
| **RunnerConnected** | process | keeps it; from "ready": phase "live" | |
| **RunTakenOver** | run, process, the program's id; for the reactor: role, kind, orchestrator, project, folder, and the guidance the run holds, by content id | phase "live" with that run; a start that was being made is void; guidance is being made: messages wait for it | `start-maker` |
| **GuidanceReady** | run, the items, or none; for the policy: the messages owed, whole | guidance is made; those messages count as sent to that run | run: the guidance first, then the messages |
| **AgentStarted** | the program's id | keeps it, to go on with | |
| **MessagesSettled** | ids | takes them off; if nothing is owed any more: no ends in a row | |
| **TurnStarted** | turn, ids, what the person typed, when | a turn runs. With a message that was not given before: no ends in a row. Without a first message: keeps the beginning of what was typed, for a title | |
| **TurnEnded** | turn, how, the ids it settles, text, whether it goes on, when | takes those ids off. *Completed or interrupted:* no ends in a row; no turn runs, unless it goes on. *Cut, or stopped by a limit:* it settles nothing, the ends in a row stay, and a turn counts as cut until the next one starts. Keeps the turn's number, **not** the text | |
| **LimitWaiting** | until when | waits for a limit, until the next turn | |
| **StopAsked** | run, or none if none lives; until when | sleeps; the yes and "without what is missing" are over; nothing is planned or awaited any more; no turn counts as cut; a start that is being made is void; phase "resting" without a run | run; alarms |
| **StopTaken** | nothing | the stop was taken; the time for it still counts. The person's command waits for this one | |
| **ClearAsked** | run | ends with its run, as cleared | run |
| **ClearTaken** | nothing | the clear was taken. The person's command waits for this one | |
| **EndAsked** | run, until when | ends with its run, as closed | run; alarm `runner` |
| **RunnerEndWanted** | run, process, why: did not connect, did not stop, does not settle | phase "ending" | `runner-processes` |
| **RunnerLost** | run, until when it has to be settled | phase "settling"; one more for this run | `runner-processes`: a runner that settles; alarm `runner` |
| **RunEnded** | how, code or signal, the cause as judged, when; ids that are settled (cut on purpose), ids that are owed again; for the worker: a damaged store, and what cannot be read | no run; settled ones off, the others marked "given before"; one more end in a row by this cause, the first keeps its time. The one that was on its way counts as never given. While it sleeps, or with a damaged store: rests, nothing is planned, and no turn counts as cut | worker, if the store is damaged |
| **RestartPlanned** | when | due then | alarm `restart` |
| **SessionGivenUp** | for the worker: run, since when, how many tries, the last cause; or why a run could not be settled, and where its agent still runs | sleeps; no ends in a row; phase "resting", but a run that is not settled stays the present one, and nothing starts before it has ended | worker |
| **SessionEnded** | how; for the worker: the messages that were never handed over, with text; the run that goes on in the next session after a typed clear | over: every later command is refused | worker |
| **AskRaised** | call, tool, input, options, when, until when | an open ask, without its input | |
| **AskAnswered** | run, call, option, who | answered, not yet confirmed | run |
| **AskEnded** | call, how, option, when | keeps how and when until the next run | |
| **TitleWanted** | the beginning of the first message, or of what the person typed | a title is wanted; one set by hand counts no more | `runner-processes` |
| **TitleCalled** | until when | asked: the model is not asked again for this try; failed if nothing has come by then | alarm `title` |
| **TitleSet** | title; from the person, the program or ctxloom | keeps both | |
| **TitleFailed** | why; when again, or never | due then, or wanted no more | alarm `title` |

### The fold, step by step
A child is written to, its agent crashes once in a turn, and goes on. Each event says only what is new; the right side is what has added up.

| Recorded | Owed | Run | Ends in a row | Planned |
|---|---|---|---|---|
| SessionOpened, MessageTaken m1, StartWanted `.1` | m1 | `.1` making | 0 | |
| StartReady, RunnerStarted, RunnerConnected, AgentStarted | m1 | `.1` live | 0 | |
| TurnStarted m1 | m1 | `.1` live, in a turn | 0 | |
| RunnerLost, TurnEnded (cut, with its text) | m1 | `.1` settling, turn cut | 0 | |
| RunEnded (m1 owed again), RestartPlanned | m1, given before | none | 1 crash, since 09:14 | restart |
| StartWanted `.2` by the alarm | m1, given before | `.2` making | 1 crash, since 09:14 | |
| StartReady, RunnerConnected, AgentStarted, TurnStarted m1 | m1, given before | `.2` live, in a turn | 1 crash, since 09:14 | |
| TurnEnded m1, completed | none | `.2` live | 0 | |

So RestartPlanned does not count tries, and TurnEnded does not name its run: whoever folds the stream has them. **Giving up needs no alarm:** it is decided when a run ends in a crash and the next try would fall at or after the end of the time. A session whose agent works is therefore never given up.

**What the end of a run leads to** `[inferred]`, the first that fits: a clear, a close, or a one-off request: the session ends. A damaged store: rest. It still sleeps after a stop: rest. A start awaited, a new version of ctxloom, or a server that differs, three times at most: a new start at once. A limit: a start planned for its time. Else, if a message is owed or a turn was cut: a start planned after a growing wait, or given up. Else rest: an agent that was idle has nothing to go on with. What the session itself knows of a stop counts more than what a killed run could say.

**A clear forgets what was cut.** Messages that no agent has seen go to the next session, also one that was on its way.

### What StartReady holds
The one large event, and on purpose: it is the launch itself, and the run that is to begin has no earlier event to know anything from.

| | From |
|---|---|
| run, why, kind, worker, orchestrator, role, project, folder, branch | the session |
| the program's id to go on with, or none | the session |
| the messages that are owed, whole; which were given before | the session, at the moment it records |
| guidance, commands, skills, hooks and denied tools, whole, each with its content id, those of companions like all others; what a child is told | `start-maker` |
| program, model, effort, permissions, and which of them a project gave; whether it goes on with a cut turn | `start-maker` |
| whether the program makes titles by itself, and whether a model is set for them | `start-maker` |
| where it runs: on the host, or in which image, with which folders, ports and sites; which kind of login, never the login | `start-maker` |
| waiting times; what is said to the person because something is missing | `start-maker` |
| servers by name and content id only | `start-maker` |

An entry of a server can hold a secret, so no event holds one: the runner reads it from the files, or asks the companion that brought it once more, and compares it by its id. If it differs, the run ends and a new start is wanted, three times at most.

## What is folded into lists
| Projection | Folds | Shows |
|---|---|---|
| `session-list` | openings, starts, connections, turns, ends, stops, plans, limits, titles | what a session does now: works, idle, waits for an answer, for a limit or for its next try; the command that lists workers joins it with `worker-list` by the present session |
| `transcript` | MessageTaken, TurnStarted, TurnEnded, RunEnded, SessionEnded | what was said and typed, in the order in which it happened |
| `inbox`, one for all domains (Asks) | AskRaised, AskAnswered, AskEnded, RunEnded, SessionEnded, TitleSet; StartReady, if something is missing | the asks that wait for the person; what a worker goes on without |

## What goes out to another domain
Each row is a policy of the daemon that follows `session`. It sees the event alone.

| Policy | Event here | becomes | in | If it is refused |
|---|---|---|---|---|
| `ToWorker` | StartReady | fact RecordWorkerSetUp: run, program, model, effort, permissions, which of them a project gave, where it runs | worker | cannot be; recorded if it is news |
| | RunEnded with a damaged store | fact RecordStoreDamaged | worker | |
| | StartRefused | fact RecordStartRefused | worker | |
| | SessionGivenUp | fact RecordSessionGivenUp | worker | |
| | SessionEnded | fact RecordSessionEnded | worker | |
| `ToRun` | StartReady | command BeginRun, with all of it | run | nothing: it has begun, or is over |
| | MessageTaken with a run | command PostMessage | run | nothing: the session still owes the message, and the run's end follows |
| | GuidanceReady | command PostMessage: the guidance, then each message it names | run | the same |
| | ClearAsked | command ClearRun | run | nothing |
| | AskAnswered | fact RecordAskAnswered | run | cannot be; if it comes too late, the run says how the ask ended |
| `StopToRun` | StopAsked with a run, EndAsked | command StopRun | run | nothing |

For a one-off request `ToWorker` sends nothing. The stop has a policy of its own, because one that waits for a full or busy runner holds back everything behind it. All that goes to a run crosses to the runner over gRPC.

**A run that is gone holds nothing back.** All runs of a session stand in one stream, and a policy goes on to the next event only when the last one was answered. So where no runner is connected, the daemon's side of the connection looks whether the run's end is on record or a later run is the present one; then it answers that the run is over. Only a run that has not ended is waited for.

`Alarms` follows the same events and sets or cancels angzarr's alarms; they come back to the same session. After a start of the daemon runners get a short time to connect before `runner` counts.

## Its reactors
| Reactor | On | Does outside | Why neither a policy nor the aggregate can | Asked twice, or killed |
|---|---|---|---|---|
| `start-maker` | StartWanted; RunTakenOver, for the present guidance, and always with an answer | reads library, settings and trust, asks the companions; judges the role; puts the text together | both see no files | reads again; the first result counts |
| `runner-processes` | StartReady of a child, RunnerLost, TitleWanted; RunnerEndWanted | starts one process, or ends one | a run lives inside its runner: it cannot start itself, and one that hangs cannot end itself | a second process finds the runner's lock taken and leaves; ending twice does nothing |

**A runner that settles** is told so when it is started. It begins nothing and answers that the run is over; it ends an agent that was left over, tells what was not told, with the text of a cut turn as the program's own record has it, and records the end of the run, also of one that never began. If it cannot open the store it still tells the end, and that the store is damaged; if the old agent cannot be ended, it says so, and nothing starts until the person resumes and that agent has gone. Then the session's fold has the end last.

Looking whether a runner's lock is free is no reactor: it follows no event and changes nothing. It reports a fact. It looks at every run that is ready, live, ending or settling.

## How it flows
Each line is one step: who acts on what, where it goes, what is recorded there. A name in brackets is a command; `policy` and `reactor` name the event they act on. Wherever something has a time to be done by, `Alarms` sets the alarm; the flows leave that out.

**A child's first start**
```
its orchestrator's tool  (OpenChild)           -> worker P   ChildWanted
policy Family            ChildWanted           -> worker C   WorkerOpened, MessageAccepted, TreeWanted
reactor worker-folders   TreeWanted            -> worker C   TreeMade, SessionWanted
policy ToSession         SessionWanted         -> session    SessionOpened, MessageTaken, StartWanted
reactor start-maker      StartWanted           -> session    StartReady            with the whole launch
  three send something on from StartReady, in no order:
  reactor runner-processes  starts the runner  -> session    RunnerStarted
  policy ToWorker                              -> worker C   WorkerSetUp
  policy ToRun           waits for the runner  -> run        RunBegun
the runner connects                            -> session    RunnerConnected
reactor prepare          RunBegun              -> run        RunPrepared
reactor start            RunPrepared           -> run        AgentStarted, MessageHandedOver
policy ToDaemon          AgentStarted          -> session    AgentStarted          what a restart goes on with
reactor feed             MessageHandedOver     -> run        MessageGiven
the agent's program                            -> run        TurnStarted ... TurnEnded
policy ToDaemon          each of both          -> session    TurnStarted ... TurnEnded     nothing is owed
```

**A message to an agent that works**
```
from an agent:           its tool, by its run  -> its worker MessageSent
  policy Family          MessageSent           -> worker     MessageAccepted
from the person:         (SendToWorker)        -> worker     MessageAccepted
policy ToSession         MessageAccepted       -> session    MessageTaken
policy ToRun             MessageTaken          -> run        MessagePosted         waits for the turn's end
the agent's program      the turn has ended    -> run        TurnEnded, MessageHandedOver
reactor feed             MessageHandedOver     -> run        MessageGiven
the agent's program                            -> run        TurnStarted ... TurnEnded
policy ToDaemon                                -> session    TurnStarted ... TurnEnded     nothing is owed
```

**The runner is killed in a turn**
```
the daemon finds the lock free                 -> session    RunnerLost
reactor runner-processes RunnerLost            starts a runner that settles
the runner that settles                        -> run        TurnEnded (cut), RunEnded
policy ToDaemon                                -> session    TurnEnded (cut), RunEnded, RestartPlanned
alarm restart                                  -> session    StartWanted           on as above, with what is owed
```
Again and again: each RunEnded finds one more end in a row, and the wait grows. When the next try would fall after the time:
```
policy ToDaemon          RunEnded              -> session    RunEnded, SessionGivenUp
policy ToWorker          SessionGivenUp        -> worker     WorkerGivenUp         the inbox shows it
policy Family            WorkerGivenUp         -> worker P   MessageAccepted       its agent is told
```

**A usage limit that the program does not wait out**
```
the agent's program                            -> run        TurnEnded (limit)
the runner               (EndRun)              -> run        EndAsked, EndDue
reactor stop             EndDue: ends the program -> run     RunEnded              until when
policy ToDaemon                                -> session    TurnEnded, RunEnded, RestartPlanned   for that time
```

**The agent asks for permission**
```
the agent's program      (AskPermission)       -> run        AskRaised
policy ToDaemon          AskRaised             -> session    AskRaised
projector inbox          folds it; the person reads it and answers
the application          RecordAskAnswered     -> session    AskAnswered
policy ToRun             AskAnswered           -> run        AskEnded              the program goes on
policy ToDaemon          AskEnded              -> session    AskEnded              the inbox closes the entry
```

**A child that needs the person's yes to run on the host**
```
reactor start-maker      StartWanted           -> session    StartRefused          a yes would allow it
policy ToWorker          StartRefused          -> worker     PersonAsked           the inbox shows it
policy Family            PersonAsked           -> worker P   MessageAccepted       its agent knows that it waits
yes: the application     RecordPersonAnswered  -> worker     PersonAnswered, MessagesPassedOn
     policy ToSession    PersonAnswered        -> session    StartWanted           with the yes
no, or no answer in time                       -> worker     PersonAnswered, WorkerNotStarted
     policy Family       WorkerNotStarted      -> worker P   MessageAccepted
```

**A stop, and at once a new order**
```
person                   (StopWorker)          -> worker     WorkerStopped
policy ToSession         WorkerStopped         -> session    StopAsked             it sleeps
policy StopToRun         StopAsked             -> run        StopAsked
policy ToDaemon          StopAsked             -> session    StopTaken             the command returns
person                   (SendToWorker)        -> worker     MessageAccepted       it may wake
policy ToSession         MessageAccepted       -> session    MessageTaken, StartAwaited
reactor stop             ends the program      -> run        TurnEnded (cut), RunEnded
policy ToDaemon                                -> session    TurnEnded, RunEnded, StartWanted
```
Without the new order the last line ends with RunEnded: it rests.

**A clear**
```
person or orchestrator   (ClearWorker)         -> worker     ClearAsked            messages are held from here on
policy ToSession         ClearAsked            -> session 1  ClearAsked
policy ToRun             ClearAsked            -> run        ClearAsked            nothing more is handed over
policy ToDaemon          ClearAsked            -> session 1  ClearTaken            the command returns
the agent's program      the turn has ended    -> run        TurnEnded, EndDue     without a turn: EndDue at once
reactor stop             EndDue                -> run        RunEnded
policy ToDaemon          RunEnded              -> session 1  RunEnded, SessionEnded
policy ToWorker          SessionEnded          -> worker     SessionWanted 2       with what was held
policy ToSession         SessionWanted         -> session 2  SessionOpened         a start only with a message
```

**A clear that the person types at the agent's terminal**
```
the runner sees it                             -> run 1.1    RunEnded              names 2.1, which goes on
the runner               (BeginRun)            -> run 2.1    RunBegun              the same process; no messages
policy ToDaemon, of each run; in either order:
  RunEnded                                     -> session 1  RunEnded, SessionEnded     names 2.1
    policy ToWorker      SessionEnded          -> worker     SessionWanted 2       names 2.1, with what was never given
    policy ToSession     SessionWanted         -> session 2  SessionOpened, or only the messages
  RunBegun                                     -> session 2  SessionOpened?, RunTakenOver
    reactor start-maker  RunTakenOver          -> session 2  GuidanceReady         with the messages owed
    policy ToRun         GuidanceReady         -> run 2.1    the guidance, then the messages
```

**A close**
```
person or orchestrator   (CloseWorker)         -> worker     CloseAsked
policy Family            for each child        -> child      the same there; at its end:
policy Family            TreeEnded             -> worker     ChildClosed; the last one: SessionEndWanted
policy ToSession         SessionEndWanted      -> session    EndAsked
policy StopToRun         EndAsked              -> run        StopAsked ... RunEnded
policy ToDaemon          RunEnded              -> session    RunEnded, SessionEnded
policy ToWorker          SessionEnded          -> worker     WorkerClosed
reactor worker-folders   WorkerClosed          -> worker     TreeEnded             removed, or kept and why
```

**The same thing twice.** A command or fact that is sent again has the id of the first and records nothing; its answer is the first one's. A reactor that is asked again looks first whether it is done. An agent is never fed by a repeat: `feed` acts only in the process that began the run.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| Whether a session is a domain of its own | Yes | One aggregate with the worker, as it was built first; one for each life of the agent | A clear is an end: what comes later is refused, and nothing has to be compared with a number. Accepted: a message takes one step more |
| What belongs to the worker because it outlives a clear | That it is stopped; program, model, effort and permissions of its opening; a damaged run store; the person's yes for a child on the host | In the session, which then loses them at every clear | Each thing lies where its end is its own end |
| Who starts the agent again after a crash | The session | The worker | A crash does not end the conversation, and the crashes in a row are counted in it |
| Who holds a message until it is answered | The worker, which lends it to the session: it holds what no session may take, the session holds what it was given until that is answered, and at its end gives back what was never handed over | The worker alone; the session alone | Whoever starts the agent must know what to give it, and a message that was never given outlives a clear. Accepted: the text of a message is stored with worker, session and run |
| Whether a one-off request has a session | Yes, one without a worker; its session and its run are recorded and removed by age | Only the run, with a second way to judge a start | Every start is judged in one place. Accepted: one short stream more |
| When a child is given up | When a run ends in a crash and the next try would fall at or after the end of the time `[inferred]` | By an alarm at that time | An alarm can meet an agent that works. Accepted: up to one wait, at most 5 minutes, early |
| What a message does while a restart is planned | It waits for it; a resume starts at once `[inferred]` | It starts at once | Each message would run into the same limit or fault |

## Open Questions & Future Decisions
1. How often a snapshot is taken: a command reads the events since the last one, and with a start of 65 KB each a night of crashes holds close to 300 starts.
2. How large a start may be. A single text is limited to 512 KiB today, and what crosses to the runner to 64 MiB.
3. How guidance that changes while a run lives is noticed, and by whom it is put together; after a typed clear it is `start-maker`.
4. How the sender learns that its message was given in a less urgent way than asked for.
5. What a short run is recorded as that only asks a model for a title: it has no session, and TitleCalled stands for it.
