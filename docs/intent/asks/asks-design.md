---
parent: high-level-design
prefix: ASK
---
# Asks

What needs the person, in one place: the **inbox**. Whichever agent or directory it comes from, it is listed there with what the person needs
to decide it without remembering the matter. This page says what lies in the inbox, how each entry ends, and who may end it. How an agent
raises a permission ask, and how long its turn waits, is the run's matter (Runs); what an answer sets going is done by the part concerned.

`[inferred]` marks what the owner has not confirmed yet.

## What is in the inbox
| Kind | Comes from | Ends when |
|---|---|---|
| **Permission ask** | the agent of a child or of a one-off request, through its run | answered; declined when its time is over, not counting the time in which the computer sleeps (Runs); closed with its turn or its run |
| **Question about the work** | a spawning worker, for itself or one of its children | answered; closed with its worker; taken back by the spawning worker `[inferred]`; it stays open, and no time ends it |
| **Request to change a protected file**, such as those of `.ctxloom` | a spawning worker, or a worker of the person's own (Isolation) | agreed to or refused; closed with its worker |
| **Agreement to a less contained child** | the start of that child | agreed to, which holds for the worker until somebody stops it; refused, or declined when its time is over, not counting the time in which the computer sleeps (Workers); closed when the child is stopped or closed |
| **Message that nobody took** | a message of the person's that no turn had answered when its worker was closed | dismissed; for `resend` see open question 1 |
| **Child given up** | a child that kept crashing for the set time; its spawning worker gets one message that says so and why, beside this entry | the child is resumed, written to by the person or its spawning worker, or closed; dismissed `[inferred]` |
| **Child that does not answer** | a child that was asked twice and stayed silent (Workers), while its spawning worker rests: that one's agent does not run, and the news does not start it. While the spawning worker is at work, it gets the news and nothing stands here | the spawning worker goes on and its run has the news; something newer comes from the child; one of the two is closed; dismissed |
| **Worker that did not start** | the start of a worker that was to go on and whose role is refused now; it says why and what to do (Workers) `[inferred]` | the worker is started again or closed; dismissed |
| **Worker without a worktree** | a worktree that could not be made; it says why and what to do (Workers) | the worktree is made at the next try, or the worker is closed |
| **Damaged run store** | a worker whose run store cannot be read (Runs) | it is set aside on the person's word, or the worker is closed |
| **Close that does not end** | a worker that is closing and whose agent has not ended in time | the worker is closed |
| **Worker that goes on without something** | the start of a worker whose role no longer gives what it gave at the opening; it names it (LIB-PROFILE-002) | its next start; dismissed `[inferred]` |
| **Notice** | unusual spending, very many children | dismissed |

The first four are waited for by somebody; the others only tell. A child sends its question to its spawning worker, not to the inbox: the
spawning worker answers what it can. A permission ask goes straight to the person, and no message tells its spawning worker: the lists show that the child waits.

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
- What is open is shown as open, also after the end time that it shows: if the computer slept meanwhile, it can still be answered. Whether it has ended the domain says that raised it, and never the clock of the inbox.
- It ends once. A second answer changes nothing, and whoever gives it is told how the entry ended and when. The same answer sent again by a repeated call is no second answer.
- An answer goes straight to who asked and is recorded there. If the runner cannot be reached, the person is told so, and nothing is kept; if the run
  declined the ask meanwhile, the person is told that it came too late. The run decides, since it holds the turn.

## Commands
| Command | Does |
|---|---|
| `ctxloom inbox` or `inbox list` | what is open, oldest first; with an option also what has ended `[inferred]` |
| `ctxloom inbox show NAME` | everything about one entry |
| `ctxloom inbox answer NAME OPTION` | answers it with one of its options; for a question also with a text of one's own |
| `ctxloom inbox resend NAME`, `dismiss NAME` | `dismiss` for what only tells; `resend` was for a message that may be lost, see open question 1 |

A command that does not fit the entry's kind is refused and names the ones that do. The watch screen
shows the same inbox over the daemon's service, and the VS Code extension by calling these commands (User interfaces). For the opencode plugin see the open questions.

## Who may answer
**The person only.** What an agent is given to report with has no call that answers (RUN-PLACE-004). An agent in a container therefore cannot
answer at all. An agent that runs directly on the machine can run `ctxloom` as the person does; there the rule is asked for, and
enforced only as far as a hook goes. The answer records from where it came: which user, terminal and process `[inferred]`, so that it can at least be seen afterwards. That is enough until agents
run in containers, where none can answer.

## Where it is kept
**The inbox is a projection and no domain.** One projector follows every domain in which something can need the person, today `worker`, `session` and `run`, and folds their events into entries. `ctxloom inbox` reads it. An answer goes as a fact to the domain that raised the matter, and only to one that needs it:

| Kind | Raised by | Answer goes to |
|---|---|---|
| Permission ask | AskRaised, `run` | `run`, RecordAskAnswered, straight from the application |
| Question, change of a protected file, yes for a child on the host | PersonAsked, `worker` | `worker`, RecordPersonAnswered |
| What only tells: no worktree, not started, given up, a damaged store, a message still owed at a close, a close that does not end | the event of that name, `worker` | `worker`, RecordEntryDismissed, also after its close |
| Goes on without something | StartMade, `session` | `worker`, RecordEntryDismissed |
| Child that does not answer | the news of it at the spawning worker, `worker`: MessageAccepted, MessagesLeft, WorkerStopped or WorkerHalted (Workers) | `worker`, the spawning one, RecordEntryDismissed |

What settles which entry stands in Workers. A one-off request raises only asks; the rest it says at its terminal.

An entry's name is worked out from the event that raised it, so a projection that is built again gives the same names; if two are alike, the later one gets a third word. A fact cannot be refused: whoever answers too late, or second, is told by the command how the entry ended and when, which it reads from the inbox.
A permission ask is in the run's
record, keyed by the call that raised it: a repeated call makes no second entry. What the
tool would do may contain a secret; it is kept as the agent's program sent it and appears in no log.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| Where the person finds what needs them | One inbox for all kinds | A list for each kind; the terminal of the worker concerned | One place to look in the morning. Accepted: kinds with different commands in one list |
| Whether an entry is a domain of its own | No: a projector over the domains, and facts to those that need the answer | One stream for each entry | It would hold nothing that the domain concerned does not have, and each answer would take a step more |
| How an entry is named | Words, as for workers; the beginning suffices | Numbers | Easy to say and to type, and never used twice |
| An ask nobody answers in time | Declined, 5 minutes unless set otherwise | Kept open; waiting without end | See Runs. Accepted: nothing to agree to in the morning, the agent asks again |
| Time in which the computer sleeps, while something waits for the person | It does not count, neither for a permission ask (Runs, RUN-ASK-008) nor for the agreement to a child on the host (Workers, ISO-CHILD-001) | It counts for the second one | Nobody could answer meanwhile. The owner, 31 December: "Sleep does not count here either" |
| "For this session" and "always" | Passed on to the agent's program | Remembered by ctxloom | It is the program's own permission system |
| Whose question reaches the person | A spawning worker's; a child's goes to its spawning worker first | Every agent's | The person sees what an agent could not settle |
| How long a question about the work stays open | Until it is answered or taken back; no time ends it, and the alarm `person` is not set for it (Workers; ASK-WORK-001). The owner, 30 December | After a time it is declined and the spawning worker goes on by itself | No turn waits for it, and the spawning worker goes on with something else. Accepted: a question that nobody reads stays in the inbox |
| Whether an agent on the host can answer its own ask | It can, by running the command; the answer records where it came from, and that is enough until agents run in containers | A passphrase that the person types for each answer | A passphrase stops the obvious way and not a determined one. Accepted: on the host the rule is enforced only as far as a hook goes |
| What a child given up tells its spawning worker | One message that says so and why, beside the inbox entry | The inbox only | See Workers. Accepted: one message more |
| A child that does not answer, while its spawning worker rests | It stands in the inbox until the spawning worker goes on (ASK-CHILD-001) | Only the news to the spawning worker | Nobody reads that news while the spawning worker rests, and the child's work stands still. The owner, 31 December: "silent children: yes". Accepted: one entry that the spawning worker may settle by itself |
| From where the inbox knows that the spawning worker rests | From that worker's own events: it has decided whether the news goes to a run or starts one | From the child's, which cannot say it; from the lists | No projection is asked for what another one shows |

## Open questions
1. Does `ctxloom inbox resend` go? It was for a "message that may be lost", and nothing raises that entry any more: a message whose fate the program's adapter cannot tell is delivered (Runs, "Handing something over").
   What is left, a message that no turn had answered at a close, is only told and dismissed (Workers); one for which there is no room is refused at once. Proposed: remove the command; whoever wants to send such a message again writes to a worker.
2. Does ctxloom's plugin in opencode show the inbox to the person at that terminal? It runs inside the agent's program and reaches only the runner, whose service has no
   call that answers (RUN-PLACE-004), so it could show the inbox and not answer. Proposed: it shows how many entries wait and the command that lists them, and nothing more.
3. Does a child that thinks it has finished stand in the inbox too, while its spawning worker rests? For now only the list shows it `[inferred]` (Workers).
