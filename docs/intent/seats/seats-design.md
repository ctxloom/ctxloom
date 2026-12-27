---
parent: high-level-design
prefix: SEAT
---
# Seats

The named, lasting places in which agents work. The design is still to be written; this page holds what is decided for it.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| How long a role stays in a seat | For the seat's whole life | Replaced, with the conversation cleared or kept | Whoever writes to a seat relies on what it is. Accepted: another role needs another seat, and messages and children do not move along |
| Whether a one-off request has a seat | No: a role runs once, and only the run is recorded | A seat like any other | Nobody returns to it, and the lists show the seats that matter |
| What a title describes | The conversation; one set by hand stays until the next clear | The seat, for ever | A title that is no longer true is worse than none |
| What starts a stopped seat again | A resume, or a message from the person or its own orchestrator | Any message | Who stopped it must not find it at work again. Accepted: reports from its children wait |
| Resuming a seat that is in use | Refused, saying since when, how it was started, and how to follow or stop it. The stop it names works though the old runner does not react, and a resume then goes on in the same conversation | Joining it | A second agent in one seat would undo the first one's work |
| What a person's resume of a child does | It goes on in the background as a child, and the command says how to write to it | It comes to the person's terminal | Its orchestrator still gets the results, and a child runs in one way only. Accepted: talking with it goes through `seat send` |
| What counts as a crash of a child's agent | Any end in a turn that nobody asked for, whatever the exit code | Only a signal; only a signal or an error code | A program that fails often exits by itself, and its work would stop for the night. Accepted: a lasting fault is tried for a day |
| An idle child whose runner is gone | Starts again with its next message | At once | Nothing was cut off, and after a reboot every idle child would start together. Accepted: that message waits for a start |
| How long a child that keeps crashing is started again | For 24 hours unless set otherwise, after growing waits of at most 5 minutes; then it is in the person's inbox | A fixed number of tries | Sixty tries were used up in half a minute, before any fault could clear. Accepted: up to 5 minutes' delay once it has |
| What starts a child that was given up | What starts a stopped seat, with a fresh time; its unanswered messages are given again as a retry | Only the person's resume | One rule for both. Accepted: an orchestrator that keeps writing keeps the attempts going |
| A message that a person's own seat may have lost in a crash | In the person's inbox, to be sent again or dismissed | Sent again by itself | The person is there to judge |
| Who keeps the worktree | The seat | The run | Unfinished work must outlive a run. Accepted: it stays on disk until the seat is closed |
| What guards removing a seat with its history | What it checks today: not running (an option of its own overrides that), ended at least 30 days ago unless set otherwise, not marked to be kept, no unsaved work in its worktrees; and it only reports unless told to go ahead | Refusing it from an agent; an ask to the person; a passphrase | None of them stops an agent on the host, which could delete the files. Accepted: such an agent can remove an older seat unseen |
| What an orchestrator is | An agent in a seat, addressed by its seat | The seat itself | What it knows is in its conversation; what binds it to its children is in the seat |
| How a child learns that it is one | It is told at its launch, with who its orchestrator is and how to report. After a clear, ctxloom asks the program's adapter to deliver the guidance | Told again after every clear | Claude Code has it in its system prompt, which a clear leaves alone; another program may need it again |
| Whom an orchestrator may stop or close | Its own children, with a tool | Nobody; anyone | At night somebody must be able to end a child that went wrong |
| Where a child works | In a git worktree of its own | In its orchestrator's folder | Two children must not write the same file |
| Who names a seat | ctxloom, never using a name twice; a title says what the work is about | Whoever starts it | Names cannot clash, and a closed seat's history keeps its name. Accepted: the name alone does not tell the work |

## Open Questions & Future Decisions
None at present.
