---
parent: high-level-design
prefix: SESSION
---
# Sessions

One conversation with an agent, through crashes, limits, upgrades and resumes. A clear ends it, and so does the close of its worker. Its aggregate lives in the daemon.

What is written here follows the owner's cut into domains (29 December 2026). The single messages are proposed and stand as `[inferred]` as a whole until the owner has confirmed the page.

## Its name and its life
A session is `<worker>.<number>`, such as `brisk-copper-moth.2`, and the worker gives the number; its runs are `brisk-copper-moth.2.1`, `.2.2`. A one-off request has a session without a worker, named by its call.

```mermaid
stateDiagram-v2
  [*] --> Idle: SessionOpened
  Idle --> Making: StartWanted
  Making --> Ready: StartReady
  Making --> Idle: StartRefused
  Ready --> Live: RunnerConnected
  Live --> Settling: RunnerLost
  Settling --> Waiting: RunEnded, RestartDue
  Live --> Waiting: RunEnded, RestartDue
  Waiting --> Making: alarm
  Waiting --> GivenUp: SessionGivenUp
  GivenUp --> Making: message of the person or the orchestrator, resume
  Live --> Idle: RunEnded, nothing owed or stopped
  Idle --> [*]: SessionEnded
  Live --> [*]: RunEnded, SessionEnded
```

## What it decides
Whether a run is wanted now, and what it is given; what is still owed to the agent when a run has ended; when to try again and when to give up; when a stop has taken too long; whether an answer to an ask still counts; its title.

**It holds in mind:** what its worker is (kind, role, orchestrator, folder; they never change) · the program's own id for the conversation · messages that are owed, with their text · the present start and run: number, phase, process, protocol · a stop, a clear or an end that is waited for · crashes in a row and since when · what is due and when · open asks · its title. **Not** the text of a start and not the text of finished turns: those stand in the events, and the fold passes over them, so that they are not read again at every step.

## Commands
`?` is recorded only where the state asks for it, `*` once for each.

| Command | From | Carries | Records | Refused as |
|---|---|---|---|---|
| **OpenSession** | worker (policy); the person's door for a one-off request | session, worker or none, kind, role, orchestrator, project, folder and branch, title, messages, whether it is stopped | SessionOpened, MessageTaken*, TitleWanted?, StartWanted? If the session is open already: only the messages that it lacks | |
| **TakeMessage** | worker (policy) | the message: id, text, urgency, who sent it | MessageTaken, TitleWanted?, StartWanted? | SessionIsOver, TooMuchWaiting |
| **ResumeSession** | the person's door | who asks | StartWanted | InUse (since when, how started), SessionIsOver |
| **StopSession** | worker (policy) | who asks, until when it may take | SessionStopped, StopWanted? | SessionIsOver |
| **ClearSession** | worker (policy) | who asks | ClearWanted, or with no run at once SessionEnded | SessionIsOver |
| **EndSession** | worker (policy), when it closes | until when it may take | EndWanted, StopWanted; or with no run at once SessionEnded | |
| **AnswerAsk** | the person's door | call, option, who answers | AskAnswered | NoSuchAsk, AskOver, NotAnOption, AskTaken, NotThePerson |
| **Retitle** | the person's door | title, or none for a new one | TitleSet, or TitleWanted | NoModelForTitles |
| **DismissEntry** | the person's door | the inbox entry | EntryDismissed | |

## Facts

| Fact | From | Carries | Records |
|---|---|---|---|
| **RecordStartMade** | reactor `start-maker` | the start it is for, and everything of StartReady that comes from the files | StartReady; nothing if that start is no longer wanted |
| **RecordStartRefused** | reactor `start-maker` | the start, why, what to do | StartRefused |
| **RecordRunnerStarted** | reactor `runner-processes` | run, process | RunnerStarted |
| **RecordRunnerConnected** | the runner, when it connects | run, process, protocol | RunnerConnected |
| **RecordRunTakenOver** | run (policy), after a typed clear | run, what SessionOpened holds, the program's id | SessionOpened if it is not open, RunTakenOver |
| **RecordAgentStarted** | run (policy) | run, the program's id for the conversation, process | AgentStarted |
| **RecordTurnDone** | run (policy) | run, turn, the messages it answers, how it ended, its text, when | TurnDone, once for each turn |
| **RecordMessageRefused** | run (policy) | run, message, why | MessageNotGiven |
| **RecordLimitWaiting** | run (policy) | run, until when | LimitWaiting |
| **RecordStopTaken**, **RecordClearTaken** | run (policy) | run, when | StopTaken, ClearTaken |
| **RecordAsked** | run (policy) | run, call, tool, input, options, when, until when | AskRaised |
| **RecordAskEnded** | run (policy) | run, call, how, option, when | AskEnded |
| **RecordRunEnded** | run (policy); the runner itself when its store takes nothing; reactor `runner-processes` when no process could be started | run, how and with what code or signal, until when a limit holds, which messages the agent was given and has not answered, when | RunEnded, MessagesOwedAgain?, AskEnded*, then one of: StartWanted, RestartDue and GiveUpDue, SessionGivenUp, StartRefused, SessionEnded, nothing |
| **RecordRunnerGone** | the daemon's look at the runner's lock | run | RunnerLost |
| **RecordRunDamaged** | the runner that opens a lost run's store | run, what cannot be read | RunDamaged, and what RecordRunEnded records for a loss |
| **RecordTitleCalled**, **RecordTitle**, **RecordTitleFailed** | the short run that asks for a title | the try; the title; why and when to try again | TitleCalled; TitleSet; TitleFailed, TitleRetryDue? |
| an alarm: `start`, `stop`, `restart`, `give-up`, `title` | angzarr's scheduler | which one | StartOverdue; StopOverdue; StartWanted; SessionGivenUp; TitleWanted; nothing if it no longer counts |

## Events

| Event | Says | Who acts on it |
|---|---|---|
| **SessionOpened** | what OpenSession carried, without the messages | |
| **MessageTaken** | the message with its text; the run that lives, or none | run |
| **StartWanted** | run, why, what the reactor needs to judge: role, project, folder, what the session was opened with | `start-maker` |
| **StartReady** | **everything for the launch**, below; until when the runner has to connect | `runner-processes` for a child; run; alarm `start` |
| **StartRefused** | run, why, what to do | worker; inbox |
| **RunnerStarted** | run, process | |
| **StartOverdue** | run, process if known: nobody connected | `runner-processes` |
| **RunnerConnected** | run, process, protocol, when | |
| **RunTakenOver** | run, the program's id: a run that a typed clear began lives in this session | |
| **AgentStarted** | run, the program's id, process | |
| **TurnDone** | run, turn, messages, how, text, when. These messages are no longer owed | |
| **MessageNotGiven** | message, why: the agent's program refused it, and it is no longer owed | inbox |
| **LimitWaiting** | run, until when | |
| **SessionStopped** | who asked. Cancels what is due, and starts nothing | alarms |
| **StopWanted** | run, who asked, until when | run; alarm `stop` |
| **StopTaken** | run, when. The person's stop is answered now | |
| **StopOverdue** | run, process | `runner-processes` |
| **ClearWanted** | run, who asked | run |
| **ClearTaken** | run, when. The person's clear is answered now | |
| **EndWanted** | the session ends with its run | |
| **RunnerLost** | run, which try | `runner-processes`: a runner for what was not told |
| **RunDamaged** | run, what cannot be read | inbox |
| **RunEnded** | run, how, code or signal, cause, when | alarms |
| **MessagesOwedAgain** | which messages the next run is given, and which of them were given before or were cut. Recorded, so that a later version does not work it out differently | |
| **RestartDue**, **GiveUpDue** | when, how many tries | alarms `restart`, `give-up` |
| **SessionGivenUp** | after how long, how many tries, the last cause | worker; inbox |
| **SessionEnded** | how (cleared, cleared by typing, closed), the messages still owed, whether it was stopped | worker |
| **AskRaised** | run, call, tool, input, options, when, until when | inbox |
| **AskAnswered** | run, call, option, who, when | run |
| **AskEnded** | run, call, how, option, when | |
| **TitleWanted** | which try, the text to make it of | `runner-processes` |
| **TitleCalled** | which try; recorded before the model is asked, so that it is not asked twice | |
| **TitleRetryDue** | which try, when | alarm `title` |
| **TitleSet**, **TitleFailed** | the title and whether by hand; why | |
| **EntryDismissed** | the entry, when | |

### What StartReady holds
| | From |
|---|---|
| run, why, kind, worker, orchestrator, role, project, folder | the session |
| the program's id to go on with, or none | the session |
| the messages that are owed, with text; which were given before, and which were cut | the session, at the moment it records |
| guidance, commands, skills, hooks and denied tools, whole, each with its content id; what a child is told | `start-maker` |
| program, model, effort, permissions; waiting times; notices for the person | `start-maker` |
| servers and companions by name and content id only | `start-maker` |

An entry of a server can hold a secret, so no event holds one: the runner reads it from the files and compares it by its id. What companions bring, the runner asks them for.

## What goes out to another domain
Each row is a policy of the daemon that follows `session`. It sees the event alone.

| Policy | Event here | becomes | in | If it is refused |
|---|---|---|---|---|
| `ToWorker` | SessionEnded | fact RecordSessionEnded | worker | cannot be |
| | SessionGivenUp | fact RecordSessionGivenUp | worker | |
| | StartRefused | fact RecordStartRefused | worker | |
| `ToRun` | StartReady | command BeginRun, with all of it | run | nothing: it has begun already |
| | MessageTaken, with a run | command PostMessage | run | nothing: the session still owes the message, and the run's end follows |
| | ClearWanted | command ClearRun | run | nothing |
| | AskAnswered | command AnswerPermission | run | nothing: how the ask ended is told by the run |
| `StopToRun` | StopWanted | command StopRun | run | nothing |

For a one-off request `ToWorker` sends nothing. The stop has a policy of its own, because one that waits for a full or busy runner holds back everything behind it. All that goes to a run crosses to the runner over gRPC.

`Alarms` follows the same events and sets or cancels angzarr's alarms; they come back to the same session.

## Its reactors
| Reactor | On | Does outside | Why neither a policy nor the aggregate can | Asked twice, or killed |
|---|---|---|---|---|
| `start-maker` | StartWanted | reads library, settings and trust; judges the role; puts the text together | both see no files | reads again; the first result counts |
| `runner-processes` | StartReady of a child, RunnerLost, TitleWanted; StopOverdue, StartOverdue | starts one process, or ends one | a run lives inside its runner: it cannot start itself, and one that hangs cannot end itself | a second process finds the runner's lock taken and leaves; ending twice does nothing |

Looking whether a runner's lock is free is no reactor: it follows no event and changes nothing. It reports a fact.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| Whether a session is a domain of its own | Yes | One aggregate with the worker, as it was built first; one for each life of the agent | A clear ends it and a worker goes on; a crash ends a run and the session goes on. Accepted: a message takes one step more |
| Who starts the agent again after a crash | The session | The worker | A crash does not end the conversation, and the crashes in a row are counted in it |
| Who holds a message until it is answered | The session `[inferred]` | The worker; both | Whoever starts the agent again must know what to give it, and a start's event could not be complete otherwise. Accepted: the text of a message is stored with worker, session and run |
| Whether the daemon records that the agent was handed a message | No; the run records it, and tells at its end which messages were given and not answered `[inferred]` | One fact for each hand-over, the design until 29 December 2026 | Nobody in the daemon decides anything on it |
| Where resume and the answer to an ask arrive | At the session, straight from the person's door `[inferred]` | At the worker, which passes them on | Only the session can say "in use since" or "too late" |

## Open Questions & Future Decisions
1. After a clear that a person types the program goes on, and the run of the new session begins with what the old one was given. Is guidance that has changed since given then, and by whom?
2. How often a snapshot is taken: a command reads the events since the last one, and with a start of 65 KB each a crash loop makes that large.
3. How large a start may be. A single text is limited to 512 KiB today, and what crosses to the runner to 64 MiB.
4. Asks as a domain of their own, one stream for each entry of the inbox, once there are entries of other kinds.
