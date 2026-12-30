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
| **OpenSession** | worker (policy); the person's door for a one-off request | session, worker or none, kind, role, orchestrator, project, folder and branch, title, messages, whether it is stopped | SessionOpened, TitleSet?, SessionStopped?, MessageTaken*, TitleWanted?, StartWanted? If the session is open already: only the messages that it lacks | |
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

| Event | Carries | What the fold does with it | Who acts on it |
|---|---|---|---|

| **SessionOpened** | worker or none, kind, role, orchestrator, project, folder, branch | sets them, once and for good | |
| **MessageTaken** | id, text, urgency, sender; the run that lives, or none (for the policy) | adds an owed message | run |
| **StartWanted** | run, why; for the reactor: role, project, folder, and from the second start on the program, model, effort and permissions of the first | phase "making"; clears what was due | `start-maker` |
| **StartReady** | run, the launch (below), until when the runner has to connect | phase "ready"; keeps program, model, effort and permissions from the first one; **not** the text | `runner-processes` for a child; run; alarm `start` |
| **StartRefused** | why, what to do | no start; messages stay owed | worker; inbox |
| **RunnerStarted** | process | keeps the process | |
| **StartOverdue** | process, if known | phase "ending" | `runner-processes` |
| **RunnerConnected** | process, protocol | phase "live" | |
| **RunTakenOver** | run, the program's id | phase "live" with that run and id | |
| **AgentStarted** | the program's id | keeps the id, to go on with | |
| **TurnDone** | turn, ids of the messages it answers, how, text, when it ended | takes those messages off; sets the crashes in a row to none; keeps the turn's number; **not** the text | |
| **MessageNotGiven** | id, why | takes that message off | inbox |
| **LimitWaiting** | until when | "waiting for a limit", until the next turn | |
| **SessionStopped** | who asked | stopped; clears what was due | alarms |
| **StopWanted** | run, until when | a stop is waited for | run; alarm `stop` |
| **StopTaken** | nothing | the stop was taken | |
| **StopOverdue** | run, process | phase "ending" | `runner-processes` |
| **ClearWanted** | run, who asked | a clear is waited for | run |
| **ClearTaken** | nothing | the clear was taken | |
| **EndWanted** | nothing | ends with its run | |
| **RunnerLost** | run, which try | phase "settling" | `runner-processes`: a runner for what was not told |
| **RunDamaged** | what cannot be read | | inbox |
| **RunEnded** | how, code or signal, the cause as judged, when it ended | no run; a crash counts one more, and the first one of a row keeps its time | alarms |
| **MessagesOwedAgain** | ids: given before, cut | marks them so; their text is there since MessageTaken | |
| **RestartDue** | when | due then | alarm `restart` |
| **GiveUpDue** | when; once, at the first crash of a row | the end of trying | alarm `give-up` |
| **SessionGivenUp** | for the message to the orchestrator: since when, how many tries, the last cause | given up; nothing is due | worker; inbox |
| **SessionEnded** | how; for the worker: the messages still owed, with text, and whether it was stopped | over: every later command is refused | worker |
| **AskRaised** | call, tool, input, options, when, until when | an open ask, without its input | inbox |
| **AskAnswered** | run, call, option, who | answered, not yet confirmed | run |
| **AskEnded** | call, how, option | takes the ask off | |
| **TitleWanted** | which try, the text to make it of | a title is wanted | `runner-processes` |
| **TitleCalled** | which try | asked; the model is not asked again for this try | |
| **TitleRetryDue** | when | due then | alarm `title` |
| **TitleSet** | title, whether by hand | keeps both | |
| **TitleFailed** | why | no title is wanted any more | |
| **EntryDismissed** | the entry | | |

### The fold, step by step
A child is written to, its agent crashes once, and goes on. Each event says only what is new; the right side is what has added up.

| Recorded | Owed | Run | Crashes in a row | Due |
|---|---|---|---|---|
| SessionOpened, MessageTaken m1, StartWanted `.1` | m1 | `.1` making | 0 | |
| StartReady, RunnerStarted, RunnerConnected, AgentStarted | m1 | `.1` live | 0 | |
| RunnerLost, RunEnded, MessagesOwedAgain m1, RestartDue, GiveUpDue | m1, given before | none | 1 | restart, give up |
| StartWanted `.2` | m1, given before | `.2` making | 1 | give up |
| StartReady, RunnerConnected, AgentStarted | m1, given before | `.2` live | 1 | give up |
| TurnDone m1 | none | `.2` live | 0 | |

So RestartDue does not count tries, TurnDone does not name its run, and AgentStarted does not repeat the role: whoever folds the stream has them.

### What StartReady holds
The one large event, and on purpose: it is the launch itself, and the run that is to begin has no earlier event to know anything from.

| | From |
|---|---|
| run, why, kind, worker, orchestrator, role, project, folder | the session |
| the program's id to go on with, or none | the session |
| the messages that are owed, with text; which were given before, and which were cut | the session, at the moment it records |
| guidance, commands, skills, hooks and denied tools, whole, each with its content id; what a child is told | `start-maker` |
| program, model, effort, permissions; waiting times; notices for the person | `start-maker` |
| servers and companions by name and content id only | `start-maker` |

An entry of a server can hold a secret, so no event holds one: the runner reads it from the files and compares it by its id. What companions bring, the runner asks them for.

## What is folded into lists
| Projection | Folds | Shows |
|---|---|---|
| `session-list` | openings, starts, connections, ends, stops, dues, limits, titles | what a session does now; the command that lists workers joins it with `worker-list` by the present session's name |
| `transcript` | MessageTaken, TurnDone, RunEnded, SessionEnded | what was said, in order of when it happened |
| `inbox` | StartRefused, MessageNotGiven, RunDamaged, SessionGivenUp, AskRaised, AskEnded, EntryDismissed; TurnDone and StartReady, which settle an older entry | what needs the person |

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
