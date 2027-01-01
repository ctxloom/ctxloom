---
parent: high-level-design
prefix: RUN
approved: 2026-12-30
---
# Runs

`[inferred]` marks what the owner has not confirmed.

## Purpose
A run is one life of an agent within a session, from its launch to its end. A worker has one live session at a time, for now: that is a rule of the worker's aggregate, in one place (Workers), and nothing stored counts on it. A
session has one run at a time. A one-off request has a session without a worker, which ends with its one run: it is never
resumed, and nothing waits for it. The record of its run lies in a store of its own. Which role a one-off request runs is for the part Workers to say. ctxloom's own short runs, for a title or a distilled form, have neither worker nor session and use no tools
(Isolation). This part decides, while the agent lives, what
it is given and when, and records what it did. It does **not** decide whether a run may start, or what follows its end
(Sessions), who may stop or clear it (Workers), who may answer an ask (Asks), what the container lets through (Isolation), or how one program is spoken to
(Agents). The words stand in the [high-level design](../../high-level-design.md).

## More words
| Word | Meaning here |
|---|---|
| **Turn** | One round of the agent's work: it is given something, works, and stops. ACP's word. |
| **Hand-over** | Giving a text to the agent: a message or guidance. |
| **Guidance** | The static context: rules, instructions, what the role loads. Never the messages of the session or its results. |
| **Wish** | What the daemon wants of a run: begin, post this, stop, end, end as finished. |
| **Result** | What the runner tells the daemon because something is decided by it there: the run has started, these messages are done with, the agent thinks it has finished, the run has ended. |
| **Way of delivery** | When a message reaches a busy agent. *Wake*: at the next turn. *Steer*: into the turn that is running. *Urgent*: the turn ends at its next point, then a new one starts. *Interrupt*: the turn is cut now. What an agent cannot do is lowered step by step to what it can, at the least to a wake, which every agent takes. Never raised, never refused; the sender is told. |

## How it fits together
```mermaid
flowchart LR
  daemon[Daemon: workers, sessions, lists] -->|wishes| run
  subgraph runner[Runner, one process for each worker]
    run[Run: aggregate] -->|events| act[Reactor: agent-driver]
    run -->|events| tell[Policy: ToDaemon]
    svc[Service for the agent] -->|facts| run
    run --- store[(Run store)]
  end
  tell -->|results| daemon
  run -.->|events, to be shown| daemon
  subgraph box[Container, if there is one]
    agent[Agent]
  end
  act -->|starts, feeds, stops| agent
  agent -->|hooks, asks for a permission, tools| svc
```

- **The runner is a process of its own**, one for each worker, in the same space as the daemon and outside the agent's
  container. A daemon that stops, crashes or is replaced does not touch the agent.
- **Who starts it.** For a worker that a person types into, `ctxloom run` is the runner, and the terminal is the agent's
  directly, with or without a container. A one-off request is its own runner. For a child and for ctxloom's own short runs
  (titles, distilling) the daemon starts it.
- **Run, session and worker are aggregates of their own, and policies carry what one wants of another.** What is wished of a run is an event in the daemon's store: of the session to begin, to stop, to clear or to finish, of the worker a message; a policy
  there sends it to the run as a command, and that its session has finished as a fact. The event names the run, and the policy reads nothing else. Whether a wish still counts is the run's to decide: it knows a message by its id, so what comes twice
  changes nothing twice, and what comes after its end it refuses. The other way a policy in the runner sends the session and the worker facts. The person's answer to an ask goes through neither: it comes as a fact straight from the application, and the run knows the ask by its call.
- **All of it goes over one gRPC connection that the runner opens** and opens again when it breaks. The daemon hands a command to the connection of the run that the command names. Where there is none, what is meant for that run waits in the daemon with all that follows it for the same policy, unless the run is over: then the daemon's side answers that for it (Sessions). An answer to an ask does not wait: the person is told that the runner cannot be reached.
- **What goes to the daemon is a fact, a command or a query**, at a door of the daemon's for runners only. *Facts*: what the session or the worker decides something by, or keeps beyond the run. *Commands*: what the agent wants
  of other workers through ctxloom's tools, which the worker concerned may refuse. A message, and the claim that the agent has finished, are recorded in the run first, so they arrive later if the daemon is away; the other tools, such as stopping a child, need the daemon's answer and are refused while it is away. *Queries*: what it only wants to read, such as the list of workers. Beside these the runner delivers the run's events to the daemon's projectors, to be shown and nothing else; a command to stop or to clear returns when the run's StopAsked or EndAsked is there. The text of a turn while it is written is passed on too and never recorded. The runner looks up the daemon's address anew at each attempt, since it changes at each start.
- **Signs of life are no events.** Any output of the agent (text, a tool call, a tool result) is a sign of life. The runner reads the output anyway and keeps the time of the last in memory; nothing is recorded. When a spawned worker's alarm `answer` falls due (Workers), the daemon's application asks the runner over this connection, a query: the last sign of life, and whether the turn is over. A runner that cannot be reached gives no answer, and Workers says what that counts as.
- **If the daemon is away**, the runner keeps the agent working, records as before, and connects again. A runner's store may go only when all that it has to tell is delivered.
- **Keys.** At the daemon's door each run shows a key of its own that names its worker, so that it can speak only for that worker, read only its record and be given only its commands `[inferred]`. No agent is given one. Keys
  are handed out and checked in one place only.
- **The two agree on a protocol version** when they connect. If it is compatible, the run goes on. If not, the runner lets the turn
  finish for a set time, then ends the run, and the session goes on with the new version. Until then the daemon cannot speak to it: messages
  wait, and a stop ends its process.
- **It listens for its own agent only**, through a gRPC service of ctxloom's own, not through angzarr. The agent's hooks report
  there and get their answer there, a child asks there for a permission, and ctxloom's tools are called there; the run records a message, or that the agent thinks it has finished, and sends it on, and the runner passes the call of any other tool
  on to the daemon, both in the name of its own worker. The contract has no call to stop a run, except a tool that ends one of the worker's own children, and none to
  answer an ask; a test holds it to its list of calls. Each run's agent has one key of its own, for all of these, refused everywhere else. A repeated call has the same id and gets the same answer.
- **What comes in there is the agent's claim.** The exit, the program's own id for the conversation and a usage limit are taken from the program's
  process or stream where they can be.
- **Each run has a store file of its own** (RUN-STORE-001), with one stream, the run's. A worker that was resumed or cleared has one for each of its runs; a one-off request has one too. An agent in a container cannot reach it; outside one that is a
  guard and not a wall. Only removing the worker deletes those of its runs. The file of a one-off request is not a worker's, and the command that
  removes old closed workers takes away by age.
- **What the runner has to say of its own work goes into the run's log** (RUN-TERMINAL-005), a file beside the run's store, named like it (`brisk-copper-moth.2.1.log`) and gone with it `[inferred]`. From the launch of the agent's program until its end, nothing about ctxloom's own connection is written to the person's terminal, neither at a
  worker of her own nor at a one-off request. After the end she reads one plain sentence, and only if something concerns her, such as a record that could not be delivered; it stands before the closing line. What cannot be written into the log is dropped and holds up nothing `[inferred]`. A runner that the daemon started writes there too `[inferred]`. No secret stands in it.

  | What the runner writes to standard error today | Goes |
  |---|---|
  | angzarr's reports of the run's application, "runner: ...": the connection to the daemon that broke or cannot be had, a report that is tried again | into the log |
  | a link in the program's files that is not followed, "runner: ..." | into the log |
  | that a damaged store, or a run that cannot be settled, could not be told to the daemon | into the log; at the end the sentence, if she is there `[inferred]` |
  | that a proxy had ended and is started again, or could not be started yet (Isolation) | into the log `[inferred]`; that ctxloom gives it up is said as ISO-NET-007 has it |
  | that the end of a one-off request could not be recorded, or its record was not told to the daemon | stays: it is that sentence, after the end |
  | before the program starts: that the run before is being cleaned up, what a start goes without, that the conversation is gone and a new one begins, what a container opens and mounts | stays: it is for her, and no screen is there yet |

## The domain `run`
One life of the agent. Its aggregate lives in the runner, in the store file of this run, so that it decides while the daemon is away. The owner approved this page on 30 December 2026, and on 31 December the mailbox, "finished", sleep that does not count for an ask, and that the reactor keeps nothing but handles; what is marked `[inferred]` he has not confirmed singly.

**It decides:** what the agent is given and when; when a turn is over; which comes first, an answer to an ask or its end; when the agent has to be ended.

**It holds in mind:** which session it is of · the model and effort in use · where each message is, as below, and of a one-off request its text; whole, as long as it can still be given · the turns that run, with the ids that each took and, at a terminal, the program's id of the prompt · ids that a turn named before the message came to this run · whether a cut was asked for this turn · whether the last turn met a limit · open and ended asks · a stop or another end that is waited for, and why · of the guidance two lists, name and content id and no text: what the agent has *from the start*, in its system prompt, and what it was told *by hooks*; what a compaction took, until it is given again; how many parts of a long text it has · the message that the agent was given last, and the claim that it has finished, as long as it was given nothing since · what a hook's last call was answered. The launch only until RunPrepared, which repeats it for the reactor. **Not** its text after that.

**Each message is in one place:**
```
waiting -> on its way -> given -> taken by a turn -> answered (off)
             |  refused, or it cannot be told: waiting again; if it cannot be told, with "look first"
             |  the conversation holds it: known (off at once, if it is answered there too)
```
| Place | Means | Leaves it |
|---|---|---|
| **waiting** | the agent has not been given it | handed over; or a turn names it, then it is taken |
| **on its way** | handed over, and no report yet. One at a time | the report; or a turn names it |
| **given** | the program has it and will take it up by itself | a turn names it; or, at a terminal, a steer that no turn ever named: with the end of the next completed turn whose start did not name it |
| **taken** | the turn that runs has it | the end of that turn, as below |
| **known** | the conversation holds it, and no turn has answered it | a turn names it; else the end of the next completed turn |

*Given* and *known* hold nothing up: a program may never take up what it was given, for example because a hook of the person's own blocks it.

**Whether a turn runs, the program says,** and never what ctxloom expects of it. **A wake goes when no turn runs and nothing is on its way,** for a child and at a terminal alike (RUN-TERMINAL-006). A steer goes into the turn. Messages that wait go one at a time, the next one after the report of the one before.

**When a turn ends, its end says what is answered** (RUN-FEED-014):

| The end | Then |
|---|---|
| a child's | the ids that the program names with it are answered. What the turn had taken and the program does not name is *given* again |
| at a terminal, completed or interrupted by the person | what that turn had taken is answered |
| failed, or at a usage limit | nothing is answered: what it had taken is *known*, since the conversation holds it |
| cut | nothing is answered. What it had taken is not given again if it was cut on purpose: by a stop, or for an interrupt `[inferred]` |

After the end the next message goes, also when the turn has failed (RUN-FEED-015). It does not go after a usage limit: then what waits is held until the next turn has ended. A child's program that waits out its limit does so inside the turn.

**Of messages it has a working copy.** The worker holds them (Workers). The run has their text, because a turn can end while the daemon is away. *It alone decides* which goes next, how and when; whether one that was refused is offered again; and that nothing is given after a stop or an end. *It only reports* which a turn has answered, and which a turn had taken that was cut, on purpose or not. What it does not report is still owed, so a store that is lost loses no message.

**It works back and forth:** the run decides, a reactor acts on the agent, what came of it returns as a fact, and the run decides the next step.

**After RunEnded no fact records anything,** so nothing is started for a run that a stop overtook.

### Commands
| Command | From | Carries | Records | Refused as |
|---|---|---|---|---|
| **BeginRun** | session (policy); the runner itself after a typed clear | all of StartMade; after a typed clear with the model and effort in use, and with the run it takes over from, the process or the container's name, and the program's old and new id | RunBegun; after a stop, or the word that its session has finished, that came first, also RunEnded | AlreadyBegun, RunIsOver |
| **PostMessage** | worker (policy) | a message, and whether it was passed to a run before | MessageHandedOver, or MessagePosted if it has to wait. An interrupt that waits while a turn runs: with it CutAsked?, unless the cut is asked for already `[inferred]`. While the run has not begun: MessagePosted. A message whose id it knows, also because a turn has named it: nothing | RunIsOver, already from StopAsked or EndAsked on |
| **StopRun** | session (policy) | | StopAsked | RunIsOver |
| **EndRun** | session (policy), as cleared; the runner | why: cleared; a limit that the program does not wait out and until when, a new version of ctxloom, an ask of a one-off request that nobody answered | EndAsked, AskEnded*, EndBegun?. Sent again for a new version while the end waits for a turn: EndBegun, the time for that turn is over `[inferred]` | RunIsOver |
| **AskPermission** | the agent's program, at the runner's door | call, tool, input, options, when, until when | AskRaised | RunIsOver |
| **SendMessage** | the agent's tool, at the runner's door | to whom, id, text, urgency | MessageSent | MessageTooLarge (Workers), RunIsOver |

### Facts
| Fact | From | Carries | Records |
|---|---|---|---|
| **RecordPrepared** | reactor `agent-driver` | servers by content id; if it goes on with a conversation, which guidance that holds, by name and content id: from its start, and by hooks since its last compaction. Not the launch: the run has it | RunPrepared; RunEnded, if a stop or an end was asked after the run began: the program is not started for it, as for a run that begins after one (a server that differs is told by the run's end, not here) |
| **RecordAgentStarted** | reactor `agent-driver` | the program's id for the conversation; the process by its number and start time, or for an agent in a container that container's name; whether the conversation that it was to go on with was gone or could not be read, so that it started with a new one | AgentStarted, MessageHandedOver? |
| **RecordMessageGiven** | reactor `agent-driver` | id; whether the conversation held it already, and whether it had answered it | MessageGiven, MessageHandedOver? |
| **RecordMessageNotTaken** | reactor `agent-driver` | id, why: refused, or it cannot be told | MessageNotTaken; MessageHandedOver? for another one that can be given now; EndBegun?, if an end waits |
| **RecordTurnStarted** | the agent's program | the ids it took, what the person typed; at a terminal the program's id of the prompt. Also for a prompt or a steer that joins the turn that runs | TurnStarted; MessageHandedOver?, for one that may go now that the turn runs or nothing is on its way any more, such as a steer; CutAsked?, if an interrupt that was posted before the turn began still waits. All in one step, since the report that a message was given can come after the start of its turn |
| **RecordTurnEnded** | the agent's program | how: completed, interrupted by the person, cut, failed, or stopped by a limit; the ids that the program names as answered; at a terminal its id of the prompt, or none for whatever runs; text | TurnEnded, AskEnded*; EndAsked?, for a one-off request; EndBegun?; MessageHandedOver?, but not after a limit. Nothing if no such turn runs |
| **RecordConversationShortened** | the agent's program, when a compaction is done | from the engine's adapter: whether it took what hooks gave, and whether it took what the start gave | ConversationShortened |
| **RecordGuidanceAsked** | the runner's door, for a hook of the program at a prompt, or after a tool call while something is missing that a compaction took | the hook's call, and which hook; the blocks that the role has now, each with name, content id and text; which are out of the role; how much text the hook's answer takes | MessageHandedOver?, for what is due; nothing if nothing is, or if it knows the call |
| **RecordTitle** | the agent's program, if it makes titles | title | TitleMade; nothing if it is the one on record |
| **RecordModelChosen** | the agent's program, when a person switches at its terminal | model, and effort if it says so | ModelChosen; nothing if it is the one in use |
| **RecordLimitReached** | the agent's program, one that waits out a limit by itself | until when | LimitReached |
| **RecordAskAnswered** | the person's door, from what the inbox shows | call, option, who | AskEnded; nothing if it is over, and the door says how it ended |
| **RecordAskOverdue** | the runner's own timer, which does not count the time in which the computer sleeps | call | AskEnded, as declined; nothing if it is over |
| **RecordRunEnded** | reactor `agent-driver`; the runner, when the program has exited, when a person typed a clear, or when it settles a lost run | how, code or signal; if nothing was launched since a server is not the one that was judged, which one; of a turn that was cut its text, from the program's own record `[inferred]`; after a typed clear the run that goes on | TurnEnded?, as cut, if a turn ran; AskEnded*, RunEnded. All in one step |
| **RecordFinished** | session (policy) | | EndAsked, as finished; AskEnded*, EndBegun?, as when it is cleared. While the run has not begun: EndAsked, and the run ends as soon as it begins. Nothing after a stop, a clear or an end |
| **RecordThinksFinished** | the agent's tool, at the runner's door | the id of the claim, the last words that the agent gives with it | ThinksFinished; nothing if it has claimed that already and was given nothing since. Never refused |

### Events
| Event | Carries | What the fold does with it | Who acts on it |
|---|---|---|---|
| **RunBegun** | StartMade's launch, whole; or, after a typed clear, that launch, the run it took over from, the process or the container's name, and the program's old and new id | keeps the launch until RunPrepared, the names and content ids of its guidance, and of a one-off request its text as waiting. After a typed clear the agent is there already, with the process or container and the program's id that this event carries, and has *from the start* what its running process was started with; nothing *by hooks* | `agent-driver`, unless it took over; session, if it took over |
| **RunPrepared** | servers by content id; if it goes on with a conversation, which guidance that holds, in both lists; for the reactor: the launch, whole, as RunBegun has it | the program can be started; the launch is let go, but for the names and content ids of its guidance; the two lists are those of the conversation, else the launch's | `agent-driver` |
| **AgentStarted** | the program's id; the process by its number and start time, or for an agent in a container the container's name in their place, since the process that the runner sees is the runtime's and not the agent's; for the session and, through it, the worker: whether it started empty because its conversation was gone or unreadable | the agent is there. Keeps process or container's name until the end: after a crash the runner that settles ends the agent and clears away by it, and after a typed clear the next run begins with it. If it started empty, it has the launch's guidance `[inferred]` | session |
| **MessagePosted** | the message, whole, that has to wait, and whether it was passed to a run before | adds it to what waits | |
| **MessageHandedOver** | a message: whole, how it is given, and for the reactor in which conversations it has to look first, if the agent may have it already: after a typed clear the old and the new one. Guidance: the text as the agent reads it, the hook's call, and the names and content ids that hold with it. The intent, before the agent is given anything | a message: on its way. Guidance: the list *by hooks*, and the call; it is never on its way | a message: `agent-driver`. Guidance: the runner's door, which answers the hook; `agent-driver` passes it over |
| **MessageGiven** | whether the conversation held it already, and whether it had answered it; for the policy, if it had: the id | none is on its way. A message: *given*; held by the conversation: *known*; held and answered: off. It is the message that the agent was given last | worker, for one that is answered |
| **MessageNotTaken** | why: refused, or it cannot be told | waits again, and is offered again after the next turn's end; if it cannot be told, with "look first" | |
| **CutAsked** | nothing. An interrupt waits while a turn runs, or as one begins | the cut is asked for this turn, whose end then counts as cut on purpose `[inferred]` | `agent-driver` |
| **TurnStarted** | turn, ids it took, what the person typed; at a terminal the program's id of the prompt; for the policy, at the first turn of a conversation that has no title: the first words, of a message or typed | a turn runs. If one ran already, the prompt is noted beside it. What it names is *taken*, wherever it stood; an id that has not come yet is remembered | projectors; session, for first words |
| **TurnEnded** | turn, how, the ids it settles; for the policy, if it was cut or stopped by a limit: the ids that it had taken, and whether it was cut on purpose; text; whether it goes on, which the run says: a child has something *given* or on its way | that turn, and what began before it, is over. The ids it settles are off; of the others as in the table above. **Not** the text | worker |
| **ConversationShortened** | whether it took what hooks gave, and what the start gave | empties the lists that it took, and keeps which names they held, until they are given again | |
| **TitleMade** | title | | session |
| **ModelChosen** | model, effort | the model in use | session |
| **MessageSent** | to whom, id, text, urgency | | worker |
| **ThinksFinished** | the id of the claim, the last words, the message that the agent was given last, or none | the claim, until the agent is given something | worker |
| **LimitReached** | until when | | projectors |
| **StopAsked** | nothing | nothing is handed over any more; what is not answered was cut on purpose | `agent-driver`; projectors |
| **EndAsked** | why: cleared, finished, a limit, a new version, a one-off request; until when a limit holds | nothing is handed over any more; ends when the turn has | projectors; the clear command returns on it |
| **EndBegun** | why: cleared, finished, a limit, a new version, a one-off request that is answered | the agent is being ended | `agent-driver` |
| **AskRaised** | call, tool, input, options, when, until when | an open ask, without its input | projectors |
| **AskEnded** | call, how, option, and who answered: user, terminal and process | keeps how, for a call that is repeated | the program that waits at the runner's door; projectors |
| **RunEnded** | how, code or signal, until when a limit holds, the run that goes on after a typed clear; for the session: which server differs, for the sentence that the person reads; whether something is left with it, that is a message that it was passed and that is neither answered nor cut on purpose; whether a turn was completed in it, and whether one was cut | over: every later command is refused | session |

An event that is sent on also names its run, since the policy sees nothing else; the name holds worker and session (`brisk-copper-moth.2.1`). A turn that is cut by the end of the run is recorded first, as TurnEnded, and then RunEnded, in one step; never RunEnded alone. RunPrepared repeats the launch, since its reactor sees that one event: about 65 KB more for a large role. What can be given at once is recorded once, as MessageHandedOver; only what had to wait has its text twice, because `agent-driver` acts on that one event. **What a compaction costs, the engine's adapter says**, not the run: only the adapter knows what its program does with each way in. Guidance in Claude Code's system prompt survives a compaction and a typed clear; what hooks gave survives neither.

**Guidance that changes goes another way than a message:** through a hook, as in "Guidance that changes during a run".

### What goes out to another domain
One policy of the runner, `ToDaemon`, follows `run`: one and not two, so that a last report arrives before the end of its run: what was answered is crossed off at the worker before the session hears of the end. Of a one-off request nothing goes to a worker. It sees the event alone, and gives each fact the time at which the event was recorded, since it can be told hours later. All of it goes to the daemon over gRPC.

| Policy | Event | becomes | in |
|---|---|---|---|
| `ToDaemon` | RunBegun, if it took over after a typed clear | fact RecordRunTakenOver, with all that a session opens with | the new session |
| | AgentStarted | fact RecordRunStarted | session |
| | TurnEnded with ids, answered or cut; MessageGiven of one that is answered | fact RecordMessagesSettled | worker |
| | ThinksFinished | fact RecordThinksFinished | worker |
| | TitleMade | fact RecordTitle | session |
| | ModelChosen | fact RecordModelChosen | session |
| | TurnStarted, with first words | fact RecordFirstWords | session |
| | RunEnded | fact RecordRunEnded | session |
| | MessageSent | command SendMessage; who is out of reach is no refusal there, so the worker tells its agent | worker |

**What the program knows about the conversation goes up to the session:** its own id for it, its title, the first words that were typed, the model that a person switched to. The way is always the same: the engine's adapter hears it from its program, in whatever way that program has (a hook, its stream, its file), and reports it as a fact; the run records it, and this policy sends it on. An engine that has no titles sends none, and nothing else changes. A new thing of this kind needs a fact, an event and a row here, and it goes up only if the session decides something by it or keeps it beyond the run.

**Nothing is sent only to be shown.** The projectors of the daemon (`worker-list`, `transcript`, `inbox`) follow `run` themselves, over the connection that the runner opened: turns, limits, asks, titles, stops. The run's coordinator delivers to them and keeps their position, so what a daemon that was away has missed comes later, and a runner that settles delivers the rest.

So a report that a child sends while the daemon is away, and its claim that it has finished, are on record with its runner and arrive later, in that order. The other tools (opening, stopping, clearing or closing a child, asking the person) need an answer from the daemon and are refused while it is away.

All other events change a decision of the run alone, and stay here.

### Its reactor
**`agent-driver` holds the agent, and does what one event says.** Why neither a policy nor the aggregate can: it starts a process, writes to it and ends it.

| On | Does outside | Reports |
|---|---|---|
| RunBegun | reads the server entries and compares them | RecordPrepared; or RecordRunEnded, with the server that differs |
| RunPrepared | asks the adapter whether the conversation's last turn is still open; starts the program. It is told to go on only if that turn is open, and never after a cut that was meant (RUN-FEED-012). The server entries are secrets and stand in no event, so they are read and compared once more `[inferred]` | RecordAgentStarted; or RecordRunEnded, if it could not start |
| MessageHandedOver, of a message | if the event says "look first": what the present conversation holds is not written. Of an earlier one, before a typed clear, only what it holds *and has answered* is not written; what it holds unanswered is given again (WORKER-MAIL-001). Else it writes the text, in the way that the event says and under the message's own id | RecordMessageGiven, or RecordMessageNotTaken |
| CutAsked | writes the program's interrupt | nothing: the program says that the turn has ended |
| StopAsked, EndBegun | ends the program, or whatever of it has been started; if there is nothing yet, it says so | RecordRunEnded, when it has exited |
| AskEnded | tells the call that waits | nothing |

**It keeps nothing but handles:** the process with all that it started; the two ends of its pipe, or its socket; a start that is under way; a call that waits. They end with the process. It keeps no list, no mark, no id and no last act. What was given, whether a turn runs and what is answered is the run's to know, and the run says it in the event.

**It is an outbox.** MessageHandedOver is the entry, the reactor passes it on, and whoever receives it recognises a repeat:

| The same event once more | What recognises it |
|---|---|
| in another process, after a restart | only the process that began the run acts. The next run is a run of its own, and looks into the conversation first |
| in the same process, because the reactor's position could not be saved, as on a full disk | a child: Claude, by the message's id. At a terminal: Claude drops the same text when it comes again at once. The run hands over what MessagePosted said, so an id never gets another text |
| an interrupt | a program without a turn does nothing with it |
| a start, a stop | the handle: it is there already, or it has ended |

Accepted: at a terminal a text can come twice after a full disk, if another message or a long pause lies between; a second interrupt can cut the turn that has just begun. No message is lost.

**One, because one thing holds the agent.** Whoever starts the program has its process and its input; a second reactor for the stop could reach it only through memory that both share, or by its number through the system.

**It begins each act and returns,** and does not wait for what comes of it: that the runner reports as a fact when it is known. So a stop is never behind a text that hangs, and because the order is kept, a stop always comes after the start it belongs to. A text and an interrupt are written in the order in which they were begun. A text that is not confirmed within the time that is set counts as not taken: it cannot be told.

**The program's words come in beside it.** The runner reads the program's stream and answers its hooks. The adapter says what a line means (Agents), and the runner sends that as a fact. Neither asks anybody whether a turn runs.

### Guidance that changes during a run
It is told quietly, with the next prompt, and the run decides and records it first (the owner, 31 December).

| Who | Does | Why there |
|---|---|---|
| **the runner's door**, at a hook | reads the role's files, makes the blocks, asks the run, answers the hook | reading files is for what stands outside the run, and the runner needs no daemon for it |
| **the run** | what is due, how much fits, which part, the words | it alone knows what the agent has been told |
| **the engine's adapter** | which hook takes a text, the form of the answer, how long it may be, what a compaction takes, what the conversation's file holds | only the program is so |

```
the program's hook       at a prompt, call c   the door reads the role's files
the door                 RecordGuidanceAsked   -> run    MessageHandedOver     or nothing, if nothing is due
the door                 answers the hook with the text of that event, or with nothing
```
**What is due** is the difference between the role as it is now and what the agent has; what it was told by hooks counts before what the start gave. A block that is taken back to its first text is due again. So the start gives one piece for each block.

- **The door answers from the reply to its own fact,** which holds the recorded event. So it is recorded before it is given (RUN-LIFE-001), and no answer is kept in memory.
- **The hook repeats its call:** the run knows it and records nothing; the door reads the event of that call from the run's store and gives the same text. *Two hooks at once:* the run decides one after the other, and for the second nothing is due.
- **It is no message.** It is not on its way, holds nothing up, belongs to no turn and answers nothing. At a prompt with a message the agent gets both, the guidance beside it.
- **The daemon is away:** nothing changes, since files and store are on the runner's side.
- **Out of the role** is only what the reading says is out: left out, no longer in the role, or its companion is no longer registered or trusted. A library, a bundle or a companion that cannot be read now is not out, and nothing is said. Companions are not asked again during a run: their blocks stay as at the start, and a change of theirs comes with the next run.
- **Commands, skills, hooks and servers** that change come with the next run.

**The exact words,** approved by the owner. The block that follows is the usual one (Library).

| Case | Before the block |
|---|---|
| changed | `[ctxloom] Every earlier text of the guidance block "testing#tdd" no longer holds. This one replaces it:` |
| new | `[ctxloom] New guidance, which holds from now on:` |
| out of the role | `[ctxloom] The guidance block "testing#tdd" no longer holds. Nothing replaces it.` No block follows |
| a part, not the last | `[ctxloom] NOT IN FORCE YET: piece 1 of 3 of a coming text of the guidance block "X". Only keep it; follow nothing in it for now. The text of "X" that you had before stays in force, every rule of it, until piece 3 has come.` |
| the last part | `[ctxloom] Piece 3 of 3 of the guidance block "X". The new text is now complete and IN FORCE from this answer on: follow every rule in pieces 1 to 3. What "X" said before piece 1 no longer holds.` |

The name is enough, without an id: among the blocks that hold it is unique for one agent, and the name of one that holds is never given to another. A new block may take the name of one that was taken out, since the agent was told of that.

**Long texts come in parts** (RUN-FEED-018), each in `<fragment-piece name="X" piece="1 of 3">`, one answer for each. Claude puts an answer over 10,000 characters into a file and shows only its beginning, so the run stops at 9,800. The earlier text holds until the last part. If the block changes in between, or a compaction comes, the parts begin anew.

**After a compaction** (RUN-FEED-017). It takes what hooks gave; the system prompt stays, with the text that the start gave, so an old rule is back. The fact comes when the compaction is done, since one that is about to begin can still be stopped. Then the replacements and the "no longer holds" are due again: with the next prompt, or in a long turn already after the next tool call, and then only what the compaction took. Every other change waits for the next prompt.

**After a typed clear** the program goes on with its system prompt and without what hooks gave. The new run knows that from its beginning, and the first prompt brings the difference (RUN-FEED-019). No message waits for it.

**When a worker goes on,** the conversation keeps the system prompt that it began with, and not the new launch's; what hooks gave still holds. The adapter reads both from the conversation's file, and RecordPrepared tells the run. The run before passes nothing on. If the conversation is gone and a new one begins, the launch's guidance is what the agent has `[inferred]`.

**The runner is killed** between the record and the answer: the next run looks into the conversation's file. It shows a hook's text exactly when the resumed agent knows it. If it is not there, it is due again.

**How long a hook waits:** 10 seconds in all. If reading the files takes over 3 seconds, the door asks nothing and answers with nothing: nothing is recorded, and it is due at the next prompt. Claude itself drops a hook after 30 seconds and sends the prompt without it.

**Accepted:** if the hook is killed or cut off after the record, or another hook of the person's blocks that prompt, the run believes that the agent was told, until the next compaction, clear or run. Recorded and not given can happen; given and not recorded cannot.

### What does not go through the record
A hook's answer that gives the agent nothing is given to it at once. The text of a turn while it is written is passed on to whoever watches; what a cut turn had written is read from the program's own record by the runner, or by the one that settles; what cannot be read there is lost. A stop that the store cannot take is carried out all the same.

### What happens at the same moment
Flows across all domains stand in Sessions, "How it flows". These are the run's own. m1 and m2 are messages.

**She presses Enter just as a wake is handed over** (RUN-FEED-014)
```
no turn runs                                   -> run    MessageHandedOver m1
her prompt               RecordTurnStarted     -> run    TurnStarted           names nothing
reactor agent-driver     MessageHandedOver     -> run    MessageGiven m1       it waits in the program, behind her turn
the program              RecordTurnEnded       -> run    TurnEnded             answers what it took: not m1
the program              RecordTurnStarted     -> run    TurnStarted (m1) ... TurnEnded settles m1
```
**A steer comes too late for the turn**
```
reactor agent-driver     MessageHandedOver m2  -> run    MessageGiven m2
the program              RecordTurnEnded (m1)  -> run    TurnEnded settles m1  m2 is "given", so the agent goes on
the program              RecordTurnStarted (m2)-> run    TurnStarted (m2) ... TurnEnded settles m2
```
**An interrupt to a child**
```
worker (policy)          PostMessage m2        -> run    MessagePosted m2, CutAsked
reactor agent-driver     CutAsked: writes the interrupt
the program              RecordTurnEnded (cut) -> run    TurnEnded, MessageHandedOver m2
```
If the turn has ended by itself just before, that end hands m2 over, and the interrupt does nothing. An urgent message is one write and needs no CutAsked.

**The end of a turn arrives before the report of the hand-over.** The turn's start names m1, so it is taken from "on its way"; its end settles it. RecordMessageGiven comes last, finds nothing on its way and records nothing.

**She breaks a turn off at her terminal** (RUN-TERMINAL-007)
```
the program's hook       RecordTurnEnded (interrupted, prompt A)  -> run    TurnEnded, MessageHandedOver m1
```
If something waited in the program itself, its prompt B can begin before that word comes: B is noted beside A, the word ends A and what began before it, and B runs on. A word for a prompt that does not run changes nothing.

**The word of a turn's end is missing at a terminal.** What waits is held:

| Why | Until |
|---|---|
| she sends queued messages with Ctrl+Enter, for which there is no hook | the end of the new turn, which ends both |
| ctxloom's hook for the turn's end fails or runs out of time; a hook of her own blocks her prompt, so that no turn began | Claude says that it is idle, 60 seconds later (tried, Agents), or her next turn ends |
| she pressed Esc, and the hook Interrupt failed, or her Claude is older than 2.1.335 and has none: Claude does not say then that it is idle | her next turn ends |
| the word of the end is lost, and she has typed text that she does not send: the same | her next turn ends |
| the program ends | the next run, which is passed what is owed |

Accepted: where only her next turn ends the wait, a wake is held without an end if she sends nothing more. No alarm asks the program for its state. It is not lost: it shows as waiting, and the end of any later turn, a clear or an exit frees it. The same at a usage limit after which her program does not go on by itself.

**The conversation holds a message, unanswered, and the program does not go on with it.** It was cut on purpose; or the turn ended in an API error more than six hours ago; or a hook, the limit of turns or plan mode stopped it. The look finds it: it is *known*, is not written again under its id, which Claude would swallow, and gets no new one. Nothing waits for it. The agent sees it in its conversation when the next message comes. Accepted: until then it shows as unanswered.

A child stays idle then, which is an exception to WORKER-LOST. If its spawning worker waits for an answer, the timer on that answer goes on (Workers): after the time without a sign of life (`child.answer-time`) the child's own agent is asked for its status, which wakes it, and with that message it sees the cut one; if it stays silent, its spawning worker is told after the third such time. If no answer is owed, because the cut turn was on a message of the person's or of one of its own
children, nobody is told: the list shows the message as unanswered.

**The look fails,** because the file cannot be read: the text is written under its own id. If the conversation held it after all, a child's Claude makes no second turn of it.

**After a typed clear** the new run goes on in the same process with a key of its own, which the daemon makes when the old session has ended, for the first run of this worker's next session only. Its messages come from the worker, once that has heard both of the end before and of this beginning (WORKER-MAIL-001), and wait for nothing else. A message that was still in the program's own queue survives the clear, and the program takes it up in the new conversation. If the word of that turn comes first, the new run remembers the id, and when the message comes from the worker it is not written. If the message comes first, the reactor looks into both conversations: that the new one holds it is enough, of the old one only that it has answered it. Accepted: a text can then come twice, if she pressed Enter at the very moment of
its hand-over, typed the clear in that same turn, and the worker was quicker than the program. It is never lost.

## The life of a run
| Step | What happens |
|---|---|
| **Launch** | The session wants a start, and one reactor judges it for every start, with every check made and every refusal said at once (Sessions). |
| **Compared** | The daemon has judged and put together what the agent is told, and the start's command holds it. Only the entries of servers are read again by the runner, since one can hold a secret and must not travel. It compares them with those that were judged, by the ids of their content. If they differ, nothing is launched and a new start is wanted, three times at most `[inferred]`; then the start is refused, and the inbox says what differs. |
| **Recorded first** | The run records what it was launched with. |
| **Set up** | The run carries out the launch: it sets up the host or a container, connects the agent's input and output (the person's terminal, or the pipes that the runner speaks through), and starts the agent there. Where it is to run is given to it; it does not choose. A container is made for one run and ends with it; the agent's own repository for version control stays for the worker's next run (Isolation). |
| **At work** | Turns, one at a time, each recorded when it starts and when it ends, with why it stopped. What an agent in a container committed comes into the project at each end of a turn, and before a message of its leaves or a child of its starts. The runner does that; at which step is open, with a recommendation (Isolation, "Version control"). |
| **Ended** | Once and for good. The end says how: exited, killed by a signal (a failure, unless a stop was asked for), stopped, could not start, usage limit, cleared, finished, upgrade, runner lost. Resuming the session makes a new run. |

**One way back to work.** A child's run may be cut off in a turn by a crash of its runner or its agent (any end in a turn that nobody asked for,
whatever the exit code), by a usage limit, or by an
incompatible upgrade. A program that waits out a usage limit and resumes by itself keeps its run; the adapter says which do. Otherwise the session wants a new run, which resumes it. After a crash it waits a little longer each
time, and gives up when the next try would come after a set time, which is then in the person's inbox and is told to its spawning worker in one message; after a limit it waits until the limit lifts. In the new run the agent goes on
with the turn that was cut, and is given only what its own conversation does not hold (see "Handing something over"). So a crash, a limit and an upgrade need no states of their own in the run.

A worker that a person types into waits for the person instead: its next run starts when they resume it, and is passed what is owed as any other is. At a usage
limit it is left to its program.

A child that was idle had nothing cut off: its old agent is ended, and its next message starts the new run.

A one-off request has no next run. At a usage limit it ends at once, with an exit code of its own, and says when the limit lifts. ctxloom's
own short runs are tried again later.

## Handing something over
A message goes the way that angzarr has for every act. Guidance that changes is recorded first too, and given as the answer to a hook ("Guidance that changes during a run").

1. **Intent.** The worker has a message posted, and the run records it as waiting, unless it can be given at once. The same send is recognised by its id. When its turn comes, the run
   records it as **handed over**.
2. **Act.** Only then does the program's adapter give it to the agent.
3. **Confirm.** The adapter says that the program has presented it to the agent. That a hook answered, or that a pipe took the text, is no proof.
4. **Close.** The run records that it was given. The worker is done with a message only when a turn has answered it, or was cut on purpose after it had taken it.

Before anything is given that was handed over once already by this runner, or that was passed to a run before this one, the program's adapter is asked whether the program has
presented it. It is asked when the message's turn has come, and not before the launch. The adapter has two answers, as an angzarr reactor has:

| Answer | When | What happens |
|---|---|---|
| **presented** | the program's own record of the conversation holds it, by its id | It is recorded as given, and not given again; a child goes on with the turn that was cut. If the conversation holds its answer too, the worker is told that it is answered. |
| **deliver** | the record does not hold it, or the adapter cannot say | It is given, under the same id and without a mark. |

"Deliver" is the answer of every adapter that does not look for itself. The rule is one for every worker, a person's own too.

For Claude Code the adapter looks for the message's id in the conversation's file, and starts the program with `CLAUDE_CODE_RESUME_INTERRUPTED_TURN`, so that it
goes on by itself. That is left out when the turn was cut on purpose, and when the conversation's last turn is over (RUN-FEED-012): a program that is told to go on with nothing says nothing. Tried with version 2.1.358 on Linux, ended by force at different moments: the message
was in the file exactly when the resumed agent knew it, and a turn that was cut in a tool call was finished without a word from ctxloom.

Which messages a turn has answered is told to the worker, and which a cut turn had taken; what it is not told of is still owed. The session is told at the end of the run whether something is left.

- **The more urgent goes first**, then the oldest. Nothing passes a clear that was sent before it.
- **A second offer.** angzarr may offer a hand-over again. In another process nothing is done with it; in the same one the receiver recognises it ("Its reactor").
- **What an agent refuses is offered again** after the end of its next turn, and otherwise goes to the next run. When that is, or
  whether it comes, is the agent's own affair; ctxloom promises no moment.
- **What was cut on purpose is not given again.** A stop or a closed terminal cuts a turn; its message stays in the agent's own conversation,
  and the next run waits for a word.
- **What no turn had taken at a stop goes to the next run** (WORKER-MAIL-004), unless its conversation holds it: then it is not repeated, and the agent knows it. A child's Claude names
  the ids that a turn took and those that it answered (tried, Agents); at a terminal the hook of each prompt names them, and whether it does so for a steer is still to be tried.
- **A run that is stopping or ending takes nothing more.** It refuses a message from StopAsked or EndAsked on, and the worker has it for the next run (WORKER-MAIL-002).
- **A closed terminal is a stop.** The runner sees that the terminal is gone and gives its own run StopRun; so StopAsked stands before RunEnded, which says that the turn was cut
  on purpose. The session needs no message of its own for it: that of a person's own worker rests after every end, until she resumes it.
- **A clear ends the session, and with it the run.** It waits until the turn that is running has ended. The worker stays, with its name and its role. Its next session begins empty,
  with the current guidance, and its run gets the messages that are still owed. When ctxloom clears, it starts the program anew. When a person types
  a clear, the program goes on; the runner sees it, and records the end of the one and the start of the other.
- **Guidance that changed is told**, once for each change, with the next prompt, and only the blocks that changed.
- **Guidance that a compaction took is given again**, once, and never what was said. What a compaction takes differs from program to program; the adapter says so.

### Ways of delivery in each program
The four words are ctxloom's own. ACP's version 1 knows a prompt and a cancel and does not say what a second prompt does during a turn; its
draft of version 2 allows one, and leaves queueing and steering to a later proposal. When ACP names them, ctxloom takes its words. Each program has
its own levers. The program's adapter says which
it has, and does the rest; what else an adapter answers is in [Agents](../agents/agents-design.md).

| Way | Claude Code, a child | Claude Code, in a terminal | opencode | Another ACP agent |
|---|---|---|---|---|
| **Wake** | held by the run until the turn is over, then priority `later` | the same | held until the turn ends, then a prompt | the same |
| **Steer** | priority `next` | priority `next` | a prompt during the turn, which joins it | the same if a second prompt joins; else a wake |
| **Urgent** | priority `now` | priority `now` | a steer | a steer or a wake |
| **Interrupt** | an interrupt request, then a new turn | urgent | `session/cancel`, then a prompt | the same |

Claude Code at a terminal takes its messages through Claude's own message socket (RUN-TERMINAL-004), which Claude does not document and a new version may change; not through hooks, which cannot wake a program that waits. Outside a turn a message starts one at the prompt; in a turn ctxloom holds a wake until the turn is over, a steer comes at the next step, an urgent message and an interrupt at once. If a wake meets a turn all the same, Claude puts it behind that turn.

## Stopping
A stop does not wait behind a start or a hand-over that hangs: the reactor begins each act and returns. It comes after the start that it belongs to
and ends whatever has been started; if there is nothing yet, the run ends at once. A stop asks the agent to end, and after a time ends it with everything it started. It
acts even if it cannot be recorded, as on a full disk, and is recorded afterwards.

If the run has not ended within a set time, the daemon ends the runner's process, and a runner that settles the run ends the agent (Sessions). A run that has
ended already is no error: the answer says so.

## An ask
| Where | How it asks |
|---|---|
| **A child or a one-off request, Claude Code** | through a tool of ctxloom's that Claude calls for a permission, served by its runner |
| **A child or a one-off request that speaks ACP, such as opencode** | with ACP's permission request, to its runner |
| **A worker a person types into** | on its own screen, to that person. ctxloom is not asked |

The run records the ask, and the inbox, which follows the run, shows it (Asks); the turn waits. The run decides when that has lasted too long
and **declines** the ask, also while the daemon is away. Time in which the computer sleeps does not count (RUN-ASK-008): the runner's timer runs on a clock that stands still meanwhile, so "until when" is the time
at which the ask ends if the computer stays awake. A computer that is switched off ends the run, and the ask with it. An answer that comes after that changes nothing, and the person is told how the ask ended. One that cannot reach the runner is not kept, and the person is told so. An answer
"for this session" or "always" is passed to the program, which keeps it or not; ctxloom keeps none. A one-off request whose
ask nobody answers ends, with an exit code of its own, and names the ask. An ask whose turn is interrupted is closed with the turn.

## When something breaks
| What | Then |
|---|---|
| **The daemon is gone** | The agent works on, results wait, and a tool that needs the daemon's answer is refused. After a crash its supervisor starts it again. |
| **It is back** | The runner connects. It is given what waited for it, and delivers the results and events that were waiting. |
| **The runner is gone** | The daemon starts a runner that settles: it records in the store that the run was lost, brings in what an agent in a container had committed, once that container is gone (Isolation), delivers what was not delivered, and exits. It begins no run; whether one is wanted the session decides when it hears of the end. |
| **The agent still works then** | It is ended first, with everything it started. If ctxloom cannot reach it to end it, nothing starts until it has exited and the person resumes, and she is told where it runs. |
| **The runner is silent, but its process is there** | It is not lost: the computer slept, or the daemon is away. |
| **The store of a run that has not properly ended cannot be opened** | Nothing starts and the person is told. On their word it is set aside, and the worker goes on with a new one. The store of a run that ended is not opened for a start, so damage there keeps nothing from starting (the owner, 30 December): what is owed stands in the worker, the conversation is the program's. Accepted: such damage is not reported, and that run's transcript may not be readable later. |
| **The whole machine restarts** | The person's first ctxloom command starts the daemon, which then takes up the children that were cut off. |

**The daemon resumes from its own events.** Restarts that are due, the time a limit lifts, stops, messages that are still owed, and wishes not
yet sent are all recorded, so after any restart it goes on where it was. Nothing it must still do is kept in memory only. It does not exit when idle. One thing
its events cannot tell is whether a runner's process still exists.

**How a loss is noticed.** The runner holds a lock that its agent does not inherit, and which process holds it stands in it
`[inferred]`. The daemon waits for that lock, which the system frees when the runner's process ends. When the daemon starts, it
looks only at the runs that its sessions show as running, ending or not settled.

**How an agent's exit is known.** While the runner lives, it is the agent's parent and is told. After a runner's crash, the program's
adapter is asked whether the worker's agent still runs. Claude Code keeps a file in the worker's home for each of its running processes,
with the process number, its start time and the place in which that number holds; its adapter reads that file. The file goes at a clean
exit and stays after a kill, so the adapter checks the number and the start time against the system. opencode has no such file: a child of it ends when its
runner is gone, because its input is closed, and otherwise the number and the start time that the runner recorded are compared `[inferred]` (Agents). How a program's adapter knows is its own matter; the runner and the daemon only ask. An agent in a
container is asked about at the container runtime, and ended there, by the container's name as AgentStarted has it. If the runner was killed before that was recorded, the container is found by the run's name, which it carries as a label. If the agent lives where ctxloom cannot end it, nothing starts before it has exited. The agent's
log is no proof: a silent agent may be thinking or running a long command.

## Relies on
- **angzarr**: an aggregate whose streams another process has, reached through a connection that ctxloom hands in; policies that deliver at least once, wait while the other side cannot be reached and give nothing up then; projectors of the daemon that follow a run over that connection `[inferred]`; recording facts and reading the record over gRPC behind
  a gate that knows the caller; catching up and putting back are calls that ctxloom makes; a store of an older version can be read.
- **Sessions** for the decision to launch and what follows an end. **Workers** for the messages that are owed, for who may stop or clear, and for whether a child that thinks it has finished is closed. **Isolation** for the container and for keeping the store out of
  reach. **Agents** for starting, feeding and stopping one program, and for telling whether it still runs. **Asks** for who may answer.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| Who records a run | The run is recorded by its runner | in the daemon's store | Each side saves its own decision before telling the other |
| Files that change between the judgement and the launch | What was judged is launched: the event of the start holds the text, the hooks and the denials whole. Only server entries are read by the runner and compared by content id `[inferred]` | Ids alone, with everything read and compared again by the runner, the design until 29 December 2026; the text in a file named by its content | An event is complete for whoever acts on it, a guard cannot vanish unseen, and no secret is copied. Accepted: about 65 KB for each start of a large role |
| Where the runner lives | One runner for each worker, a process of its own | in the daemon; one for all workers | One crash or upgrade must not end every agent's turn |
| A closed terminal | Closing the terminal stops its agent | a separate runner that a terminal joins and leaves | Nothing stands between the person and the agent's screen. Accepted: a closed window ends the work |
| How long the start of a worker's agent at a terminal may take | No time limit until the program has started: she may be sitting before a login or a dialog | The time of a child's start | A person's wait is her own. As today (RUN-TERMINAL-001) |
| Ctrl-C, and a signal to `ctxloom run` | Ctrl-C is the program's, and ctxloom does nothing with it. SIGTERM and SIGHUP to the command are a stop, as a closed terminal is | Ctrl-C ends the run | The program knows what Ctrl-C means at its screen. As today (RUN-TERMINAL-002) |
| What `ctxloom run` says and returns when the agent ends | At every end but her own closing of the terminal: one line that says why it ended and how to resume. The exit code is the program's; after a stop by a signal 128 and the signal; a refusal 1 | Silence; always 0 | She learns at the shell what happened and what to type. As today (RUN-TERMINAL-003) |
| Where the runner's technical lines go while an agent runs | Into the run's log, beside its record; nothing about ctxloom's own connection is written to the terminal, at her own worker as at a one-off request. After the end one plain sentence, only if something concerns her (RUN-TERMINAL-005) | One plain sentence at once: it is written over the program's screen; as it is, with every line on the terminal | "Into the run's log": the owner, 31 December. She can do nothing about it, and the agent works on. Accepted: she learns only at the end, or from the log, that the daemon was away |
| Order of a hand-over | Recorded, handed over by the program's adapter, confirmed by it, closed | Handed over, then recorded; closed without being confirmed | It is angzarr's order for every act, so that one mechanism serves messages and guidance |
| What the reactor that holds the agent keeps in memory | Handles, and nothing else. The run's fold knows what was given and which turn runs; a repeat is recognised by whoever receives it | A record of messages and turns beside the run's, as it was built: the two disagreed, and a wake waited for ever; the key of the last act | The owner's rule: a reactor has no state of its own, a process's handle is allowed. Accepted: a text can come twice at a terminal after a full disk |
| By what an agent in a container is known | By its container's name, which AgentStarted carries in place of process number and start time. The owner, 31 December: "Record the container's name" | The number and start time of the process that the runner started | That process is the container runtime's, and its end says nothing about the agent. The name ends the agent and clears away after a crash |
| How guidance that changed reaches a running agent | Quietly with the next prompt, as the answer to the program's hook. The run decides and records it first; the runner only answers the hook that waits | A text of its own, which begins a turn | The owner, 31 December: "With the next prompt, decided by the run" |
| Who answers the hook | The runner's door, from the reply to its own fact | `agent-driver`, on the event | The reactor would have to keep answers in memory for a call that is repeated |
| What the agent is told of the earlier text | That every earlier text of the block with that name no longer holds, and what replaces it, or that nothing does | The new text alone; an id for each text | The owner, 31 December: "on replacement we can tell the llm to invalidate the prior guidance by that guidance's id/name", "and replace it with attached". Tried: followed 5 of 5, and never mentioned to the person |
| When guidance that a compaction took comes back in a long turn | After the next tool call, and only what it took (RUN-FEED-017) | With the next prompt, as every other change | The owner, 31 December. An old rule would hold again until the turn ends |
| A long text | In parts, and the earlier one holds until the last has come (RUN-FEED-018) | The whole text in a file that the program makes of it | The agent would see only its beginning. The first wording of the parts was followed 1 of 3 times, this one 5 of 5 |
| When a turn runs | When the program says so: its start and its end, with the ids it names | It is expected, when the program is told to go on or was given something | An expected turn that never came held back everything after it |
| A wake for an agent at a terminal that is in a turn | ctxloom holds it until the turn is over (RUN-TERMINAL-006) | It is posted at once, and the program keeps it for after the turn | The owner, 31 December: "ctxloom holds it until the turn is over". Accepted: a missing word of the turn's end holds it back |
| After a turn that failed, with the agent still there | The next message goes (RUN-FEED-015) | What waits is held until a turn was completed | "Go on with the next message": the owner, 31 December. Accepted: with a login that is gone each message is tried once and fails |
| How the turn is cut for an interrupt | An event of its own, CutAsked; the message goes when the turn has ended | The message displaces the one on its way | Text and interrupt go through one pipe, so nothing overtakes a write that hangs. The owner, 31 December, as part of the design |
| A message that the conversation holds, unanswered, and that the program does not go on with | It stays as it is and holds nothing up; the agent sees it with the next message | Written again under a new id; a wait for its turn | A second copy tells the agent what it has. Accepted: it shows as unanswered until the next message |
| Going on after a cut | One way back after a crash, a limit and an upgrade | a paused run | One mechanism. Accepted: the agent's background processes end |
| A leftover agent | An agent without its runner is ended | a new runner picks it up | What it did unrecorded cannot be recovered |
| What a clear is | A clear is a new session of the same worker | an emptied session; a new name for the worker | Nothing to order, and fresh guidance by itself. A clear takes as long as a start |
| Unsent results | A runner that settles the run sends what is left | a helper process | No second kind of process |
| Old run stores | Run stores are kept until the person removes the worker | deleted when the worker has ended | The end of a worker is no wish to lose its history. Accepted: disk use |
| When a clear takes effect | When the running turn has ended | It cuts the turn | A clear should lose no work. Accepted: it can take long, and a turn that hangs must be stopped by hand |
| How it is known after a crash whether a message arrived | The program's adapter looks in the program's own conversation | The run's own record alone | Only the conversation says what a resumed agent knows. Accepted: ctxloom depends on a record whose format is the program's |
| What is done when the adapter cannot say | The text is given, under the same id. That is the default answer of every adapter, and one that can look for itself overrides it | Given again and marked as a retry; put in the person's inbox as perhaps lost; not given | At least once, as with angzarr, and one answer for every worker. Accepted: an agent can be told a thing twice, and knows it by the id |
| Where a message can come twice all the same | Three named exceptions to RUN-FEED-001 and WORKER-MAIL-001. *At a terminal*, a write of which nobody can tell whether it arrived, or that the program still had in its own queue at a typed clear; and a disk that was full at that moment. *After a clear*, a message that was answered, when the runner was killed before that was recorded: the new conversation knows nothing of the answer, and it is given again | A record beside the run's; looking into the conversation before the clear | The owner, 31 December: accepted. Each needs a crash or a rare coincidence, and nothing is lost |
| How a child goes on with a turn that was cut | By itself; the adapter starts the program so that it does | The messages again; a short text of ctxloom's | Nothing is told twice, and ctxloom puts no words into the session |
| A message whose turn was cut on purpose | Not given again | Given again | Whoever stopped it had a reason, and the message is still in the agent's own conversation. Accepted: a resumed worker waits for a word |
| What a run holds of the messages | A working copy: the worker holds them until a turn has answered them | The run alone; none, with each asked for when its turn comes | A turn can end while the daemon is away, and the next message is due then. Accepted: a text stands in the worker's record and in the run's |
| When the conversation is asked whether it holds a message | When that message is to be given | Before the program is launched, for all at once | The messages come to the run after it was started. Only one that was passed to a run before is asked about |
| A message that comes to a run that is stopping or ending | Refused, and the worker has it for the next run (WORKER-MAIL-002) | Taken until the run is over | It would lie in a run that gives nothing more, and nobody would start the worker for it |
| Who says that an agent has finished | The agent, in its run, by a tool whose call is a fact: never refused, and kept while the daemon is away. The run ends only when its spawning worker's agent has agreed (Workers) | ctxloom, from an agent that is quiet; a command, which needs the daemon's answer | The owner, 31 December: "the run would think its finished (its session is finished, but the run makes the decision via llm), it needs to go to orchestrator asynchronously, who can support it and issue the event to confirm" |
| A turn that runs when the session has finished | May end; then the program is ended, as at a clear | Cut, as at a stop | The claim is made inside a turn, and a quick yes should not cut it |
| A message that the agent refuses | Offered again after the end of the agent's next turn, at a moment that ctxloom does not promise | Kept for the next run | The agent is alive and could take it a minute later |
| An ask that nobody answers in time | Declined and closed | Kept open for a late answer; waiting without end | ctxloom would have to remember answers, which is the program's business. Accepted: no yes in the morning; the agent asks again |
| Time in which the computer sleeps, while an ask waits | Does not count towards the time that the ask waits (RUN-ASK-008) | It counts, as on the clock on the wall | Nobody could answer meanwhile. The owner, 31 December, of the 5 minutes: time in which the computer sleeps does not count |
| "For this session" and "always" | Passed to the program | Kept by ctxloom | ctxloom only relays an answer |
| How it is known that an agent still runs | The program's adapter is asked; for Claude Code it reads Claude's own file | A lock that the agent holds; the agent's log | Each program knows best. A silent log proves nothing |
| How a wish reaches the runner | A policy in the daemon follows the session, and one of its own follows the worker for the messages; each sends the run a command or a fact, over the connection that the runner opened | The runner follows its worker's events over NATS, decided and withdrawn on 29 December 2026; a command over NATS, the design before; the daemon calls the runner | Run, session and worker are aggregates like any others, and a policy is the normal way between two. No second program, no subscription for each run, and no address of the runner's. Accepted: while the daemon is away nothing new reaches an agent |
| Who judges whether a wish still counts | The run, which refuses what is over or came twice | The policy, by a look at the session's record for each event | A policy sees the event alone and decides nothing, and a look for each event grows with the session's history |
| Whether events cross between daemon and runner | Only to projectors, to be shown: the runner delivers its run's events to the daemon's. For what the other side has to do, commands and facts cross, and each side's policies follow its own events | The events cross over JetStream, and the policy sits with the receiver; each side's events go out to JetStream and back to its own policies | What waits lies in the sender's own store, for as long as it takes; JetStream forgets after a time, and what waits for one absent runner can hold up the others. Accepted: ctxloom does not exercise the event bus that angzarr's distributed form uses |
| Over what commands and facts travel | gRPC, over the runner's connection | angzarr's command bus over NATS, the design until 29 December 2026 | They want an answer, and angzarr's distributed form sends them over gRPC |
| How recorded events are read from another process | angzarr's gRPC, which hands them out in books of limited size | Reading the other's store file; a service of ctxloom's own | One way for every reader, behind one gate, and only the daemon opens its store. It is for reading what is recorded; of what is new in a run the daemon's projectors are told over the runner's connection. A run store is opened by a runner only: for a run whose runner is dead one is started, which settles or delivers it. People's own programs, such as the command line and an editor, get ctxloom's answers and never raw events |
| How a runner's facts, commands and queries reach the daemon | gRPC, at a door of the daemon's for runners only | Over NATS | All three want an answer |
| How the agent's hooks reach the runner | gRPC, a service of ctxloom's own | Through angzarr | The service simply has no call to stop a run or answer an ask |
| How ctxloom's tools reach the daemon | Through the agent's runner, with the same key as its hooks; a message, and the claim that the agent has finished, by way of the run's record | Straight to the daemon | One opening in a container's wall, and an agent cannot pose as another worker's. Accepted: every call takes one step more |
| How runners are kept apart at the daemon's door | A key for each run, which names its worker `[inferred]` | One key for all runners, with the worker's name in each call | angzarr's gate sees the key and not the name, so with one key it could not tell them apart |
| How the list of calls open to an agent is held to | A scenario, though it speaks of internals | A unit test | It stays visible with the requirement. Accepted: it may need review or revision when the service changes |
| An upgrade | The protocol's version decides: compatible runs go on, others are ended and started again | Always ending runs | An upgrade should not cost a turn where it need not |
| A turn that is running at an incompatible upgrade | May finish, for a set time | Cut at once; finish, however long | Little work is lost, and a person's terminal does not close in mid-sentence. Accepted: until then messages wait |
| What ctxloom's own short runs may use | No tools | The agent's tools | They read what a contained agent wrote, and a misled agent could have left an instruction there. Accepted: none known |
| Times after which ctxloom acts by itself | Each is a setting: an ask 5 minutes, not counting the time in which the computer sleeps, giving up 24 hours, the longest wait before a new start 5 minutes, reacting to a stop 10 seconds, finishing a turn at an incompatible upgrade 10 minutes, waiting at `daemon stop` for a daemon that is starting 15 seconds, making a title 90 seconds, waiting at a close for a child's run beyond its time to stop 3 seconds, silence of a spawned worker's agent 30 minutes, counted from its last sign of life, for each of three waits, the setting `child.answer-time` `[inferred]` (Workers) | Fixed times | Nobody can know beforehand what is right for each person's work. Accepted: nine settings to document and test |
| Where the record of a one-off request lies, and when it goes | Its run in a store file of its own, as every run, its session in the daemon's; both go by age, with the command that removes old closed workers | Among a worker's runs; deleted at its end | It belongs to no worker, and what happened can still be looked up. Accepted: disk use until the person removes it |
| A role that says container when none can be had | Refused, naming the reason | Asking whether the host will do | A yes given in a hurry would take the wall away. Accepted: such children wait until it is repaired |
| A stop of a run that has ended | Succeeds, and says that there was nothing to stop | Refused | What was wanted is already so, and an agent can always end a moment earlier. Accepted: stopping the wrong worker looks like success |

## Open Questions & Future Decisions
1. Do ctxloom's own short runs, for a title or a distilled form, keep a record as a one-off request does? Proposed: the same store and the same
   removal by age. They have no session (Sessions).
2. How large may a finished turn be? It is delivered to the daemon's projectors over gRPC, where the limit is ctxloom's to set.

To be tested with the real programs before it is built:
- Whether the hook of a prompt at a terminal names a steer, and whether two wakes at once have a hook each.
- Whether a message that is written before the program has gone on with a cut turn is answered in that same turn; the end of the turn names both then.
- From which moment a text that reaches a worker at a terminal through Claude's message socket can be found in Claude Code's conversation file. Until that is known the
  adapter answers "deliver" for it. The same for opencode (Agents has the list for that program).
- Whether a child Claude Code waits out a usage limit when it is started with `CLAUDE_CODE_RETRY_WATCHDOG`, as documented, and
  says until when.
- What the program of a worker at a terminal shows of its text while it writes.
- Claude Code's file for a running process, on macOS and Windows. It was tried on Linux, also for a child, and is undocumented, so a new
  version may change it. Ending a leftover agent in the same places, and one whose place is a dev container that shares the worker's data.
