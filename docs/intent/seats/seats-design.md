---
parent: high-level-design
prefix: SEAT
---
# Seats

The named, lasting places in which agents work. The design is still to be written; this page holds what is decided for it.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| How long a role stays in a seat | For the seat's whole life | Replaced, with the conversation cleared or kept | Whoever writes to a seat relies on who sits there. Accepted: another role needs another seat, and messages and children do not move along |
| Whether a one-off request has a seat | No: a role runs once, and only the run is recorded | A seat like any other | Nobody returns to it, and the lists show the seats that matter |
| What a title describes | The conversation; one set by hand stays until the next clear | The seat, for ever | A title that is no longer true is worse than none |
| What starts a stopped seat again | A resume, or a message from the person or its own orchestrator | Any message | Who stopped it must not find it at work again. Accepted: reports from its children wait |
| Resuming a seat that is in use | Refused, saying since when, how it was started, and how to follow or stop it | Joining it | A second agent in one seat would undo the first one's work |
| A message that a person's own seat may have lost in a crash | On the person's list, to be sent again or dismissed | Sent again by itself | The person is there to judge |

## Open Questions & Future Decisions
1. Does the worktree belong to the seat? `[inferred]`: yes, since unfinished work must outlive a run.
2. Is an orchestrator a seat or an agent?
3. Is an agent told once, at its launch, whether it is somebody's child?
