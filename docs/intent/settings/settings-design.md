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
| How much of it is shown | All that would run or loosen something: servers with command, address and the names of their variables; hooks of every type; commands and skills with the lines in them that run something; companions that the project registers; and every key of a program's own files that is not known to be harmless `[inferred]`. A key that ctxloom does not know, and a file that it cannot read, is shown as such. A value that comes from a secrets file is not. The list is made by what a start uses to give the items | Only hooks and servers; the keys that are known to run something | Whoever agrees should have seen to what, and a list of its own could differ from what is given. Accepted: the list is long, and names things that do nothing |
| Whose settings files count | Those of the project's folder, of the folder where the agent will work, and of the folders between them. If they hold something that was not shown, that start counts as not trusted, and says so `[inferred]` | Those of the project's folder only | A program reads the settings of its working folder, and a child's worktree can hold other files than those shown. Accepted: who works in subfolders with settings of their own says yes in each |
| What the yes is bound to | The project's path, links followed. A moved folder, a copy and another clone are asked about anew `[inferred]` | The project's id, which is committed with it | The id comes with a clone, and a stranger's clone could carry it. Accepted: a moved project is agreed to once more |
| The permissions that a project's files give a role, when the project is not trusted | They do not count, at a later start of a worker either: what the person's own settings say does, else the program's own defaults `[inferred]` | Those that were in force when the worker was opened | They could allow what nobody agreed to |
| Who can say yes | The person, at a terminal; the command refuses inside an agent's environment and without a terminal `[inferred]` | An option that answers yes | An agent should not agree for her. Accepted: on the host it is no wall, since an agent there can write the settings file |
| A role that cannot start here, for example because its program is not supported | It is refused by itself, with the reason, and is listed with it; the other roles start. A program's name that nobody knows still makes the whole file unreadable, as in today's program `[inferred]` | One such role refuses all | Whoever shares a project need not use the same programs. Accepted: a slip in a program's name stops every role of the file |
| Where it is allowed that a role starts without a guard that its program cannot carry | In the person's own settings, for the role that is named (AGENT-GUARD-001) | In the role, or in the project's settings; for all roles at once | Those are shared, and would switch off a guard for others. Accepted: one entry for each role and machine |
| Where the sites that contained agents may reach, and the proxy they go through, are set | In the person's own settings: the sites for a project or a role, the proxy for the machine (ISO-NET-002, ISO-NET-005) | In the role, or in the project's settings | A project could otherwise open its own wall |

What is held back until then is on the page of the [high-level design](../../high-level-design.md), "A cloned project runs nothing until the user trusts it".

## Open Questions & Future Decisions
1. When is the person asked again about a project that she trusted? Decided is that her yes lasts until she takes it back; asking again when something
   changed is wanted later (high-level design). Against that stands the way the yes is kept now: with a digest of what was shown, so that any change of it makes the
   project untrusted until the next yes. A bundle that is imported there and brings something to run is such a change. Proposed: ask again whenever
   something changes that would run. The price is a question after each such change, and until it is answered servers, hooks, commands and skills are held back.
2. The rest of the design.
