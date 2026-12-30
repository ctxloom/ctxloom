# Working notes

What has to be in context while working here. The project's general guidance comes from ctxloom; this file does not repeat it.

**Words of ctxloom-next:** a *worker* is a name one can write to, with its directory and family. A *session* is one conversation with an agent. A *run* is one life of the agent. Each is a domain. Today's ctxloom says "session" for what is a worker here.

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
- **How big is a reactor?** One for each thing outside.
  - **Who holds it, does everything with it.** The reactor that starts a process has its handle; so it also feeds and ends it. A second one would need shared memory or a way round through the system.
  - **It begins an act and returns.** It gets the events of a stream one at a time and in order, so while it waits, everything behind waits too, a stop included. What came of the act is reported later as a fact.
  - Order comes for free inside one reactor: made, then removed; started, then stopped. Between two there is none.
  - Split only for two different things outside, neither of which may hold up the other.

  Inside, each event has its own small function.
- **In go commands and facts, out come events.** An aggregate never reacts to an event, not even its own: a reactor reports a fact, and on that the aggregate records what is so now and what it wants next, in one step.
- **angzarr does the tracking.** It keeps each handler's position in each stream, delivers in order, tries again, goes on after a restart and spots a repeat by its id, for policies, reactors and projectors. Build no position, "sent" mark, retry loop or queue of your own.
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
- **It is as small as it can be and carries what its consumers need.** The aggregate and a projector fold the stream and need little.
- **A policy or reactor has no fold; it sees this one event.** So the event carries the fields for the command or fact that follows from it, also when an earlier event of the stream had them already. That is right and no repetition to cut. On the page, name those fields as such ("for the policy: ..."), so that nobody trims them later, and carry no more than that message needs.
- **Say what each fold keeps, and what it lets go.** A later event can only carry what an earlier fold has kept. Look at the second time: second start, after a crash, after a clear.
- **Every event is needed by somebody** (section 4). If two are always recorded together and read together, they are one.
- **Play it in time** before it is approved: repeated, in swapped order between two streams, killed after each step, late by hours. Within one stream order holds; between two it does not.
- Text can stand in an event. A secret never does.

## 4. Few events, kept close
Start from what is needed, not from what happens. An event is valid if one of these needs it:

1. a **decision** of its own domain changes by it;
2. a **policy or reactor** is set going by it;
3. a **projection** needs it that somebody has to see or that has been specified. Name the projection and who looks at it; "might be useful to show" is not enough.

The rest goes.

- **An event stays in the smallest place where it matters:** the domain it is about. Inside, a domain may take many small steps; outside, nobody hears of them.
- **It crosses into another domain only if that one then decides differently.** Ask: "what would it do otherwise without this?" No answer, no crossing.
- **A projection is a reason to record it, not to send it on.** It is recorded once, where it happened, and the projector follows that domain, also one in another process. A domain that records something only to pass it on or to have it shown is a relay: take it out.
- **An answer goes straight to who asked,** and not through the domains in between.
- **Report outcomes, not progress.** Process started, connected, agent started: if the other side does the same with all three, it is one event, RunStarted.
- **One reaction, one event.** Split only when a consumer does something else with each part. A wish and its result are two when the work between them is outside and can fail or be killed.
- **Whoever can check it, gets it.** If the target can tell whether the sender may, the command goes there, not first to the sender's own aggregate.

Go through a finished page once more just to delete: for each event, name the decision, the consumer or the specified projection that needs it. Example: `session` went from 33 events to 21, most of it by no longer passing on what the agent does.

## 5. Plan it and show how it flows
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
