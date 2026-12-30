# Working notes

What has to be in context while working here. The project's general guidance comes from ctxloom; this file does not repeat it.

**Words of ctxloom-next:** a *worker* is a name one can write to, with its folder and family. A *session* is one conversation with an agent. A *run* is one life of the agent. Each is a domain. Today's ctxloom says "session" for what is a worker here.

# Designing with angzarr

Plan the events before writing code. A domain is built only when its page exists in `docs/intent/` and the owner has approved it.

## 1. Which component is it?
Ask what it does, not where its data comes from.

| It ... | is a | Sees | May do |
|---|---|---|---|
| **decides**: can say no, guards a rule | aggregate; its domain is what it decides about | its own events and the command | record events, or refuse |
| turns an event of one domain into a message for another | policy | that one event | send commands and facts, nothing outside |
| acts **by itself** on the outside: a process, files, a program | reactor | that one event | act, then report what happened as a fact |
| shows, lists, counts, searches | projector | events of one or more domains | keep a read model |
| is a person who decides | **no component** | a projection | the application sends their answer as a command or fact |

- **No decision, no domain.** The inbox decides nothing. It is a projector over several domains; a *person* reads it, and the application injects the answer as a fact into the aggregate that needs it. It is not a reactor either: nothing there is automated or scripted.
- **Every reactor is defended in writing:** why neither a policy nor the aggregate can do it, and what happens when it is asked twice or killed halfway. Most things that look like a reactor are a policy.
- **Two lifetimes are two domains.** If one thing can end while the other goes on, they are separate. State belongs where its end is its own end.
- A policy or reactor follows one domain and remembers nothing between events. What has to wait for several things is an aggregate that records what it waits for.

## 2. Command, fact or event?
| | Means | Can be refused |
|---|---|---|
| **Command** | "do this"; the aggregate decides | yes; say what then follows |
| **Fact** | "this has happened outside" | no; it is recorded, or it changes nothing |
| **Event** | "this is so now"; the only thing that is stored | - |

Commands are imperative (StopRun), events are in the past (RunEnded). Commands and facts carry an id, so a repeat counts once.

## 3. Think in time
State is not in a message. It is what has added up: `state = fold(events so far)`.

- **An event says only what is new.** What an earlier event said, the fold has: no totals, no repeated context, no "current state".
- **It is as small as it can be and carries what its consumers need.** The aggregate and a projector have the stream and need little. A policy or reactor sees *this one event*: what it needs and cannot know stands in it. That is the one good reason for a heavy event; name the consumer.
- **Say what each fold keeps, and what it lets go.** A later event can only carry what an earlier fold has kept. Look at the second time: second start, after a crash, after a clear.
- **An event changes a later decision, sets a consumer going, or is shown.** If it does none of these, it goes. If two are always recorded together and read together, they are one.
- **Play it in time** before it is approved: repeated, in swapped order between two streams, killed after each step, late by hours. Within one stream order holds; between two it does not.
- Text can stand in an event. A secret never does.

## 4. Plan it and show how it flows
A domain's page has all of these, in this order:

1. what it decides, and what it holds in mind
2. **Commands** and **facts**: from whom, what they carry, which event they record, how they are refused
3. **Events**: what they carry, what the fold does with it, who acts on it
4. what goes out: event -> policy -> command or fact -> which domain, and what follows a refusal
5. reactors with their defence; projections with the events they fold
6. **the flows**, step by step across all domains: the usual way, then stop, crash, repeat

A flow is written so that every arrow is a recorded event and what it causes:

```
person        command StopWorker           -> worker    WorkerStopped
policy        WorkerStopped                -> session   StopSession    StopAsked
policy        StopAsked                    -> run       StopRun        StopAsked
reactor stop  StopAsked: ends the program  -> run       RecordRunEnded RunEnded
policy        RunEnded                     -> session   RecordRunEnded RunEnded
projectors    fold all of these: the lists show "stopped"
```

An arrow that starts at no event, or a message that arrives nowhere, is a fault in the plan.
