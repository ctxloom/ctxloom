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
| What `project trust` shows | What the project's roles and bundles would run, and what the files would run that each agent's program reads in the project by itself (Agents names them) | Only what ctxloom itself would give | The yes covers both. Accepted: a project is shown files of programs that the person does not use |
| Where it is allowed that a role starts without a guard that its program cannot carry | In the person's own settings, for the role that is named (AGENT-GUARD-001) | In the role, or in the project's settings; for all roles at once | Those are shared, and would switch off a guard for others. Accepted: one entry for each role and machine |

What is held back until then is on the page of the [high-level design](../../high-level-design.md), "A cloned project runs nothing until the user trusts it".

## Open Questions & Future Decisions
The rest of the design.
