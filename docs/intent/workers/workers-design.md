---
parent: high-level-design
prefix: WORKER
---
# Workers

The named uses of roles, each kept until it is closed, through crashes and clears. The design is still to be written; this page holds what is decided for it.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| What one named use of a role is called | Worker | Seat; session; agent; thread | It is what does the work, and what one does with it reads plainly: it is started, written to, stopped, closed. A seat is a place, though everything one does is done to somebody. A session is one conversation in Claude Code, opencode and ACP, and a clear ends it. An agent is the program at work, and the entries under `agents:` are roles. Accepted: programmers also say worker for a thread or a process |
| How long a worker keeps its role | For its whole life | Replaced, with the conversation cleared or kept | Whoever writes to a worker relies on what it is. Accepted: another role needs another worker, and messages and children do not move along |
| Whether a one-off request has a worker | No: it is a run of its own, makes no worker and belongs to none, and only the run is recorded. Without a role it runs the role `default`; if there is none, it is refused and the roles are listed | A worker like any other | Nobody returns to it, and the lists show the workers that matter. Accepted: a project without a role `default` must name one |
| What a title describes | The conversation; one set by hand stays until the next clear | The worker, for ever | A title that is no longer true is worse than none |
| Where a title comes from | From the program, if it makes one itself; else ctxloom makes it | Always ctxloom's; none where the program has none | ctxloom does not replace what the program does. Accepted: titles differ in style from program to program |
| How ctxloom makes a title | The daemon asks a model, for at most the time that is set (90 seconds unless changed), and once more after a usage limit. `ctxloom worker retitle` without a text is refused when no model is set for titles | Trying on; doing nothing without a word | A title is not worth more, and a refusal says what to set |
| What starts a stopped worker again | A resume, or a message from the person or its own orchestrator | Any message | Who stopped it must not find it at work again. Accepted: reports from its children wait |
| Resuming a worker that is in use | Refused, saying since when, how it was started, and how to follow or stop it. The stop it names works though the old runner does not react, and a resume then goes on in the same conversation | Joining it | A second agent for one worker would undo the first one's work |
| What a person's resume of a child does | It goes on in the background as a child, and the command says how to write to it | It comes to the person's terminal | Its orchestrator still gets the results, and a child runs in one way only. Accepted: talking with it goes through `worker send` |
| What counts as a crash of a child's agent | Any end in a turn that nobody asked for, whatever the exit code | Only a signal; only a signal or an error code | A program that fails often exits by itself, and its work would stop for the night. Accepted: a lasting fault is tried for a day |
| An idle child whose runner is gone | Starts again with its next message | At once | Nothing was cut off, and after a reboot every idle child would start together. Accepted: that message waits for a start |
| How long a child that keeps crashing is started again | For 24 hours unless set otherwise, after growing waits of at most 5 minutes; then it is in the person's inbox | A fixed number of tries | Sixty tries were used up in half a minute, before any fault could clear. Accepted: up to 5 minutes' delay once it has |
| What starts a child that was given up | What starts a stopped worker, with a fresh time; its agent goes on with the turn that was cut | Only the person's resume | One rule for both. Accepted: an orchestrator that keeps writing keeps the attempts going |
| A message to a person's own worker of which nobody knows whether it arrived: after a crash, or handed over while the daemon was away | Given to its next run, as for every worker (Runs, "Handing something over") | In the person's inbox as perhaps lost, to be sent again or dismissed | One rule for every worker, and nothing waits for the person. Accepted: the agent can be told a thing twice, and knows it by the id |
| Who keeps the worktree | The worker | The run | Unfinished work must outlive a run. Accepted: it stays on disk until the worker is closed |
| What guards removing a worker with its history | What it checks today: not running (an option of its own overrides that), ended at least 30 days ago unless set otherwise, not marked to be kept, no unsaved work in its worktrees; and it only reports unless told to go ahead | Refusing it from an agent; an ask to the person; a passphrase | None of them stops an agent on the host, which could delete the files. Accepted: such an agent can remove an older worker unseen |
| What an orchestrator is | A worker's agent, addressed by its worker | The worker itself | What it knows is in its conversation; what binds it to its children is kept with the worker |
| How an orchestrator learns how its child was started: changes that were left out, items that are held back or not given, prompts that are off | In the answer of the tool that launched the child; a repeated call gets the same answer `[inferred]` | A message of its own | The orchestrator reads it in the turn it is in. A message would start a turn that nobody asked for, at each launch. Accepted: the answer of the tool is longer |
| What may start again | What its role, the person's settings and her trust in the project allow now, judged in one place for every start: the first run, a resume, a clear, a restart after a crash, a message `[inferred]` | What was allowed when the worker was opened; a judgement of its own for each kind of start | Two places that judge come to differ, and a worker could go on without its guard or with its prompts off. Accepted: a worker can be refused that worked an hour ago |
| What the worker keeps from its opening | Program, model, effort and permissions, except those that a project gave which is no longer trusted. Guidance and items are the role's as they are now `[inferred]` | Everything from its opening; everything from the role as it is now | It stays what it was started as, and gets corrected guidance. Accepted: a changed model or permission in the role needs a new worker |
| A worker whose role is refused when it is to go on | Nothing starts. The inbox says why and what to do; a person who asked for the resume reads it in the command's answer `[inferred]` | It goes on as it was opened; it waits without a word | Refuse rather than weaken. Accepted: its work stops until the person acts, also at night |
| A library that cannot be read at a start | The daemon tries again, up to four times in all, a second apart; then the role counts as refused `[inferred]` | Refused at once | A file that is being written is whole a moment later |
| How a child learns that it is one | It is told at its launch, in the words below, with who its orchestrator is and how to report. After a clear, ctxloom asks the program's adapter to deliver the guidance | Told again after every clear | Claude Code has it in its system prompt, which a clear leaves alone; another program may need it again |
| Whom an orchestrator may stop or close | Its own children, with a tool | Nobody; anyone | At night somebody must be able to end a child that went wrong |
| Where a child works | In a worktree of its own, as every agent in a container does (Isolation) | In its orchestrator's folder | Two children must not write the same file |
| From what a worktree starts | A new branch. A child's starts at the commit its orchestrator is on; that of the person's own worker in a container, at the last commit. If uncommitted changes are left out, the orchestrator is told at once | With the uncommitted changes copied in | A change that exists twice clashes later. Accepted: the orchestrator commits first when the child needs them |
| When a child has no worktree | When its role says "same folder": it then works in its orchestrator's folder, which for a contained orchestrator is its worktree, and the two share it. Or when the project has no version control, for an agent on the host; then its orchestrator is told. A contained agent in a project without version control or without a commit is refused at its start (Isolation). A role can say "same folder" only once today's ctxloom is gone, which refuses a role with an entry that it does not know; until then every child has a worktree of its own | Always a worktree, else refused; saying it in ctxloom-next's own settings until then | A child that only reads needs none, and nothing is built that goes again. Accepted: a role that says so and still writes can clash; until then a reading child has a worktree that it does not need |
| What becomes of the worktree at a close | With everything committed, and no small ignored file outside the usual build folders, the folder goes and the branch stays. Otherwise the folder stays too, and the answer names what keeps it and says where it is. The build folders and the size are settings, `tree.build-folders` and `tree.ignored-size`; a file counts as small up to 1 MiB, each by itself | Both always kept; the close refused; ignored files not counted | Nothing unsaved is lost, a small file that version control ignores, such as a key, is not thrown away unseen, and the disk does not fill. Accepted: branches pile up, and a large ignored file, or one in a build folder, is lost |
| Closing a worker that has open children | Refused, and the answer names them. With a flag, `--with-children` (the tool has the same), it closes them all, the deepest first `[inferred]` | Closing them with it unasked; leaving them without an orchestrator | A child whose orchestrator is gone has nobody to report to, and a close should not lose their work unseen. Accepted: one more flag; a deep tree is closed at once |
| A child's run that does not end while its orchestrator is closed | The close waits longer than the time that the child has to stop, by a time that is set (3 seconds unless changed); if the run still lives then, the orchestrator stays open and the answer names the child | Closing the orchestrator all the same | The child may be at work in its orchestrator's folder, which would go. Accepted: the close has to be asked for again |
| Who learns that a child was given up | Its orchestrator, by one message that says so and why, beside the person's inbox entry | The inbox only | The orchestrator can go on without the child, or resume it, and need not wait for the person. Accepted: one message more |
| When records are deleted | ctxloom deletes none by itself, only on the person's word: a command for closed workers, by name or age, which shows first what would go. It removes the records of one-off requests too, by age. Built later. An agent on the host can run that command, which is the accepted cost of the host | By itself after a time | History is what the person may want in a year. Accepted: disk use until then |
| Who names a worker | ctxloom, never using a name twice; a title says what the work is about | Whoever starts it | Names cannot clash, and a closed worker's history keeps its name. Accepted: the name alone does not tell the work |

## What a child is told
The approved text, at its launch. `{worker}` is the child's name, `{orchestrator}` the orchestrator's, `{folder}` where the child works and `{branch}` its
branch:

```
You are {worker}, a child of {orchestrator}. Only message_send reaches {orchestrator}: send it your results, questions and blockers. Your plain answers reach nobody.
You work in {folder}, your own git worktree, on branch {branch}.
```

A child that shares its orchestrator's folder is told instead of the second line:

```
You work in {folder}, which you share with {orchestrator}.
```

## Open Questions & Future Decisions
1. Does every refusal of its role stop a worker that goes on? Taken until the owner has answered: yes. The alternative is that only a lost guard and prompts
   that are off stop it, and any other refusal is said while the worker goes on as it was opened. A fragment, bundle or parent that is missing is no refusal
   here: the worker goes on without it (LIB-PROFILE-002).
