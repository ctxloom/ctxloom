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
| **Wish** | What the daemon wants of a run: post this, stop. The run may refuse it. |
| **Result** | What the runner tells the daemon: a turn ended, an ask was raised, the run ended. |
| **Way of delivery** | When a message reaches a busy agent `[found]`. *Wake*: at the next turn. *Steer*: into the turn that is running. *Urgent*: the turn ends at its next point, then a new one starts. *Interrupt*: the turn is cut now. |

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
  child, the daemon starts the runner. An editor plugin starts `ctxloom run` in a terminal of its own `[proposed]`.
- **It opens the connection to the daemon**, and wishes come back down that connection. If it breaks, the runner keeps the
  agent working, records as before, and connects again.
- **It listens for one thing: its own agent's hooks**, through a gRPC service of ctxloom's own. The service takes only what an
  agent may report. It takes no wish and no answer to an ask, so an agent cannot stop itself or approve its own ask through it.
  Each run's agent has a key of its own `[proposed]`. A call that is repeated has the same id and is recorded once `[proposed]`.
- **The store holds the session's runs**, one stream for each. The agent cannot reach it.

## The life of a run
| Step | What happens |
|---|---|
| **Launch** | Sessions decides that it may start, with every check made and every refusal said at once. The runner starts with that decision. |
| **Recorded first** | The run records its loadout and what it was launched with, then starts the agent. |
| **At work** | Turns, one at a time. Each is recorded when it starts and when it ends, with why it stopped. |
| **Paused** | The agent reached its provider's usage limit. See below. |
| **Ended** | The agent exited, was stopped, or could not be started. The run records how, once, and tells the daemon. A run that has ended never starts again; resuming the session makes a new run. |

## Handing something over
1. The daemon wishes a message posted. The run records it as waiting. The same message sent again is recognised by its id.
2. When its way of delivery allows, the run records **handed over**, and only then the reactor gives it to the agent.
3. When the agent shows that it took the text, that is recorded too.

A crash between 2 and 3 loses the text at worst; it is never given twice. It is then shown as "given, not confirmed", and the
person can send it again. Messages are handed over in the order in which they came, within one way of delivery `[found]`.

**What was handed over is the run's to say, for everything the agent is told**: messages, context given again after an item
changed, the answer to a parked ask, a clear. One place, so that "never twice" is proven once.

## Stopping
A stop does not wait behind a start or a hand-over that hangs: each has a reactor of its own. A start looks for a stop before
it launches the agent. A stop asks the agent to end, and after a time ends it `[found]`. If the run has ended already, the
answer says so, and nothing is done.

## A usage limit
The run records that it is paused and until when, and the lists show it. When the limit lifts, the run hands over a text to
go on. If the agent resumes by itself, the runner sees it work and hands over nothing. Without a time, it tries again after
growing waits. What arrives meanwhile waits; a stop works at once.

## An ask
The agent asks through its hook. The run records the ask and tells the daemon, where Asks takes over; the agent waits. The
answer comes back as a wish. If nobody answers in time, the ask is parked: the agent is told that it was not allowed for now
and to go on with something else. The answer, when it comes, is handed over as a message.

`[proposed]` If the daemon is away, the agent waits as for a slow person, and the time to parking runs in the runner.

## What the daemon is told
Each result is a fact with an id made from its event, so that sending it again changes nothing: the run began; a turn
started; a turn ended, with its whole text; an ask was raised or withdrawn; paused; going on; ended. Pieces of text while the agent
writes are recorded in the run only. Watching a run live reads them from its runner, through the daemon.

## When something breaks
| What | Then |
|---|---|
| **The daemon is gone** | The agent works on. Results wait. A terminal session is not disturbed. |
| **It is back** | The runner connects. The daemon has that session caught up, and what was set aside is sent. |
| **The runner is gone** | The run is over; Sessions says so. No other runner takes it up. A helper opens the store and sends what was not sent. |
| **The agent was still working when its runner went** | It is ended first. Then the session goes on as a new run, from where the conversation stands. There are never two agents in one session. |
| **A wish for a run that is over** | Refused, never "try later": otherwise it would block every later message of the session. |
| **The agent does not start** | The run ends with the reason. |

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
- How an agent that outlived its runner is found and ended, and who does it.
- After a crash, does a terminal session go on by itself, or only when the person resumes it? Its terminal went with the runner.
- Whether ACP's word "prompt" replaces "message" for what the person types.
