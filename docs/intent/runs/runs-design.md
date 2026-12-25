---
parent: high-level-design
prefix: RUN
---
# Runs

Draft, being written from the owner's answers. `[found]`: today's code does it, and nobody has decided it. `[proposed]`: the
writer's. `[open]`: to be asked. What carries no mark is decided.

## Purpose
A run is one life of an agent within a session, from its launch to its end. This part decides, while the agent lives, what
it is given and when, and records what it did. It does **not** decide whether a run may start, or what happens when its
runner is gone (Sessions), who may answer an ask (Asks), what the container lets through (Isolation), or how one program
is spoken to (Agents). The words stand in the [high-level design](../../high-level-design.md).

## More words
| Word | Meaning here |
|---|---|
| **Turn** | One round of the agent's work: it is given something, works, and stops. ACP's word. |
| **Hand-over** | Giving a text to the agent: a message, context, a clear. |
| **Static context** | The guidance an agent was launched with: rules, instructions, what its role loads. Never the conversation, its messages or its results. |
| **Wish** | What the daemon wants of a run: post this, stop. The run may refuse it. |
| **Result** | What the runner tells the daemon: a turn ended, an ask was raised, the run ended. |
| **Way of delivery** | When a message reaches a busy agent `[found]`. *Wake*: at the next turn. *Steer*: into the turn that is running. *Urgent*: the turn ends at its next point, then a new one starts. *Interrupt*: the turn is cut now. What an agent cannot do becomes the nearest gentler way, never a stronger one. |

## How it fits together
```mermaid
flowchart LR
  daemon[Daemon: sessions, asks] -->|wishes| run
  subgraph runner[Runner, one process for each session]
    run[Run: aggregate] -->|events| act[Reactors: start, hand over, stop]
    run -->|events| tell[Policy: results]
    hooks[Hook service] -->|facts| run
    run --- store[(Run store)]
  end
  tell -->|results| daemon
  subgraph box[Container, if there is one]
    agent[Agent]
  end
  act -->|starts, feeds, stops| agent
  agent -->|its hooks| hooks
```

- **The runner is a process of its own**, one for each session, in the same space as the daemon and outside the agent's
  container. A daemon that stops, crashes or is replaced does not touch the agent.
- **For a session that a person types into, `ctxloom run` is the runner**, and the terminal is the agent's directly, with or
  without a container. When the terminal closes, the agent is stopped and the run ends; the session can be resumed. For a
  child, and for ctxloom's own short runs (titles, distilling), the daemon starts the runner. A one-off request is its own runner. An editor plugin starts `ctxloom run` in a terminal of its own `[proposed]`.
- **It opens the connection to the daemon**, and wishes come back down that connection. If it breaks, the runner keeps the
  agent working, records as before, and connects again.
- **It listens for one thing: its own agent's hooks**, through a gRPC service of ctxloom's own. The service takes only what an
  agent may report. Its contract has no call for a wish or for an answer to an ask, so an agent cannot stop itself or approve its
  own ask through it. That is how it is proven: a test holds the contract to its list of calls, and another shows that a hook's key is
  refused everywhere else. The calls go straight to the runner, not through angzarr; the runner records what they report.
  Each run's agent has a key of its own `[proposed]`. A call that is repeated has the same id and is recorded once `[proposed]`.
  What it says is the agent's claim. The exit, the conversation's id and a usage limit are taken from the program's process or
  its stream where they can be `[proposed]`.
- **The store holds the session's runs**, one stream for each. The agent cannot reach it.

## The life of a run
| Step | What happens |
|---|---|
| **Launch** | Sessions decides that it may start, with every check made and every refusal said at once. The runner starts with that decision. |
| **Recorded first** | The run records its loadout and what it was launched with, then starts the agent. |
| **At work** | Turns, one at a time. Each is recorded when it starts and when it ends, with why it stopped. |
| **Paused** | The agent reached its provider's usage limit. See below. |
| **Ended** | The agent exited, was stopped, or could not be started. The run records how, once, and tells the daemon. A run that has ended never starts again; resuming the session makes a new run. |

**A session whose agent is at work cannot be resumed a second time.** The attempt is refused. It says since when the session is at
work and how it was started, and names the command that follows it and the one that stops it.

## Handing something over
1. The daemon wishes a message posted. The run records it as waiting. The same message sent again is recognised by its id.
2. When its way of delivery allows, the run records **handed over**, and only then the reactor gives it to the agent.
3. When the agent shows that it took the text, the run records **confirmed**.

Each of the three is told to the daemon. So Sessions always knows which messages an ended run never handed over, and owes them
to the session's next run, as new deliveries.

A crash between 2 and 3 loses the text at worst; it is never given twice. That run does not get it a second time. What
follows depends on the session:
- **A child whose runner is lost during a turn** gets everything it was given in that turn once more in its next run, in order, as
  new deliveries with a line in front: this is a retry, some of the work may be done already, check before doing it again. So it works on at night.
- **In a session that a person types into**, the message is shown as "given, not confirmed" on the person's list, with its text,
  to be sent again or dismissed. An orchestrator that sent it is told too.

**The more urgent goes first.** Interrupt, then urgent, then steer, then wake; within one way, the oldest. So an agent may read
a newer message before an older one.

**A second try gives nothing.** angzarr may offer a hand-over again. If anything may have left the runner the first time, the
run records "not confirmed". It is tried again only when it is certain that nothing left. And **only the process that began a run acts
for it**: whoever opens its store later starts nothing and hands over nothing.

**What was handed over is the run's to say, for everything the agent is told**: messages, context given again after an item
changed, the answer to a parked ask, a clear. One place, so that "never twice" is proven once.

**A clear or a compaction that the person or the program makes itself** is recorded when it is seen. **A clear** by ctxloom starts the agent's conversation again within the same run `[found]`. Messages that wait go on waiting.

**Changed guidance after a clear or a compaction** `[proposed]`. Of the static context, an item that changed since the launch was given again
in the conversation, so a clear or a compaction may remove it. What each does differs from program to program: the adapter says what its
program keeps. Only an item that changed and that the program did not keep is given again, once, as a new delivery. The
conversation is never given again.

## Stopping
A stop does not wait behind a start or a hand-over that hangs: each has a reactor of its own. A start looks for a stop before
it launches the agent, and again after, so that a stop in between is not missed. A stop asks the agent to end, and after a time ends it `[found]`. If the run has ended already, the
answer says so, and nothing is done.

A stopped session stays stopped until it is resumed or sent a new message. Messages that were waiting do not start it, nor does a
restart that was due; its next run gets the messages `[found]`. A runner that dies after the stop was recorded changes nothing about that:
Sessions decides only after the helper has sent what the store holds.

**A runner that hangs** cannot refuse a stop. If it does not confirm one within a set time, the daemon ends the runner's process and
then the agent. What the runner had not yet recorded is lost.

**Stopping the daemon does not stop agents.** It says how many are still at work, and they go on. A separate option stops every
agent too.

## A usage limit
The run records that it is paused and until when, and the lists show it. Its adapter says whether the agent resumes by itself.
If it does, the runner hands over nothing and only sees it work again. If not, the run hands over a text to go on when the
limit lifts; without a time, after growing waits. What arrives meanwhile waits; a stop works at once `[proposed]`. If the run ends
while it is paused, the time goes to the daemon with the end, and a child's next run is given nothing before it.

**A one-off request does not wait.** It ends at once with an exit code of its own, and says when the limit lifts. ctxloom's own
short runs end in the same way and are tried again later.

## An ask
| Where | How it asks |
|---|---|
| **A child, Claude Code** | through a tool of ctxloom's that Claude calls for a permission `[found]` |
| **A child that speaks ACP** | with ACP's permission request, to its runner |
| **A session a person types into** | on its own screen, to that person. ctxloom is not asked `[found]` |

The run records the ask and tells the daemon, where Asks takes over; the agent waits. The answer comes back as a wish. The run
decides when the waiting has lasted too long, five minutes unless the setting says otherwise, and records **parked**. An answer that comes before that is given to the agent; one
that comes after is a message, which the session owes even if the run has ended. The agent was told meanwhile that it was not
allowed for now, and to go on with something else.

**A late yes allows that call once.** When the agent tries exactly that call again in that session, it is allowed without asking
the person again. The yes is used up by that, and lapses when the session ends. A call that differs in anything asks anew.
Asks keeps the yes, since the call may come in a later run; the run asks it.

If the daemon is away, the agent waits as for a slow person, and parks in the same way `[proposed]`.

## What the daemon is told
Each result is a fact with an id made from its event, so that sending it again changes nothing: the run began; a turn
started; a turn ended, with its whole text; a message was handed over, confirmed or not confirmed; an
ask was raised, parked or withdrawn; paused, with the time; going on; the agent's id for its conversation, also after a clear; ended. Pieces of text while the agent
writes are recorded in the run only. Watching a run live reads them from its runner, through the daemon.

## When something breaks
| What | Then |
|---|---|
| **The daemon is gone** | The agent works on. Results wait. A terminal session is not disturbed. After a crash its supervisor starts it again `[found]`. |
| **The whole machine restarts** | Nothing goes on by itself. The person's first ctxloom command starts the daemon, which then takes up the children that were cut off. |
| **It is back** | The runner connects. The daemon has that session caught up and sends what was set aside for the runner; the runner does the same with its results. |
| **The runner is silent, but its process is there** | It is not lost: the computer slept, or the connection broke. The run goes on `[proposed]`. |
| **The runner is gone** | The run is over; Sessions says so. A helper opens the store, records there that the run ended with its runner, and sends what was not sent. It only sends. The next run starts after it, and only once it holds the session's store. |
| **The agent was still working when its runner went** | It is ended first. Then the session goes on as a new run, from where the conversation stands. If runners are lost again and again, the waits between them grow, and at last the person is told. There are never two agents in one session. In a session that a person types into, the agent is ended too, and the person resumes it. |
| **A wish for a run that is over** | Refused, never "try later": otherwise it would block every later message of the session. |
| **The agent does not start** | The run ends with the reason. |

## The store
One for each session, open in one process at a time. The agent cannot reach it in a container; outside one that is a guard and
not a wall. It is deleted when the session has ended and nothing is left to send. A session that is resumed after that has a
new store, which must hand over nothing again.

## Relies on
- **angzarr**: a runner carries wishes over its own connection, through `Registry::remote`; reactors run at least once; catching
  up and putting back are calls that ctxloom makes.
- **Sessions** for the decision to launch, and for the end of a run whose runner is gone. **Isolation** for the container, and for
  keeping the store out of reach. **Agents** for starting, feeding and stopping one program. **Asks** for the answer.

## Decisions and alternatives
| Decision | Instead of | Because |
|---|---|---|
| The run is recorded by its runner | in the daemon's store | Each side saves its own decision before telling the other |
| One runner for each session, a process of its own | in the daemon; one for all sessions | One crash or upgrade must not end every agent's turn |
| Closing the terminal stops its agent | a separate runner that a terminal joins and leaves | Nothing stands between the person and the agent's screen, and there is less to build. Accepted: a closed window ends the work |
| An agent without its runner is ended | a new runner picks it up; waiting for the person | What it did unrecorded cannot be recovered, and a crash at night must not stop the session until morning |
| Recorded, then handed over | handed over, then recorded | A lost text costs less than work done twice |
| Whole turns to the daemon | every piece of text | Far fewer writes; live watching has the pieces |
| A limit that lifts goes on by itself | waiting for the person | One limit at night would end the work of every agent on the account |

## Open
- **What notices a runner that is gone**, also after the whole machine went down. `[proposed]` Being lost means that its process is
  gone. The runner holds a lock of its own, which its agent does not inherit; the run records that it was taken. The daemon, on the
  same machine, sees whether it is free. It looks when the connection breaks, and when an alarm that it sets for each live run
  fires, after a restart too, so nothing has to go through all sessions. The agent keeps the session's lock, as decided before, so
  that one shows whether an agent is still there.
  Sessions then ends the run and starts the helper.
- **How a leftover agent is found.** `[proposed]` A container carries its run's name as a label `[found]`; without a container, the
  runner records the process it started, with the time of its start, so that a reused number is not mistaken for it. If ctxloom cannot
  tell that the agent is gone, nothing starts, and the person is told. Isolation says how each is ended.
- Whether ACP's word "prompt" replaces "message" for what the person types.
