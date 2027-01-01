---
parent: high-level-design
prefix: SESSION
approved: 2026-12-30
---
# Sessions

One conversation with an agent, through crashes, limits, upgrades and resumes. A clear ends it, and so does the close of its worker. Its aggregate lives in the daemon.

The cut into domains is the owner's (29 December 2026). The owner approved this page on 30 December 2026, and on 31 December the mailbox and "finished"; what is marked `[inferred]` he has not confirmed singly.

## Its name and its life
A session is `<worker>.<number>`, such as `brisk-copper-moth.2`; its runs are `brisk-copper-moth.2.1`, `.2.2`. Numbers only go up: the worker gives the next one, and after a clear that a person typed the runner takes it. A one-off request has a session without a worker, named by its call, which ends with its one run.

```mermaid
stateDiagram-v2
  [*] --> Resting: SessionOpened
  Resting --> Making: StartWanted
  Making --> Starting: StartMade
  Making --> Resting: StartRefused, StopAsked
  Starting --> Running: RunStarted
  Starting --> Ending: RunnerEndWanted
  Running --> Ending: RunnerEndWanted
  Starting --> Settling: RunnerLost
  Running --> Settling: RunnerLost
  Ending --> Settling: RunnerLost
  Running --> Decided: RunEnded
  Settling --> Decided: RunEnded
  Decided --> Resting: nothing to do, or SessionGivenUp
  Decided --> Making: StartWanted
  Decided --> Waiting: the next try has a time
  Waiting --> Making: StartWanted, by the alarm
  Decided --> [*]: SessionEnded
  Resting --> [*]: SessionEnded
```

"Decided" is no state: RunEnded and what follows from it are recorded together.

**The session is the memory between runs.** While a run lives, the agent is the run's matter: its turns, asks and limits are recorded there, and the lists, the transcript and the inbox follow `run` for them. The session hears only what changes a decision of its own: that the run has started, how it ended, and whether something was left with it. **It holds no message.** Those are the worker's, which passes them to the run itself (Workers).

## What it decides
Whether a run is wanted now, and with what it is launched; what follows when a run has ended; when to try again and when to give up; when a runner has taken too long; its title. **Not** whether its worker may work at all: stopped, a damaged store and the person's yes are the worker's, since they outlive a clear. That its own last run ended with a store that cannot be read stands in its own record too, and by that it refuses a start, so that none slips through before the worker has heard of it.

**It holds in mind:** what SessionOpened said · the program's own id for the conversation · one yes or no: **the present start was wanted for a message, and no turn has been completed since** · program, model and effort, from its opening or from its first start (permissions are the role's as it is now, at each start, and are kept nowhere) · the person's yes for the host and whether it may start without what is missing, both until a stop · whether it sleeps after a stop, and whether a start waits for the end of a run · the present run: number, phase, process, whether the last one cut a turn, and whether it ended with a store that cannot be read and has not been set aside · what is waited for: a start, a settling, a stop, a clear, an end, since when and until when · ends in a row by cause, and since when · the waiting times of the last start · the words that a title is wanted for · its title · of a one-off request its text, until its start is made. **Not** the text or the id of a message, and not the text of a start or of turns: those of a start and of a title stand in the events, and the fold passes over them.

**What a one-off request asks is no message:** nobody can write to that session, and it has one run. Its text is part of what the session is opened with, goes into its start, and nothing is crossed off; the end of the run ends the session.

**Once more, with only the later end.** StartWanted, StartMade, RunnerLost and TitleCalled can be recorded a second time for the same start, settling or try, when their time begins anew ("When an alarm is overdue"). Then they carry the run or the try and the new end, and nothing else: the fold keeps the new end and counts nothing; `Alarms` sets the alarm; every other policy and reactor does nothing with them. Nothing smaller does it: an alarm that has fired is gone, only an event lets `Alarms` set the next, and the fold needs the new end to know that alarm by.

**The session of a person's own worker is started by a resume only,** never by a message or an alarm: its agent needs her terminal. Where a row below says that a start is wanted or planned, it rests instead.

A fact about a run that is not the present one, or that comes after SessionEnded, records nothing unless its row says otherwise.

## Commands
`?` is recorded only where the state asks for it, `*` once for each.

| Command | From | Carries | Records | Refused as |
|---|---|---|---|---|
| **OpenSession** | worker (policy); the person's door for a one-off request | what SessionOpened says; the title, if there is one; whether it sleeps, starts since a message is owed, or starts at once; until when a stop may take | SessionOpened, TitleSet?, then StopAsked, if it is to sleep and a run goes on in it, or else StartWanted?. If it is open already: StopAsked if it is to sleep and a run lives, else nothing | SessionIsOver |
| **StartSession** | worker (policy): a resume, the person's yes, a message | why; for a message that a run did not take, that run, which is over; the person's yes, if there is one; whether it may start without what is missing | StartWanted; while a run still ends or is settled, or is over and this session has not heard of its end: StartAwaited; while one could not be settled: StartAwaited and RunnerLost, to try that again. For a message while a restart is planned: nothing, it waits for that. For one that a run did not take: nothing if a later run is there, or if the session was given up or stopped | StoreIsDamaged, with the run and what cannot be read: its last run ended with a store that cannot be read, and that has not been set aside; InUse, SessionIsOver |
| **StopSession** | worker (policy) | until when it may take | StopAsked | SessionIsOver |
| **ClearSession** | worker (policy) | | ClearAsked; with no run at once SessionEnded; with one that could not be settled also RunnerLost, to try that again | SessionIsOver |
| **EndSession** | worker (policy), when it closes, and again while it waits | until when it may take; whether as finished | EndAsked, or **Finished** in its place; with no run at once SessionEnded; with one that could not be settled also RunnerLost, to try that again | SessionIsOver |
| **Retitle** | the person's door | the title, or none for a new one, then with the first words of the conversation, which the door reads in the transcript's projection `[inferred]`; whether a model is set for titles | TitleSet, or TitleWanted | NoModelForTitles, SessionIsOver |

## Facts

| Fact | From | Carries | Records |
|---|---|---|---|
| **RecordStartMade** | reactor `start-maker` | the run it is for, and everything of StartMade that comes from the files | StartMade; nothing if that start is no longer wanted |
| **RecordStartRefused** | reactor `start-maker` | the run, why, what to do, and what the person's yes would allow | StartRefused; for a one-off request also SessionEnded |
| **RecordRunTakenOver** | run (policy), after a typed clear | run, the program's id; what SessionOpened says | SessionOpened if it is not open, RunTakenOver |
| **RecordRunStarted** | run (policy) | run, the program's id for the conversation, whether it started empty because the conversation was gone or unreadable | RunStarted, also for a run that was lost meanwhile: then only the id counts |
| **RecordRunEnded** | run (policy); the runner itself, when its store takes nothing or cannot be read; reactor `runner-processes` when no process could be started | run, how and with what code or signal, the run that goes on after a typed clear, whether the store is damaged and what cannot be read, until when a limit holds, which server differs, whether something is left with it, whether a turn was completed in it and whether one was cut, when | RunEnded, then one of: StartWanted, SessionGivenUp, StartRefused, SessionEnded, nothing |
| **RecordStoreSetAside** | worker (policy) | the run whose store it was; whether the worker rests all the same: it is stopped, say, or waits for a yes | StoreSetAside, if it was this session's last run that ended so; and StartWanted, if the worker is a child, does not rest and no run lives or is being started, also in a session that was opened after a clear and has had no run `[inferred]`: a worker of the person's has no command to run in until she resumes it. Both, one of them, or nothing |
| **RecordNotSettled** | the runner that settles | run, why: the old agent still runs and cannot be ended, and where | SessionGivenUp |
| **RecordRunnerGone** | the daemon's look at the runner's lock | run | RunnerLost; the third time for one run: SessionGivenUp |
| **RecordTitle** | run (policy), from the program; the short run that asks a model | title, from whom | TitleSet; nothing if one was set by hand |
| **RecordFirstWords** | run (policy), for every worker and for a one-off request | run, the beginning of what the conversation began with: a message, or what the person typed | TitleWanted?; nothing if there is a title or one is wanted |
| **RecordModelChosen** | run (policy) | run, model, effort | ModelChosen |
| **RecordTitleCalled**, **RecordTitleFailed** | the short run that asks a model | the try, and until when it may take; why, and when to try again or never | TitleCalled; TitleFailed |
| an alarm: `runner`, `restart`, `title` | angzarr's scheduler | which one, and the time it was set for | `runner`, for a start that is being made or has not been reported, and for a run that is being settled, if the alarm comes late and no clear waits ("When an alarm is overdue"): StartWanted, StartMade or RunnerLost once more, with nothing but the run and the later end. Else `runner`: RunnerEndWanted, or StartRefused if nothing came of a start; `restart`: StartWanted; `title`: TitleWanted when a new try is due, TitleFailed with "never" if the model gave no answer in time `[inferred]`, but if that alarm comes late, TitleCalled once more with the later end; nothing if it no longer counts |

## Events

| Event | Carries | What the fold does with it | Who acts on it |
|---|---|---|---|
| **SessionOpened** | worker or none, of a one-off request its text, kind, role, spawned by and whether that one's agent is in a container, project, directory and whether it is the worker's own, branch; program, model and effort, or none before its first start; the person's yes; whether it may start without what is missing; whether it sleeps; the run that goes on in it after a typed clear, or none | sets them. With a run: phase "running" with that one | |
| **StartWanted** | run, why; for the reactor, which knows nothing else: what SessionOpened said, program, model and effort of the first start, the yes, whether it may start without what is missing; whether it goes on with a conversation, and with a cut turn; until when | phase "making"; nothing is planned any more; sleeps no more; keeps the yes and what may be missing; whether it is for a message that no turn has answered. By a person, or by a message that wakes it: no ends in a row; for a message that a run did not take: the ends in a row stay | `start-maker`, the first time; alarm `runner` |
| **StartAwaited** | why, and whether it is for a message that a run did not take; the yes; whether it may start without what is missing | keeps them; starts as soon as the run has ended; sleeps no more | |
| **StartMade** | run, the launch (below), until when the run has to be started, which a worker at a terminal has not: it has no time limit until its program has started, since she may be sitting before a login or a dialog | phase "starting"; keeps the waiting times, whether titles are asked for, and program, model and effort if it had none; **not** the text, and that of a one-off request goes | `runner-processes` for a child; run; worker, all three the first time; alarm `runner` |
| **StartRefused** | run, why, what to do, what a yes would allow | phase "resting"; sleeps; no ends in a row | worker |
| **RunTakenOver** | run, the program's id | phase "running" with that run; a start that was being made is void | worker |
| **RunStarted** | run, the program's id for the conversation; for the policy: whether it started empty because the conversation was gone or unreadable | keeps the id, which is a new one then, to go on with; from "starting": phase "running", and the time for the start is no longer counted, but one set by a stop still is | |
| **ModelChosen** | model, effort; for the policy: run | takes the place of the one of the first start | worker |
| **StopAsked** | run, or none if none lives; until when | sleeps; the yes and "without what is missing" are over; nothing is planned or awaited any more; no turn counts as cut; a start that is being made is void; phase "resting" without a run | run; alarms |
| **ClearAsked** | run | ends with its run, as cleared | run |
| **EndAsked** | run, until when | ends with its run, as closed | run; alarm `runner` |
| **Finished** | run, or none if none lives; until when | ends with its run, as finished. It stands in the place of EndAsked and never beside it | run; alarm `runner`; the lists |
| **RunnerEndWanted** | run, why: did not start, did not stop, does not settle | phase "ending" | `runner-processes` |
| **RunnerLost** | run, until when it has to be settled | phase "settling"; one more for this run | `runner-processes`: a runner that settles, the first time; alarm `runner` |
| **RunEnded** | how, code or signal, the cause as judged, when; whether a turn was cut, but never one that was cut on purpose; when the next try is due, if there is to be one; for the worker: a damaged store, and what cannot be read | no run; one more end in a row by this cause, the first keeps its time; if a turn was completed in that run, it is the first again, and the start for a message is answered. Keeps whether a turn was cut. While it sleeps, or with a damaged store: rests, and nothing is planned; with a damaged store no start is taken until StoreSetAside | worker, if the store is damaged; alarm `restart`; `runner-processes` |
| **StoreSetAside** | run | its last run's store stands in the way of a start no more | |
| **SessionGivenUp** | for the worker: run, since when, how many tries, the last cause; or why a run could not be settled, and where its agent still runs | sleeps; no ends in a row; phase "resting", but a run that is not settled stays the present one, and nothing starts before it has ended | worker |
| **SessionEnded** | how: cleared, closed, finished, or a one-off request that is over; for the worker: the run that goes on in the next session after a typed clear | over: every later command is refused | worker |
| **TitleWanted** | the first words of the conversation | a title is wanted, and keeps those words; one set by hand counts no more | `titles` |
| **TitleCalled** | until when | asked: the model is not asked again for this try; failed if nothing has come by then | alarm `title` |
| **TitleSet** | title; from the person, the program or ctxloom | keeps both | |
| **TitleFailed** | why; when again, or never | due then, or wanted no more | alarm `title` |

### The fold, step by step
A child is written to, its agent crashes once in a turn, and goes on. Each event says only what is new; the right side is what has added up.

| Recorded | Started for a message, no turn completed | Run | Ends in a row | Planned |
|---|---|---|---|---|
| SessionOpened, StartWanted `.1` (a message) | yes | `.1` making | 0 | |
| StartMade, RunStarted | yes | `.1` running | 0 | |
| RunnerLost | yes | `.1` settling | 0 | |
| RunEnded (something is left, a turn was cut, next try at 09:15) | yes | none | 1 crash, since 09:14 | restart |
| StartWanted `.2` by the alarm | yes | `.2` making | 1 crash, since 09:14 | |
| StartMade, RunStarted | yes | `.2` running | 1 crash, since 09:14 | |
| StopAsked, RunEnded (a turn was completed, nothing is left) | no | none | 0 | |

So RunEnded does not count tries: whoever folds the stream has them. That a turn was completed the session learns with the end of the run, and that is early enough: until then it decides nothing by it. **Giving up needs no alarm:** it is decided when a run ends in a crash and the next try would fall at or after the end of the time. A session whose agent works is therefore never given up.

**What the end of a run leads to** `[inferred]`, the first that fits: a clear, a close, or a one-off request: the session ends. A damaged store: rest. It still sleeps after a stop: rest. A start awaited by a person, or by a message that came after a stop and may wake, a new version of ctxloom, or a server that differs: a new start at once, for each of the two three times at most `[inferred]`, then it is refused. A limit: a start planned for its time. Else, if something is owed or a turn was cut: a start planned after a growing wait, or given up. Else rest: an agent that was idle has nothing to go on with. What the session itself knows of a stop counts more than what a killed run could say.

**Something is owed** if the run says that something was left with it, or if a start is awaited for a message that a run did not take, or if the start was for a message and no turn was completed in the run. The last one is what keeps an agent that dies at each start from being started without a pause (WORKER-MAIL-003): such a run ends before its messages have come, and looks as if nothing were owed.

**A clear forgets what was cut.** What is still owed stays with the worker, and the run of the next session gets it, also a message that was on its way.

### What StartMade holds
The one large event, and on purpose: it is the launch itself, and the run that is to begin has no earlier event to know anything from.

| | From |
|---|---|
| run, why, and all that the session was opened with; **no message**: the worker passes them on when it hears that the run is there | the session |
| the program's id to go on with, or none | the session |
| of a one-off request its text | the session |
| guidance, commands, skills, hooks and denied tools, whole, each with its content id, one piece for each block, those of companions like all others; what a child is told | `start-maker` |
| program, model and effort; the permissions, and which of them a project gave, from the role as it is now; whether it goes on with a cut turn | `start-maker` |
| whether the program makes titles by itself, and whether a model is set for them | `start-maker` |
| where it runs: on the host, or in which image, with which directories, ports and sites; which kind of login, never the login | `start-maker` |
| waiting times; what is said to the person because something is missing | `start-maker` |
| servers by name and content id only | `start-maker` |

An entry of a server can hold a secret, so no event holds one: the runner reads it from the files, or asks the companion that brought it once more, and compares it by its id. If it differs, the run ends and a new start is wanted, three times at most.

## What is folded into lists
| Projection | Folds | Shows |
|---|---|---|
| `worker-list`, one for all domains (Workers) | openings, starts, ends, plans, giving up, titles, Finished; what the agent does now from `run` | works, idle, waits for an answer, for a limit or for its next try; at the end "finished", or "closed" |
| `transcript` | `run`: what was handed over, typed and answered, and the end; from here only which run is of which session | what was said, in the order in which it happened |
| `inbox`, one for all domains (Asks) | StartMade, if something is missing; TitleSet; RunEnded, which closes every ask that the run has left open | what a worker goes on without |

These live in the daemon and follow `run` over the connection that the runner opened `[inferred]`: tried on 29 December 2026 with our version of angzarr (the one move to a newer version comes after NATS is out and before the containers), and it holds, also when the daemon was away or restarted. Each projector is called by its own name, so a slow one holds up no other. To build such a list anew, a runner is started for each run store that has none; it delivers and leaves `[inferred]`. So nobody else ever opens a run store.

## What goes out to another domain
Each row is a policy of the daemon that follows `session`. It sees the event alone.

| Policy | Event here | becomes | in | If it is refused |
|---|---|---|---|---|
| `ToWorker` | StartMade | fact RecordWorkerSetUp: run, program, model, effort, where it runs | worker | cannot be; on it the worker passes on what it holds |
| | RunTakenOver | fact RecordWorkerSetUp, with the run alone | worker | the same |
| | ModelChosen | fact RecordWorkerSetUp, with the model alone | worker | |
| | RunStarted that started empty | fact RecordWorkerSetUp, with that alone | worker | |
| | RunEnded with a damaged store | fact RecordStoreDamaged | worker | |
| | StartRefused | fact RecordStartRefused | worker | |
| | SessionGivenUp | fact RecordSessionGivenUp | worker | |
| | SessionEnded | fact RecordSessionEnded | worker | |
| `ToRun` | StartMade | command BeginRun, with all of it | run | nothing: it has begun, or is over |
| | ClearAsked | command EndRun, as cleared | run | nothing |
| `StopToRun` | StopAsked with a run, EndAsked | command StopRun | run | nothing |
| | Finished with a run | fact RecordFinished | run | cannot be; for a run that is over the daemon's side answers that nothing was recorded `[inferred]` |
| `Alarms` | every event above that names an alarm | sets or cancels that alarm of angzarr's | session | |

**A start that is refused goes to no run:** none has begun, so there is nothing for it to decide. The person's command that waits for its run follows the session's row in the list (`worker-list`), which says why it was refused and what to do, and ends with that `[inferred]`.

For a one-off request `ToWorker` sends nothing. The stop has a policy of its own, because one that waits for a full or busy runner holds back everything behind it. All that goes to a run crosses to the runner over gRPC. The messages go there from the worker, by a policy of its own (Workers), so the first of them can arrive before BeginRun: the run keeps it. An answer to an ask goes from the application straight to the run.

**A run that is gone holds nothing back.** All runs of a session stand in one stream, and a policy goes on to the next event only when the last one was answered. So where no runner is connected, the daemon's side of the connection looks whether the run's end is on record or a later run is the present one; then it answers that the run is over: a command is refused, and a fact records nothing. Whether a runner is connected is the connection's matter and no event. Only a run that has not ended is waited for.

`Alarms` follows the same events and sets or cancels angzarr's alarms; they come back to the same session. After a start of the daemon runners get a short time to connect before any alarm counts.

### When an alarm is overdue
An alarm that falls due while the daemon is away, or while the computer sleeps, comes when both are back. Then it says only that a time is over, and not that nothing happened in it: the report may lie in the runner's store and be on its way.

**That it comes late is the evidence.** The session has both times: the one the alarm was set for, which the alarm names, and now, which angzarr gives with every fact. Later by more than 10 seconds `[inferred]`: nobody could hear when it was due, and the whole time begins anew from now. Otherwise the time is really over. Nothing is kept in memory and nothing is handed on. An alarm that is late for
another reason, such as a daemon that was busy, only gives more time. The timer on a child's answer goes by the same evidence (Workers).

| Alarm | Does its time begin anew? | Why |
|---|---|---|
| `runner`, a start that has not been reported (StartMade; 2 minutes unless changed) | yes (SESSION-START-001) | The runner may have started the agent long ago and could tell nobody. Without it a living agent is ended |
| `runner`, a start that is being made (StartWanted) | yes `[inferred]` | `start-maker` lives in the daemon and was away with it; it is offered the event again. Without it the start is refused though nothing is wrong |
| `runner`, a run that is settled (RunnerLost) | yes `[inferred]` | The runner that settles could tell nobody either, and the third loss would give the session up |
| `runner`, a stop, a close, a child that has finished (StopAsked, EndAsked, Finished) | **no** `[inferred]` | It would do harm: a stop would take longer because the daemon was away. Whoever stopped wants the agent gone, so it is ended by force after that short time to connect, and what it did is settled. Accepted: the turn of a child that has finished can be cut then |
| `runner`, a clear that waits (ClearAsked) while a run is made, starts or is settled | **no** `[inferred]` | The clear would only take longer. What is still owed goes to the next session |
| `restart` | **no** `[inferred]` | It waits for a time on the wall and for no report: a wait that is over, or a limit that has lifted. Beginning anew would only delay the work |
| `title`, a new try that is due (TitleFailed) | **no** `[inferred]` | The same |
| `title`, a model that was asked (TitleCalled) | yes `[inferred]` | The answer may come after the waking. After a new start of the daemon none comes, and the try fails that much later, which harms nobody |

**What remains, and is accepted** `[inferred]`: the daemon is back, or the computer awake, shortly before the alarm is due, so that it comes on time.
- *The daemon.* No alarm comes in its first 30 seconds, unless changed; a runner tries to connect every second, and what waited is sent within about 3 seconds. So an alarm that counts as on time finds that the runners had at least 20 seconds to connect and report. That is enough for a start and for a run that is settled. `start-maker`, which begins again with the daemon, has the same 20 seconds at least; if it needs longer, the start is refused, and a resume starts it.
- *The computer.* The agent slept too, and may lack a few seconds of its start. Then it is ended and counts as one end in a row; what was given to it stays owed, and the next try follows by itself. A one-off request ends with that reason, and the person makes it again. Nothing that is recorded is lost.

## Its reactors
| Reactor | On | Does outside | Why neither a policy nor the aggregate can | Asked twice, or killed |
|---|---|---|---|---|
| `start-maker` | StartWanted | reads library, settings and trust, asks the companions; judges the role; puts the text together | both see no files | reads again; the first result counts |
| `runner-processes` | StartMade of a child, RunnerLost, RunnerEndWanted, RunEnded, SessionEnded | starts one process, or ends one; when a run or its session has ended, takes back the key with which its runner attached `[inferred]` | a run lives inside its runner: it cannot start itself, and one that hangs cannot end itself; the key is a file | a second process for the same run finds the runner's lock taken and leaves; one for a later run waits for the lock until its time is over; which run and which process hold it stands in that lock `[inferred]`; ending twice does nothing |
| `titles` | TitleWanted | runs the short run that asks a model for a title | it costs a call to a model | TitleCalled is on record before the model is asked; if that has come already, it is not asked again |

**A runner that settles** is told so when it is started. It begins nothing and answers that the run is over; it ends an agent that was left over, records the text of a cut turn as the program's own record has it, has everything delivered that was not, and records the end of the run, also of one that never began. If it cannot open the store it still tells the end, and that the store is damaged; if the old agent cannot be ended, it says so, and nothing starts until the person resumes and that agent has gone. Then the session's fold has the end last.

Three. The daemon can be another one than the one that started a runner, so it has no hold of the process and ends it by what stands in the lock. By what may wait for what: a runner that hangs is ended before the next is started, so both are one reactor; a slow model must hold up neither.

Looking whether a runner's lock is free is no reactor: it follows no event and changes nothing. It reports a fact. It looks at every run that is running, ending or settling; in "starting" a free lock means nothing, and only the time counts.

## How it flows
Each line is one step: who acts on what, where it goes, what is recorded there. A name in brackets is a command; `policy` and `reactor` name the event they act on. Wherever something has a time to be done by, `Alarms` sets the alarm; the flows leave that out.

**A child's first start**
```
the spawning agent       (OpenChild)           -> worker P   ChildWanted
policy Family            ChildWanted           -> worker C   WorkerOpened, MessageAccepted m1, WorktreeWanted
reactor worker-files     WorktreeWanted        -> worker C   WorktreeMade, SessionWanted
policy ToSession         SessionWanted         -> session    SessionOpened, StartWanted      for a message
reactor start-maker      StartWanted           -> session    StartMade            with the whole launch
  three send something on from StartMade, in no order:
  reactor runner-processes                      starts the runner
  policy ToRun           waits for the runner  -> run        RunBegun
  policy ToWorker                              -> worker C   WorkerSetUp, MessagesPassedOn    m1, to this run
    policy MessagesToRun waits for the runner  -> run        MessagePosted m1      before or after RunBegun
reactor agent-driver     RunBegun              -> run        RunPrepared
reactor agent-driver     RunPrepared           -> run        AgentStarted, MessageHandedOver
policy ToDaemon          AgentStarted          -> session    RunStarted            what a restart goes on with
reactor agent-driver     MessageHandedOver     -> run        MessageGiven
the agent's program                            -> run        TurnStarted ... TurnEnded
policy ToDaemon          TurnEnded             -> worker C   MessagesSettled m1    nothing is owed any more
projectors in the daemon follow run            the list shows "works", the transcript the text
```
A message that is accepted before MessagesPassedOn is in it; one that comes after it names the run and goes there singly. Both are recorded in one stream, so none is lost and none goes twice.

**A message to an agent that works**
```
from an agent:           its tool              -> its run    MessageSent
  policy ToDaemon        MessageSent           -> its worker MessageSent
  policy Family          MessageSent           -> worker     MessageAccepted
from the person:         (SendToWorker)        -> worker     MessageAccepted
policy MessagesToRun     MessageAccepted       -> run        MessagePosted         waits for the turn's end
the agent's program      the turn has ended    -> run        TurnEnded, MessageHandedOver
reactor agent-driver     MessageHandedOver     -> run        MessageGiven
the agent's program                            -> run        TurnStarted ... TurnEnded
policy ToDaemon          TurnEnded             -> worker     MessagesSettled
```
An agent at its prompt gets it at once: MessageHandedOver in the place of MessagePosted. The session takes no part.

**A message to a child whose run is over**
```
person or spawning agent (SendToWorker)        -> worker     MessageAccepted       names the run that it knows
policy MessagesToRun     MessageAccepted       PostMessage is refused: that run is over, or ending
  the same policy        RecordMessagesLeft    -> worker     MessagesLeft          a start is wanted
policy ToSession         MessagesLeft          -> session    StartWanted           or StartAwaited, until it has heard of the end
reactor start-maker      StartWanted           -> session    StartMade ... on as at the first start, with all that is owed
```
If it rests, was given up, or needs a terminal, no start is wanted, and the message waits for its next run.

**A start is overdue, though nobody could hear of it** (SESSION-START-001)
```
reactor start-maker      StartWanted           -> session    StartMade             until 10:02
reactor runner-processes StartMade             starts the runner
the daemon is killed; the agent starts at 10:01, and its runner keeps the report
the daemon is back at 11:00; the runners have their short time to connect, and this one is slow
the alarm `runner`       of 10:02, at 11:00:30 -> session    StartMade once more   only the run, until 11:02:30
policy Alarms            StartMade             sets the alarm `runner` for 11:02:30
policy ToDaemon          AgentStarted          -> session    RunStarted            the alarm of 11:02:30 finds nothing
```
If no report comes: the alarm of 11:02:30 comes on time, and RunnerEndWanted is recorded. Played in time:
- *The report arrives before the alarm.* RunStarted: the start is done, and the alarm finds nothing.
- *With it.* Whichever is recorded first: after RunStarted the alarm finds nothing; after StartMade once more RunStarted ends the wait as usual.
- *After the new end.* RunnerEndWanted stands, and the runner is ended; RunStarted then gives only the program's id, and what follows is what follows every end.
- *The daemon is killed again before 11:02:30.* Back after that time, the alarm comes late, and the time begins anew once more. Back before it: it comes on time, see above. Accepted: while the daemon keeps dying, a failed start is not noticed.
- *The computer sleeps.* The alarm comes late, at most a minute after the waking, which is how long angzarr's clock waits between two looks: as above.
- *The same alarm twice.* The second names an end that the fold has left behind, and records nothing.
- *A stop meanwhile.* StopAsked takes the place of the start; its time does not begin anew.

**The runner is killed in a turn**
```
the daemon finds the lock free                 -> session    RunnerLost
reactor runner-processes RunnerLost            starts a runner that settles
the runner that settles                        -> run        TurnEnded (cut, took m1), RunEnded
policy ToDaemon          TurnEnded             -> worker     nothing is recorded: m1 is still owed
policy ToDaemon          RunEnded              -> session    RunEnded              with the next try's time
alarm restart                                  -> session    StartWanted
reactor start-maker      StartWanted           -> session    StartMade
policy ToWorker          StartMade             -> worker     MessagesPassedOn      m1, passed before
the agent's program      goes on with the turn -> run        TurnStarted (m1)      it is taken, and not given again
                         if no turn names it   -> run        MessageHandedOver     with "look first": what the conversation holds is not written
```
What the next run finds, by the moment at which the runner was killed:

| Killed | The conversation holds m1 | Then |
|---|---|---|
| before the giving, or after it and before the program took it up | no | it is given, as new |
| in the turn | yes | it is not given again; the program goes on with the turn, and the turn names it |
| after the turn, before TurnEnded was recorded | yes, and it is answered | the program is not told to go on (RUN-FEED-012). MessageGiven says that it is answered, and the worker records MessagesSettled |
| in the turn, and the program does not go on with it | yes | it is not given again and holds nothing up; the agent sees it with its next message (Runs) |
| at any point, and the adapter cannot say | unknown | it is given again, under the same id |

Again and again: each RunEnded finds one more end in a row, and the wait grows. When the next try would fall after the time:
```
policy ToDaemon          RunEnded              -> session    RunEnded, SessionGivenUp
policy ToWorker          SessionGivenUp        -> worker     WorkerHalted          the inbox shows it
policy Family            WorkerHalted          -> worker P   MessageAccepted       its agent is told
```

**A usage limit that the program does not wait out**
```
the agent's program                            -> run        TurnEnded (limit, took m1)       m1 is still owed
the runner               (EndRun)              -> run        EndAsked, EndBegun
reactor agent-driver     EndBegun: ends the program -> run     RunEnded              until when
policy ToDaemon          RunEnded              -> session    RunEnded              next try at that time
```
The next run is passed m1 again; its conversation holds it, so it is not given again, and its turn goes on.

**The agent asks for permission**
```
the agent's program      (AskPermission)       -> run        AskRaised
projector inbox          follows run and shows it; the person answers
the application          RecordAskAnswered     -> run        AskEnded              the program goes on
projector inbox          AskEnded              the entry is closed
```
Session and worker take no part. If the runner cannot be reached, the person is told so at once, and nothing is kept.

**A spawned worker that is asked, and does not answer** (the timer, Workers)
```
the spawning agent       (SendToWorker)        -> worker C   MessageAccepted       it starts the timer, with its time
policy Alarms            MessageAccepted       sets the alarm `answer` for that time
the alarm `answer`       the application asks the runner: a sign of life in time
                         CheckAnswer           -> worker C   AnswerDeferred        the time of the sign plus 30 minutes
policy Alarms            AnswerDeferred        sets the alarm `answer` for it
the alarm `answer`       silent, in a turn     -> worker C   MessageAccepted       the status question, steer, may wake
policy MessagesToRun     MessageAccepted       -> run        MessagePosted ...     the agent is asked; without a run ToSession has it started
policy Alarms            MessageAccepted       sets the alarm `answer`
the alarm `answer`       silent still          -> worker C   MessageAccepted       the question a second time
the alarm `answer`       silent still          -> worker C   AnswerMissed          the end of the wait
policy Family            AnswerMissed          -> worker P   MessageAccepted       from ctxloom: no answer, its state, its last answer
```
The turn over, silent, with a plain answer: CheckAnswer -> worker C AnswerPassedOn; policy Family: AnswerPassedOn -> worker P MessageAccepted, the answer whole and marked as not sent by the agent itself; no question. If worker P rests then, with no run that takes the news and no start wanted, the projector `inbox` shows the silent child until P goes on (Asks). An answer in time: the agent of C (message_send) -> worker C MessageSent, which ends the timer; policy Family: MessageSent -> worker P MessageAccepted, and the alarms find nothing. A sign of life is no event: the runner keeps its time in memory, and the application asks for it at each alarm. The policy that sends the news looks up the state in the lists and the last plain answer in the transcript's projection: what surrounds an aggregate may read projections, the aggregate never.

**A child that needs the person's yes to run on the host**
```
reactor start-maker      StartWanted           -> session    StartRefused          a yes would allow it
policy ToWorker          StartRefused          -> worker     PersonAsked           the inbox shows it
policy Family            PersonAsked           -> worker P   MessageAccepted       its agent knows that it waits
yes: the application     RecordPersonAnswered  -> worker     PersonAnswered
     policy ToSession    PersonAnswered        -> session    StartWanted           with the yes
no, or no answer in time                       -> worker     PersonAnswered, WorkerHalted
     policy Family       WorkerHalted          -> worker P   MessageAccepted
```

**A stop, and at once a new order**
```
person                   (StopWorker)          -> worker     WorkerStopped         no present run from here on
policy ToSession         WorkerStopped         -> session    StopAsked             it sleeps
policy StopToRun         StopAsked             -> run        StopAsked
the application          sees StopAsked of the run, or that none lives: the command returns
person                   (SendToWorker)        -> worker     MessageAccepted m2    it may wake; no run, a start is wanted
policy ToSession         MessageAccepted       -> session    StartAwaited          it sleeps no more
reactor agent-driver     ends the program      -> run        TurnEnded (cut on purpose, took m1), RunEnded
policy ToDaemon          TurnEnded             -> worker     MessagesSettled m1    it is not given again
policy ToDaemon          RunEnded              -> session    RunEnded, StartWanted
reactor start-maker      StartWanted           -> session    StartMade
policy ToWorker          StartMade             -> worker     MessagesPassedOn m2
```
Without the new order the session ends with RunEnded: it rests.

**A message before the stop.** The agent has m1, and no turn has taken it: nothing names it as answered or cut, so it stays owed. The next run is passed it. Its conversation does not hold it: it is given; it holds it: it is not repeated, and the agent knows it.

**The worker hears late that a run was there** (WORKER-MAIL-002). A stop, then m2, and only then the word of StartMade: the worker passes m2 to a run that is stopping. The run refuses it from StopAsked or EndAsked on; so MessagesLeft, StartAwaited, and the next run gets it.

**A clear**
```
person or spawning agent (ClearWorker)         -> worker     ClearAsked            no present run from here on; messages are held
policy ToSession         ClearAsked            -> session 1  ClearAsked
policy ToRun             ClearAsked            -> run        EndAsked (cleared)    nothing more is handed over
the application          sees EndAsked of the run: the command returns
the agent's program      the turn has ended    -> run        TurnEnded, EndBegun     without a turn: EndBegun at once
reactor agent-driver     EndBegun                -> run        RunEnded
policy ToDaemon          RunEnded              -> session 1  RunEnded, SessionEnded
policy ToWorker          SessionEnded          -> worker     SessionWanted 2       it starts if a message is owed
policy ToSession         SessionWanted         -> session 2  SessionOpened, StartWanted?     a start only with a message
reactor start-maker      StartWanted           -> session 2  StartMade
policy ToWorker          StartMade             -> worker     MessagesPassedOn      all that is owed
```
A message that was on its way when the clear came: if the turn that runs takes it, it is settled with that turn. The clear waits for no other turn; so else it is still owed, and session 2 gets it.

**The person closes the terminal of her own worker**
```
the runner sees it       (StopRun)             -> run        StopAsked             the turn counts as cut on purpose
reactor agent-driver     StopAsked             -> run        RunEnded              when the program has gone
policy ToDaemon          RunEnded              -> session    RunEnded              it rests; her resume starts the next run, which waits for a word
```

**`ctxloom worker clear` for a person's own worker** goes as the clear above, but the next session rests: it starts with her resume, and with an empty conversation.

**A clear that the person types at the agent's terminal**
```
the runner sees it                             -> run 1.1    RunEnded              names 2.1, which goes on
the runner               (BeginRun)            -> run 2.1    RunBegun              the same process
policy ToDaemon, of each run; in either order:
  RunEnded                                     -> session 1  RunEnded, SessionEnded     names 2.1
    policy ToWorker      SessionEnded          -> worker     SessionWanted 2       names 2.1
    policy ToSession     SessionWanted         -> session 2  SessionOpened, if it is not open
  RunBegun                                     -> session 2  SessionOpened?, RunTakenOver
    policy ToWorker      RunTakenOver          -> worker     WorkerSetUp?          kept, if it comes before SessionEnded
the worker, with the later of SessionEnded and 2.1's word  -> worker  MessagesPassedOn    all that is owed, to 2.1
policy MessagesToRun     MessagesPassedOn      -> run 2.1    MessageHandedOver     if no turn runs
```
The first prompt of the new conversation brings guidance that changed since the program was started (Runs); no message waits for it.
What 1.1 had answered is crossed off by then: its reports come before its end.

**A close**
```
person or spawning agent (CloseWorker)         -> worker     CloseAsked
policy Family            for each child        -> child      the same there; at its end:
policy Family            WorktreeEnded         -> worker     ChildClosed; the last one: SessionEndWanted
policy ToSession         SessionEndWanted      -> session    EndAsked
policy StopToRun         EndAsked              -> run        StopAsked ... RunEnded
policy ToDaemon          RunEnded              -> session    RunEnded, SessionEnded
policy ToWorker          SessionEnded          -> worker     WorkerClosed
reactor worker-files     WorkerClosed          -> worker     WorktreeEnded             removed, or kept and why
```

**A child has finished**
```
the child's agent        its tool              -> run        ThinksFinished        the tool returns
policy ToDaemon          ThinksFinished        -> worker C   ThinksFinished        the list: "thinks it has finished"
policy Family            ThinksFinished        -> worker P   MessageAccepted       the question
P does not agree:        (SendToWorker)        -> worker C   MessageAccepted       the claim is off; the answer timer runs again
P agrees:                (AgreeFinished)       -> worker C   CloseAsked, SessionEndWanted       both marked "finished"
policy ToSession         SessionEndWanted      -> session    Finished              in the place of EndAsked
policy StopToRun         Finished              -> run        EndAsked (finished)   nothing more is handed over
the agent's program      the turn has ended    -> run        TurnEnded, EndBegun     without a turn: EndBegun at once
reactor agent-driver     EndBegun: ends the program -> run     RunEnded
policy ToDaemon          RunEnded              -> session    RunEnded, SessionEnded    finished
policy ToWorker          SessionEnded          -> worker C   WorkerClosed
reactor worker-files     WorkerClosed          -> worker C   WorktreeEnded             and as at every close: P is told
```
It joins the flows that end a run, and has no way of its own:

| | worker | session | run | from here one flow |
|---|---|---|---|---|
| plain close | CloseAsked, SessionEndWanted | EndAsked | StopAsked: the turn is cut | RunEnded -> session RunEnded, SessionEnded -> worker |
| finished | the same two, marked | Finished | EndAsked: after the turn, EndBegun | the same |
| clear | ClearAsked | ClearAsked | EndAsked: after the turn, EndBegun | the same; then the next session in the place of WorkerClosed |

*No run lives:* the session records Finished and SessionEnded in one step, and no fact is sent. *The turn does not end in the time that a close has, or the runner hangs:* the alarm `runner`, as at a close, and the runner is ended by force. *A crash on the way:* RunEnded comes from the runner that settles, and the session ends as finished.

**The same thing twice.** A command or fact that is sent again has the id of the first and records nothing; its answer is the first one's. Of what concerns messages: an id that is settled is off already; MessagesLeft counts only for the present run; a run that the worker knows gets no second MessagesPassedOn; a run knows the ids that it was passed; a start for a message that an ended run did not take finds a later run there. A reactor that is asked again looks first whether it is done. An agent is never fed by a repeat: `agent-driver` acts only in the process that began the run.

### A resume before the worker has heard of the damage
```
runner        cannot open the run's store       -> session   RunEnded (store damaged)
person        command ResumeWorker              -> worker    WorkerResumed            it has not heard yet
policy        WorkerResumed                     -> session   StartSession             refused: StoreIsDamaged; nothing starts, and her command says so
policy        RunEnded                          -> worker    StoreDamaged             from here on the worker refuses by itself
person        command SetStoreAside             -> worker    StoreAsideWanted
reactor worker-files  StoreAsideWanted: moves it -> worker   StoreSetAside
policy        StoreSetAside                     -> session   StoreSetAside            for a child with StartWanted in the same step
person        command ResumeWorker              -> worker    WorkerResumed
policy        WorkerResumed                     -> session   StartSession: StartWanted
```
Her words are the same, whichever of the two refuses. What a refused start carried is not kept: a message stays owed in the worker and goes with the next start; a yes of the person for the host is asked for again, if it is needed `[inferred]`. *StoreSetAside comes twice, or for a run that is not this session's last:* nothing is recorded. Both facts come from the worker in its own order, so her second resume never reaches the session before StoreSetAside.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| Whether a session is a domain of its own | Yes | One aggregate with the worker, as it was built first; one for each life of the agent | A clear is an end: what comes later is refused, and nothing has to be compared with a number. Accepted: a message takes one step more |
| What belongs to the worker because it outlives a clear | That it is stopped; program, model and effort of its opening; a damaged run store; the person's yes for a child on the host | In the session, which then loses them at every clear | Each thing lies where its end is its own end |
| A start after a run whose store cannot be read | The session refuses it by its own record, until the worker reports that the store was set aside; it records that as StoreSetAside | The worker alone refuses: a resume that comes before it has heard of the damage then starts a run, and nobody is told; every start names the run whose store was set aside last: four events of the worker would carry it for the policy; the door waits for the worker: a wait in place of a decision | The owner, 1 January: "the session's record should be read from the session and the run from the run". The damage still belongs to the worker, which outlives a clear |
| Who starts the agent again after a crash | The session | The worker | A crash does not end the conversation, and the crashes in a row are counted in it |
| What the session knows of messages | One yes or no: this start was wanted for a message, and no turn has been completed since. Texts and ids are the worker's (Workers) | It holds what it was passed until it is answered, and gives back the rest | It has to know only whether a start is still owed. The owner, 31 December: "one mailbox". Accepted: a start and its messages are no longer decided in one step, so the messages come to the run after it |
| Who brings a run its messages | The worker, by a policy of its own, once it hears of the start | The start itself carries them | A start then says only how the agent is launched, and a run that cannot be reached holds up no stop. Accepted: one step more, and three rules of order (WORKER-MAIL-001, WORKER-MAIL-002, WORKER-MAIL-003) |
| How a session ends whose child has finished | By an event of its own, Finished, in the place of EndAsked; a policy carries it to the run as a fact | A mark on EndAsked | The owner, 31 December: "finished would be an event on session, policy to fact on run". The run lets its turn end, which it does not at a plain close, and the lists say "finished" |
| Whether a one-off request has a session | Yes, one without a worker; its session and its run are recorded and removed by age | Only the run, with a second way to judge a start | Every start is judged in one place. Accepted: one short stream more |
| What the session hears of a run | That it has started, how it ended, and whether something was left with it | Every turn, ask and limit, so that the daemon can show them, as it was first written | It decides nothing on them; the projectors follow the run. Accepted: an answer to an ask is not kept for a runner that cannot be reached |
| Where the title is kept | Split: the run hears the program's own title and sends it up; the session keeps the title, wants one of a model if the program makes none, and lets one that the person set win | All of it in the run | A title outlives the run, and the person can ask for a new one while no agent lives |
| Which model the next run has when the person switched at the terminal | The one she chose; the engine's adapter reports it | The one of the first start | She would not notice that a crash took it back. Accepted: an engine that does not show the switch goes on with the old one |
| When a child is given up | When a run ends in a crash and the next try would fall at or after the end of the time `[inferred]` | By an alarm at that time | An alarm can meet an agent that works. Accepted: up to one wait, at most 5 minutes, early |
| A start that is overdue though nobody could hear of it: the daemon was away, or the computer slept | It is looked at again before it is given up: its time begins anew when the daemon is back or the computer awake (SESSION-START-001). That the alarm comes late says so `[inferred]`. StartMade is recorded once more with the later end; no event of its own | The runner reports as soon as it has taken the start; leave it; the daemon keeps in memory since when it can hear, and hands that on | "Same rule as for silence": the owner, 31 December. The alarm of an absent daemon comes at its return, before the report, and a living runner would be ended. Accepted: a start that really failed in such a gap is noticed that much later: 2 minutes from the alarm, unless changed |
| What a message does while a restart is planned | It waits for it; a resume starts at once `[inferred]` | It starts at once | Each message would run into the same limit or fault |

## Open Questions & Future Decisions
1. How often a snapshot is taken: a command reads the events since the last one, and with a start of 65 KB each a night of crashes holds close to 300 starts.
2. How large a start may be. A single text is limited to 512 KiB today, and what crosses to the runner to 64 MiB.
3. How the sender learns that its message was given in a less urgent way than asked for.
4. What a short run is recorded as that only asks a model for a title: it has no session, and TitleCalled stands for it.
5. `[inferred]` For a run that is over the daemon's side answers a fact with "nothing recorded". To be built and tried with Finished.
