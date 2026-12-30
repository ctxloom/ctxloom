---
parent: high-level-design
prefix: RUN
---
# Runs

`[inferred]` marks what the owner has not confirmed.

## Purpose
A run is one life of an agent within a conversation, from its launch to its end. A worker has one conversation at a time, and a
conversation one run at a time. A one-off request, and each of ctxloom's own short runs, is a run without a worker, and it belongs to none: it is never
resumed, and nothing waits for it. Its record lies in a store of its own. Which role a one-off request runs is for the part Workers to say. ctxloom's own short runs, for a title or a distilled form, use no tools
(Isolation). This part decides, while the agent lives, what
it is given and when, and records what it did. It does **not** decide whether a run may start, or what follows its end
(Workers), who may answer an ask (Asks), what the container lets through (Isolation), or how one program is spoken to
(Agents). The words stand in the [high-level design](../../high-level-design.md).

## More words
| Word | Meaning here |
|---|---|
| **Turn** | One round of the agent's work: it is given something, works, and stops. ACP's word. |
| **Hand-over** | Giving a text to the agent: a message or guidance. |
| **Guidance** | The static context: rules, instructions, what the role loads. Never the conversation, its messages or its results. |
| **Wish** | What the daemon wants of a run: post this, stop. |
| **Result** | What the runner tells the daemon: a turn ended, an ask was raised, the run ended. |
| **Way of delivery** | When a message reaches a busy agent. *Wake*: at the next turn. *Steer*: into the turn that is running. *Urgent*: the turn ends at its next point, then a new one starts. *Interrupt*: the turn is cut now. What an agent cannot do is lowered step by step to what it can, at the least to a wake, which every agent takes. Never raised, never refused; the sender is told. |

## How it fits together
```mermaid
flowchart LR
  daemon[Daemon: workers, asks] -->|wishes| run
  subgraph runner[Runner, one process for each worker]
    run[Run: aggregate] -->|events| act[Reactors: start, hand over, stop]
    run -->|events| tell[Policy: results]
    svc[Service for the agent] -->|facts| run
    run --- store[(Run store)]
  end
  tell -->|results| daemon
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
- **Run and worker are two aggregates, and policies carry messages between them.** What is wished of a run (a message, an answer to an ask, a stop, a clear) is an event of the worker, in the daemon's store; a policy
  there sends it to the run as a command. The event names the run, and the policy reads nothing else. Whether a wish still counts is the run's to decide: it knows a message by its id and an ask by its call, so what comes twice
  changes nothing twice, and what comes after its end it refuses. The other way a policy in the runner sends the worker facts.
- **The policies are fed from JetStream.** Daemon and runner each publish their events there once they are recorded, and each side's policies take only the events of their own side. The bus brings the event itself. Until angzarr can feed a policy so, it is fed by function calls inside its process.
- **Commands, facts and questions go over one gRPC connection that the runner opens** and opens again when it breaks. The daemon hands a command to the connection of the run that the command names. Where there is none, what is meant for that run waits in the daemon, and only that.
- **What it reports and asks goes over gRPC**, to a door of the daemon's for runners only: its reports are facts in the worker's record, and its questions
  are ctxloom's own service. "Stop taken" and "clear taken" are such facts, and the daemon waits for them before it answers the person. The runner looks up the daemon's address anew at each attempt, since it changes at each start.
- **If NATS or the daemon is away**, the runner keeps the agent working, records as before, and connects again. A runner's store may go only when all its messages are delivered.
- **Keys.** At the daemon's door each run shows a key of its own that names its worker, so that it can speak only for that worker, read only its record and be given only its commands `[inferred]`. No agent is given one. Keys
  are handed out and checked in one place only.
- **The two agree on a protocol version** when they connect. If it is compatible, the run goes on. If not, the runner lets the turn
  finish for a set time, then ends the run, and the worker goes on with the new version. Until then the daemon cannot speak to it: messages
  wait, and a stop ends its process.
- **It listens for its own agent only**, through a gRPC service of ctxloom's own, not through angzarr. The agent's hooks report
  there and get their answer there, a child asks there for a permission, and ctxloom's tools are called there; the runner passes a tool's
  call on to the daemon in the name of its own worker. The contract has no call to stop a run, except a tool that ends one of the worker's own children, and none to
  answer an ask; a test holds it to its list of calls. Each run's agent has one key of its own, for all of these, refused everywhere else. A repeated call has the same id and gets the same answer.
- **What comes in there is the agent's claim.** The exit, the conversation's id and a usage limit are taken from the program's
  process or stream where they can be.
- **The store holds the worker's runs**, one stream for each. An agent in a container cannot reach it; outside one that is a
  guard and not a wall. Only removing the worker deletes it. A one-off request has a store of its own beside those of the workers, which the command that
  removes old closed workers takes away by age.

## The life of a run
| Step | What happens |
|---|---|
| **Launch** | The part Workers decides that it may start, with every check made and every refusal said at once. |
| **Compared** | The daemon judged the role from the files, and the runner reads them again to give the items, since a server's entry can hold a secret and must not travel. So the runner first compares the servers, the hooks and the denied tools that it finds with those that were judged, by the ids of their content. If they differ, nothing is launched and the daemon is asked to judge anew, three times at most `[inferred]`; then the start is refused, and the inbox says what differs. |
| **Recorded first** | The run records what it was launched with. |
| **Set up** | The run carries out the launch: it sets up the host or a container, connects the agent's input and output (the person's terminal, or the pipes that the runner speaks through), and starts the agent there. Where it is to run is given to it; it does not choose. A container is made for one run and ends with it. |
| **At work** | Turns, one at a time, each recorded when it starts and when it ends, with why it stopped. |
| **Ended** | Once and for good. The end says how: exited, killed by a signal (a failure, unless a stop was asked for), stopped, could not start, usage limit, cleared, upgrade, runner lost. Resuming the conversation makes a new run. |

**One way back to work.** A child's run may be cut off in a turn by a crash of its runner or its agent (any end in a turn that nobody asked for,
whatever the exit code), by a usage limit, or by an
incompatible upgrade. A program that waits out a usage limit and resumes by itself keeps its run; the adapter says which do. Otherwise the part Workers starts a new run that resumes the conversation. After a crash it waits a little longer each
time, and gives up after a set time, which it puts in the person's inbox and tells its orchestrator in one message; after a limit, until the limit lifts. In the new run the agent goes on
with the turn that was cut, and is given only what its conversation does not hold (see "Handing something over"). So a crash, a limit and an upgrade need no states of their own in the run.

A worker that a person types into waits for the person instead: its next run starts when they resume it, and settles its messages as any other does. At a usage
limit it is left to its program.

A child that was idle had nothing cut off: its old agent is ended, and its next message starts the new run.

A one-off request has no next run. At a usage limit it ends at once, with an exit code of its own, and says when the limit lifts. ctxloom's
own short runs are tried again later.

## Handing something over
Messages, and guidance given while the agent runs, go the same way, the one that angzarr has for every act.

1. **Intent.** The daemon wishes a message posted, and the run records it as waiting. The same send is recognised by its id. When its turn comes, the run
   records it as **handed over**.
2. **Act.** Only then does the program's adapter give it to the agent.
3. **Confirm.** The adapter says that the program has presented it to the agent. That a hook answered, or that a pipe took the text, is no proof.
4. **Close.** The run records that it was taken, and is done with it.

Before anything is given that was handed over once already, by this runner or by one before it, the program's adapter is asked whether the program has
presented it. The adapter has two answers, as an angzarr reactor has:

| Answer | When | What happens |
|---|---|---|
| **presented** | the program's own record of the conversation holds it, by its id | It is recorded as taken and not given again; a child goes on with the turn that was cut. |
| **deliver** | the record does not hold it, or the adapter cannot say | It is given, under the same id and without a mark. |

"Deliver" is the answer of every adapter that does not look for itself. The rule is one for every worker, a person's own too.

For Claude Code the adapter looks for the message's id in the conversation's file, and starts the program with `CLAUDE_CODE_RESUME_INTERRUPTED_TURN`, so that it
goes on by itself. That is left out when the turn was cut on purpose. Tried with version 2.1.358 on Linux, ended by force at different moments: the message
was in the file exactly when the resumed agent knew it, and a turn that was cut in a tool call was finished without a word from ctxloom.

What was taken is told to the daemon, so the part Workers knows what an ended run never took.

- **The more urgent goes first**, then the oldest. Nothing passes a clear that was sent before it.
- **A second offer asks first.** angzarr may offer a hand-over again. What this runner has seen presented is skipped; for the rest the adapter is asked, as
  above. Only the process that began a run hands over in it.
- **What an agent refuses is offered again** when the agent next takes a prompt, and otherwise goes to the worker's next run. When that is, or
  whether it comes, is the agent's own affair; ctxloom promises no moment.
- **What was cut on purpose is not given again.** A stop or a closed terminal cuts a turn; its message stays in the conversation,
  and the next run waits for a word.
- **A clear ends the conversation, and with it the run.** It waits until the turn that is running has ended. The worker stays, with its name and its role. Its next conversation begins empty,
  with the current guidance, and gets the messages that waited. When ctxloom clears, it starts the program anew. When a person types
  a clear, the program goes on; the runner sees it, and records the end of the one and the start of the other.
- **Guidance that changed is given again**, once for each change, no later than the next message. Only the item that changed.
- **Guidance that was removed is given again.** What a typed clear or a compaction removes differs from program to program; the
  adapter says so. If the agent lost guidance that it should have, it gets that guidance again, once, and never the conversation. This holds for guidance that
  was corrected while the agent ran and is then removed by a compaction. It is ctxloom's own delivery and not the program's work.

### Ways of delivery in each program
The four words are ctxloom's own. ACP's version 1 knows a prompt and a cancel and does not say what a second prompt does during a turn; its
draft of version 2 allows one, and leaves queueing and steering to a later proposal. When ACP names them, ctxloom takes its words. Each program has
its own levers. The program's adapter says which
it has, and does the rest; what else an adapter answers is in [Agents](../agents/agents-design.md).

| Way | Claude Code, a child | Claude Code, in a terminal | opencode | Another ACP agent |
|---|---|---|---|---|
| **Wake** | held by the adapter until the turn ends | priority `later` | held until the turn ends, then a prompt | the same |
| **Steer** | priority `next` | priority `next` | a prompt during the turn, which joins it | the same if a second prompt joins; else a wake |
| **Urgent** | priority `now` | priority `now` | a steer | a steer or a wake |
| **Interrupt** | an interrupt request, then a new turn | urgent | `session/cancel`, then a prompt | the same |

## Stopping
A stop does not wait behind a start or a hand-over that hangs: each has a reactor of its own. A start looks for a stop before
it launches the agent and again after. A stop asks the agent to end, and after a time ends it with everything it started. It
acts even if it cannot be recorded, as on a full disk, and is recorded afterwards.

If the runner does not confirm the stop within a set time, the daemon ends the runner's process and then the agent. A run that has
ended already is no error: the answer says so.

## An ask
| Where | How it asks |
|---|---|
| **A child or a one-off request, Claude Code** | through a tool of ctxloom's that Claude calls for a permission, served by its runner |
| **A child or a one-off request that speaks ACP, such as opencode** | with ACP's permission request, to its runner |
| **A worker a person types into** | on its own screen, to that person. ctxloom is not asked |

The run records the ask and tells the daemon, where Asks takes over; the turn waits. The run decides when that has lasted too long
and **declines** the ask, also while the daemon is away. An answer that comes after that is refused, and says why. An answer
"for this session" or "always" is passed to the program, which keeps it or not; ctxloom keeps none. A one-off request whose
ask nobody answers ends, with an exit code of its own, and names the ask. An ask whose turn is interrupted is closed with the turn.

## When something breaks
| What | Then |
|---|---|
| **The daemon is gone** | The agent works on, results wait. After a crash its supervisor starts it again. |
| **It is back** | The runner connects. It is given what waited for it, and sends the results that were waiting. |
| **The runner is gone** | The next runner of the worker records in the store that the run was lost, sends what was not sent, and asks whether to begin a run. If none is wanted, it exits. |
| **The agent still works then** | It is ended first, with everything it started. If ctxloom cannot reach it to end it, nothing starts until it has exited, and the person is told where it runs. |
| **The runner is silent, but its process is there** | It is not lost: the computer slept, or NATS or the daemon is away. |
| **The store cannot be opened** | Nothing starts and the person is told. On their word it is set aside, and the worker goes on with a new one. |
| **The whole machine restarts** | The person's first ctxloom command starts the daemon, which then takes up the children that were cut off. |

**The daemon resumes from its own events.** Restarts that are due, the time a limit lifts, open asks, stops, and wishes not
yet sent are all recorded, so after any restart it goes on where it was. Nothing it must still do is kept in memory only. It does not exit when idle. One thing
its events cannot tell is whether a runner's process still exists.

**How a loss is noticed.** The runner holds a lock that its agent does not inherit, and the run records that it was
taken. The daemon waits for that lock, which the system frees when the runner's process ends. When the daemon starts, it
looks only at the runs that its events show as running.

**How an agent's exit is known.** While the runner lives, it is the agent's parent and is told. After a runner's crash, the program's
adapter is asked whether the worker's agent still runs. Claude Code keeps a file in the worker's home for each of its running processes,
with the process number, its start time and the place in which that number holds; its adapter reads that file. The file goes at a clean
exit and stays after a kill, so the adapter checks the number and the start time against the system. opencode has no such file: a child of it ends when its
runner is gone, because its input is closed, and otherwise the number and the start time that the runner recorded are compared `[inferred]` (Agents). How a program's adapter knows is its own matter; the runner and the daemon only ask. An agent in a
container is asked about at the container runtime. If the agent lives where ctxloom cannot end it, the worker waits for its exit. The agent's
log is no proof: a silent agent may be thinking or running a long command.

## Relies on
- **angzarr**: publishing events on JetStream and feeding policies from it (the second is not on angzarr's main yet); an aggregate whose streams another process has, reached through a connection that ctxloom hands in; policies that deliver at least once, wait while the other side cannot be reached and give nothing up then; recording facts and reading the record over gRPC behind
  a gate that knows the caller; catching up and putting back are calls that ctxloom makes; a store of an older version can be read.
- **Workers** for the decision to launch and what follows an end. **Isolation** for the container and for keeping the store out of
  reach. **Agents** for starting, feeding and stopping one program, and for telling whether it still runs. **Asks** for the answer.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| Who records a run | The run is recorded by its runner | in the daemon's store | Each side saves its own decision before telling the other |
| Files that change between the judgement and the launch | Compared by content id before the launch; on a difference the start is judged anew, and refused if that does not end it `[inferred]` | Launching with the files as they are then; sending the items from the daemon | A guard must not vanish unseen, and an entry can hold a secret, which must not travel. Accepted: a changed command or skill is not noticed there, nor what a companion brings, which the runner asks for itself |
| Where the runner lives | One runner for each worker, a process of its own | in the daemon; one for all workers | One crash or upgrade must not end every agent's turn |
| A closed terminal | Closing the terminal stops its agent | a separate runner that a terminal joins and leaves | Nothing stands between the person and the agent's screen. Accepted: a closed window ends the work |
| Order of a hand-over | Recorded, handed over by the program's adapter, confirmed by it, closed | Handed over, then recorded; closed without being confirmed | It is angzarr's order for every act, so that one mechanism serves messages and guidance |
| Going on after a cut | One way back after a crash, a limit and an upgrade | a paused run | One mechanism. Accepted: the agent's background processes end |
| A leftover agent | An agent without its runner is ended | a new runner picks it up | What it did unrecorded cannot be recovered |
| What a clear is | A clear is a new conversation of the same worker | an emptied conversation; a new name for the worker | Nothing to order, and fresh guidance by itself. A clear takes as long as a start |
| Unsent results | The next runner sends what is left | a helper process | No second kind of process |
| Old run stores | Run stores are kept until the person removes the worker | deleted when the worker has ended | The end of a worker is no wish to lose its history. Accepted: disk use |
| When a clear takes effect | When the running turn has ended | It cuts the turn | A clear should lose no work. Accepted: it can take long, and a turn that hangs must be stopped by hand |
| How it is known after a crash whether a message arrived | The program's adapter looks in the program's own conversation | The run's own record alone | Only the conversation says what a resumed agent knows. Accepted: ctxloom depends on a record whose format is the program's |
| What is done when the adapter cannot say | The text is given, under the same id. That is the default answer of every adapter, and one that can look for itself overrides it | Given again and marked as a retry; put in the person's inbox as perhaps lost; not given | At least once, as with angzarr, and one answer for every worker. Accepted: an agent can be told a thing twice, and knows it by the id |
| How a child goes on with a turn that was cut | By itself; the adapter starts the program so that it does | The messages again; a short text of ctxloom's | Nothing is told twice, and ctxloom puts no words into the conversation |
| A message whose turn was cut on purpose | Not given again | Given again | Whoever stopped it had a reason, and the message is still in the conversation. Accepted: a resumed worker waits for a word |
| A message that the agent refuses | Offered again when the agent next takes a prompt, at a moment that ctxloom does not promise | Kept for the next run | The agent is alive and could take it a minute later |
| An ask that nobody answers in time | Declined and closed | Kept open for a late answer; waiting without end | ctxloom would have to remember answers, which is the program's business. Accepted: no yes in the morning; the agent asks again |
| "For this session" and "always" | Passed to the program | Kept by ctxloom | ctxloom only relays an answer |
| How it is known that an agent still runs | The program's adapter is asked; for Claude Code it reads Claude's own file | A lock that the agent holds; the agent's log | Each program knows best. A silent log proves nothing |
| How a wish reaches the runner | A policy in the daemon follows the worker and sends the run a command, over the connection that the runner opened | The runner follows its worker's events over NATS, decided and withdrawn on 29 December 2026; a command over NATS, the design before; the daemon calls the runner | Run and worker are aggregates like any others, and a policy is the normal way between two. No lasting subscription to the other side's events, and no address of the runner's. Accepted: while the daemon is away nothing new reaches an agent |
| Who judges whether a wish still counts | The run, which refuses what is over or came twice | The policy, by a look at the worker's record for each event | A policy sees the event alone and decides nothing, and a look for each event grows with the worker's history |
| How a policy is fed | From JetStream, on which each side publishes its own events | By function calls inside its process, without NATS; JetStream on the daemon's side only | ctxloom is always embedded, and uses the event bus that angzarr's distributed form uses. Accepted: a second program, a way out of the process and back, and nothing passes while NATS is away. Until angzarr can do it: function calls |
| Over what commands and facts travel | gRPC, over the runner's connection | angzarr's command bus over NATS, the design until 29 December 2026 | They want an answer, and angzarr's distributed form sends them over gRPC |
| How recorded events are read from another process | angzarr's gRPC, which hands them out in books of limited size | Reading the other's store file; a service of ctxloom's own | One way for every reader, behind one gate, and only the daemon opens its store. It is for reading what is recorded, not for being told of what is new. One exception: the store of a run whose runner is dead is opened directly by whoever takes over, since nobody serves it. People's own programs, such as the command line and an editor, get ctxloom's answers and never raw events |
| How a runner reports and asks | gRPC, at a door of the daemon's for runners only | Over NATS | Facts and questions want an answer |
| How the agent's hooks reach the runner | gRPC, a service of ctxloom's own | Through angzarr | The service simply has no call to stop a run or answer an ask |
| How ctxloom's tools reach the daemon | Through the agent's runner, with the same key as its hooks | Straight to the daemon | One opening in a container's wall, and an agent cannot pose as another worker's. Accepted: the runner passes every call on |
| How runners are kept apart at the daemon's door | A key for each run, which names its worker `[inferred]` | One key for all runners, with the worker's name in each call | angzarr's gate sees the key and not the name, so with one key it could not tell them apart |
| How the list of calls open to an agent is held to | A scenario, though it speaks of internals | A unit test | It stays visible with the requirement. Accepted: it may need review or revision when the service changes |
| An upgrade | The protocol's version decides: compatible runs go on, others are ended and started again | Always ending runs | An upgrade should not cost a turn where it need not |
| A turn that is running at an incompatible upgrade | May finish, for a set time | Cut at once; finish, however long | Little work is lost, and a person's terminal does not close in mid-sentence. Accepted: until then messages wait |
| What ctxloom's own short runs may use | No tools | The agent's tools | They read what a contained agent wrote, and a misled agent could have left an instruction there. Accepted: none known |
| Times after which ctxloom acts by itself | Each is a setting: an ask 5 minutes, giving up 24 hours, the longest wait before a new start 5 minutes, reacting to a stop 10 seconds, finishing a turn at an incompatible upgrade 10 minutes, waiting at `daemon stop` for a daemon that is starting 15 seconds, making a title 90 seconds, waiting at a close for a child's run beyond its time to stop 3 seconds | Fixed times | Nobody can know beforehand what is right for each person's work. Accepted: eight settings to document and test |
| Where the record of a one-off request lies, and when it goes | In a store of its own; it goes by age, with the command that removes old closed workers | In the store of a worker; deleted at its end | It belongs to no worker, and what happened can still be looked up. Accepted: disk use until the person removes it |
| A role that says container when none can be had | Refused, naming the reason | Asking whether the host will do | A yes given in a hurry would take the wall away. Accepted: such children wait until it is repaired |
| A stop of a run that has ended | Succeeds, and says that there was nothing to stop | Refused | What was wanted is already so, and an agent can always end a moment earlier. Accepted: stopping the wrong worker looks like success |

## Open Questions & Future Decisions
1. Do ctxloom's own short runs, for a title or a distilled form, keep a record as a one-off request does? Proposed: the same store and the same
   removal by age, since they are runs without a worker too.
2. How large may a finished turn be? It is reported over gRPC, where the limit is ctxloom's to set. An event too large for JetStream has to be read from its store.
3. How is a runner's policy fed only its own run's events? angzarr gives each kind of handler one subscription, which its copies share, and offers no following of a single stream. In the daemon that fits; with many runners each would be
   brought the others' events. To be settled with angzarr before the runners' policies are fed from JetStream.
4. What waits for a runner that is away holds places in the daemon's subscription, and when all are taken the bus brings nothing for any runner. JetStream also forgets an event after a set time, seven days unless it is changed. How are the other
   runners kept going, and who catches up for a runner that was away for longer? Proposed: the policy's place in the store decides, and the daemon catches up when a runner connects.
5. May a runner's access to NATS be limited to its own run, as at the daemon's door? Today one key is shared by all.

To be tested with the real programs before it is built:
- From which moment a text that reaches a worker at a terminal through a hook can be found in Claude Code's conversation file. Until that is known the
  adapter answers "deliver" for it. The same for opencode (Agents has the list for that program).
- What compaction and a typed clear do with guidance given in the conversation. Claude Code's documentation says that a
  compaction keeps the system prompt and summarises what hooks added; it says nothing about a clear. opencode reads its guidance from a file at every step,
  so that neither removes any.
- Whether a child Claude Code waits out a usage limit when it is started with `CLAUDE_CODE_RETRY_WATCHDOG`, as documented, and
  says until when.
- What the program of a worker at a terminal shows of its text while it writes.
- Claude Code's file for a running process, on macOS and Windows. It was tried on Linux, also for a child, and is undocumented, so a new
  version may change it. Ending a leftover agent in the same places, and one whose place is a dev container that shares the worker's data.
