---
parent: high-level-design
prefix: SET
---
# Settings and trust

Where a setting lives and which one wins, and what a project may do before its user agrees. The design is still to be written; this page holds what is decided for it.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| How the user says that a project is trusted | By a command of its own, `ctxloom project trust`, which shows what the project would run; the yes goes into ctxloom-next's own settings | Asking today's program at each start | It works without today's daemon and after today's program is gone. Accepted: a project that today's program trusts is agreed to once more |

What is held back until then is on the page of the [high-level design](../../high-level-design.md), "A cloned project runs nothing until the user trusts it".

## Open Questions & Future Decisions
The rest of the design.
