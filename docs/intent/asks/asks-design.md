---
parent: high-level-design
prefix: ASK
---
# Asks

What needs the person, in one place: the **inbox**. Whichever agent or folder it comes from, it is listed there with what the person needs
to decide it without remembering the matter. This page says what lies in the inbox, how each entry ends, and who may end it. How an agent
raises a permission ask, and how long its turn waits, is the run's matter (Runs); what an answer sets going is done by the part concerned.

`[inferred]` marks what the owner has not confirmed yet.

## What is in the inbox
| Kind | Comes from | Ends when |
|---|---|---|
| **Permission ask** | a child's agent, through its runner | answered; declined when its time is over; closed with its turn |
| **Question about the work** | an orchestrator, for itself or one of its children | answered; taken back by the orchestrator `[inferred]` |
| **Request to change `.ctxloom`** | an orchestrator | agreed to or refused |
| **Agreement to a less contained child** | the start of that child | agreed to, which holds for the worker until somebody stops it; declined when its time is over |
| **Message that may be lost** | open: see the open questions | sent again or dismissed |
| **Child given up** | a child that kept crashing for the set time; its orchestrator gets one message that says so and why, beside this entry | the child is resumed, written to or closed; dismissed `[inferred]` |
| **Worker that did not start** | the start of a worker that was to go on and whose role is refused now; it says why and what to do (Workers) `[inferred]` | the worker is started again; dismissed |
| **Worker that goes on without something** | the start of a worker whose role no longer gives what it gave at the opening; it names it (LIB-PROFILE-002) | the worker is started again; dismissed `[inferred]` |
| **Notice** | unusual spending, very many children | dismissed |

The first four are waited for by somebody; the others only tell. A child sends its question to its orchestrator, not to the inbox: the
orchestrator answers what it can. A permission ask goes straight to the person, and its orchestrator is told that the child waits `[inferred]`.

## An entry
```mermaid
stateDiagram-v2
  [*] --> Open
  Open --> Answered: the person
  Open --> Declined: its time is over
  Open --> Withdrawn: what raised it has gone
  Open --> Dismissed: the person
```
- It has a name made of words, `calm-amber-otter`; its beginning is enough where it is unique. The name is not used for another entry.
- It shows the kind, the worker, its role and title, the project, when it was raised and until when it can be answered; for a permission the
  tool, exactly what it would do, and the options that the agent's program offers, in that program's words; for a question the text and
  the choices. What is cut for length says so, and `inbox show` has the whole of it.
- It ends once. A second answer is refused and says how it ended and when. The same answer sent again by a repeated call is no second answer.
- An answer is recorded before it is passed on. If the runner cannot be reached, the person is told that the answer waits; if the run
  declined the ask meanwhile, the person is told that it came too late. The run decides, since it holds the turn.

## Commands
| Command | Does |
|---|---|
| `ctxloom inbox` or `inbox list` | what is open, oldest first; with an option also what has ended `[inferred]` |
| `ctxloom inbox show NAME` | everything about one entry |
| `ctxloom inbox answer NAME OPTION` | answers it with one of its options; for a question also with a text of one's own |
| `ctxloom inbox resend NAME`, `dismiss NAME` | for a message that may be lost; `dismiss` also for what only tells |

A command that does not fit the entry's kind is refused and names the ones that do. The watch screen
shows the same inbox over the daemon's service, and the VS Code extension by calling these commands (User interfaces). For the opencode plugin see the open questions.

## Who may answer
**The person only.** What an agent is given to report with has no call that answers (RUN-PLACE-004). An agent in a container therefore cannot
answer at all. An agent that runs directly on the machine can run `ctxloom` as the person does; there the rule is asked for, and
enforced only as far as a hook goes. The answer records from where it came: which user, terminal and process `[inferred]`, so that it can at least be seen afterwards. That is enough until agents
run in containers, where none can answer.

## Where it is kept
**The inbox is a projection and no domain.** One projector follows every domain in which something can need the person, today `worker` and `session`, and folds their events into entries. `ctxloom inbox` reads it. An answer goes as a fact to the domain that raised the matter, and only to one that needs it:

| Kind | Raised by | Answer goes to |
|---|---|---|
| Permission ask | AskRaised, `session` | `session`, RecordAskAnswered; a policy passes it on to the run |
| Question, change of a protected file, yes for a child on the host | PersonAsked, `worker` | `worker`, RecordPersonAnswered |
| What only tells: no folder, not started, given up, a damaged store, a message turned down or left at a close, a close that does not end | the event of that name, `worker` | `worker`, RecordEntryDismissed, also after its close |
| Goes on without something | StartReady, `session` | `worker`, RecordEntryDismissed |

What settles which entry stands in Workers. A one-off request raises only asks; the rest it says at its terminal.

An entry's name is worked out from the event that raised it, so a projection that is built again gives the same names; if two are alike, the later one gets a third word. A fact cannot be refused: whoever answers too late, or second, is told by the command how the entry ended and when, which it reads from the inbox.
A permission ask is in the run's
record first, then sent to the daemon as a fact, keyed by the call that raised it: a repeated call makes no second entry. What the
tool would do may contain a secret; it is kept as the agent's program sent it and appears in no log.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| Where the person finds what needs them | One inbox for all kinds | A list for each kind; the terminal of the worker concerned | One place to look in the morning. Accepted: kinds with different commands in one list |
| Whether an entry is a domain of its own | No: a projector over the domains, and facts to those that need the answer | One stream for each entry | It would hold nothing that the domain concerned does not have, and each answer would take a step more |
| How an entry is named | Words, as for workers; the beginning suffices | Numbers | Easy to say and to type, and never used twice |
| An ask nobody answers in time | Declined, 5 minutes unless set otherwise | Kept open; waiting without end | See Runs. Accepted: nothing to agree to in the morning, the agent asks again |
| "For this session" and "always" | Passed on to the agent's program | Remembered by ctxloom | It is the program's own permission system |
| Whose question reaches the person | An orchestrator's; a child's goes to its orchestrator first | Every agent's | The person sees what an agent could not settle |
| Whether an agent on the host can answer its own ask | It can, by running the command; the answer records where it came from, and that is enough until agents run in containers | A passphrase that the person types for each answer | A passphrase stops the obvious way and not a determined one. Accepted: on the host the rule is enforced only as far as a hook goes |
| What a child given up tells its orchestrator | One message that says so and why, beside the inbox entry | The inbox only | See Workers. Accepted: one message more |

## Open questions
1. Does a question about the work have a time after which the orchestrator goes on by itself, or does it stay open? Proposed: it stays open, and the orchestrator
   goes on with something else, because no turn waits for it.
2. What is a "message that may be lost" for? A message whose fate the program's adapter cannot tell is delivered (Runs, "Handing something over"), so for that reason none lies
   here. What is left could be a message whose worker is closed before a next run took it. Proposed: look at what still raises the entry once
   delivery is built, and if it is nothing, remove the kind with `resend`.
3. Does ctxloom's plugin in opencode show the inbox to the person at that terminal? It runs inside the agent's program and reaches only the runner, whose service has no
   call that answers (RUN-PLACE-004), so it could show the inbox and not answer. Proposed: it shows how many entries wait and the command that lists them, and nothing more.
