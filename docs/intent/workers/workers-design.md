---
parent: high-level-design
prefix: WORKER
approved: 2026-12-29
---
# Workers

The named uses of roles, each kept until it is closed, through crashes and clears. This page holds what was decided for it and why, and then the design of the domain.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| What one named use of a role is called | Worker | Seat; session; agent; thread | It is what does the work, and what one does with it reads plainly: it is started, written to, stopped, closed. A seat is a place, though everything one does is done to somebody. A session is one conversation with an agent, here as in Claude Code, opencode and ACP, and a clear ends it. An agent is the program at work, and the entries under `agents:` are roles. Accepted: programmers also say worker for a thread or a process |
| How long a worker keeps its role | For its whole life | Replaced, with the session cleared or kept | Whoever writes to a worker relies on what it is. Accepted: another role needs another worker, and messages and children do not move along |
| Whether a one-off request has a worker | No: it makes no worker and belongs to none; its session and its run are recorded (Sessions). Without a role it runs the role `default`; if there is none, it is refused and the roles are listed | A worker like any other | Nobody returns to it, and the lists show the workers that matter. Accepted: a project without a role `default` must name one |
| What a title describes | The session; one set by hand stays until the next clear | The worker, for ever | A title that is no longer true is worse than none |
| Where a title comes from | From the program, if it makes one itself; else ctxloom makes it | Always ctxloom's; none where the program has none | ctxloom does not replace what the program does. Accepted: titles differ in style from program to program |
| How ctxloom makes a title | The daemon asks a model, for at most the time that is set (90 seconds unless changed), and once more after a usage limit. `ctxloom worker retitle` without a text is refused when no model is set for titles | Trying on; doing nothing without a word | A title is not worth more, and a refusal says what to set |
| What starts a stopped worker again | For a child a resume, or a message from the person or its own orchestrator; for a person's own worker a resume only, since its agent needs her terminal | Any message | Who stopped it must not find it at work again. Accepted: reports from its children wait |
| How a person opens a worker of her own | With one command, `ctxloom run ROLE`: it opens the worker and resumes it in her terminal | Two commands, one to open and one to start | She wants to begin work, not to manage steps. Accepted: if the start is refused, the worker is there already and rests until she resumes or closes it |
| `ctxloom worker clear` for a person's own worker | As for a child, the program ends when its turn has ended; but nothing starts again by itself. Her terminal is back at the shell, and her next resume begins with an empty conversation | Refused, with a word to type the program's own clear there | It also works from another window. Accepted: she has to resume it |
| Resuming a worker that is in use | Refused, saying since when, how it was started, and how to follow or stop it. The stop it names works though the old runner does not react, and a resume then goes on in the same session | Joining it | A second agent for one worker would undo the first one's work |
| What a person's resume of a child does | It goes on in the background as a child, and the command says how to write to it | It comes to the person's terminal | Its orchestrator still gets the results, and a child runs in one way only. Accepted: talking with it goes through `worker send` |
| What counts as a crash of a child's agent | Any end in a turn that nobody asked for, whatever the exit code | Only a signal; only a signal or an error code | A program that fails often exits by itself, and its work would stop for the night. Accepted: a lasting fault is tried for a day |
| An idle child whose runner is gone | Starts again with its next message | At once | Nothing was cut off, and after a reboot every idle child would start together. Accepted: that message waits for a start |
| How long a child that keeps crashing is started again | For 24 hours unless set otherwise, after growing waits of at most 5 minutes; when the next try would come later than that, it is given up and is in the person's inbox | A fixed number of tries | Sixty tries were used up in half a minute, before any fault could clear. Accepted: up to 5 minutes' delay once it has, and as much too early a giving up |
| What starts a child that was given up | What starts a stopped worker, with a fresh time; its agent goes on with the turn that was cut | Only the person's resume | One rule for both. Accepted: an orchestrator that keeps writing keeps the attempts going |
| A message to a person's own worker of which nobody knows whether it arrived: after a crash, or handed over while the daemon was away | Given to its next run, as for every worker (Runs, "Handing something over") | In the person's inbox as perhaps lost, to be sent again or dismissed | One rule for every worker, and nothing waits for the person. Accepted: the agent can be told a thing twice, and knows it by the id |
| Who keeps the worktree | The worker | The run | Unfinished work must outlive a run. Accepted: it stays on disk until the worker is closed |
| What guards removing a worker with its history | What it checks today: not running (an option of its own overrides that), ended at least 30 days ago unless set otherwise, not marked to be kept, no unsaved work in its worktrees; and it only reports unless told to go ahead | Refusing it from an agent; an ask to the person; a passphrase | None of them stops an agent on the host, which could delete the files. Accepted: such an agent can remove an older worker unseen |
| What an orchestrator is | A worker's agent, addressed by its worker | The worker itself | What it knows is in its session; what binds it to its children is kept with the worker |
| How an orchestrator learns how its child was started: changes that were left out, items that are held back or not given, prompts that are off | In the answer of the tool that launched the child; a repeated call gets the same answer `[inferred]` | A message of its own | The orchestrator reads it in the turn it is in. A message would start a turn that nobody asked for, at each launch. Accepted: the answer of the tool is longer |
| What may start again | What its role, the person's settings and her trust in the project allow now, judged in one place for every start: the first run, a resume, a clear, a restart after a crash, a message `[inferred]` | What was allowed when the worker was opened; a judgement of its own for each kind of start | Two places that judge come to differ, and a worker could go on without its guard or with its prompts off. Accepted: a worker can be refused that worked an hour ago |
| What the worker keeps from its opening | Program, model, effort and permissions, except those that a project gave which is no longer trusted; a model that the person chose at the terminal takes the place of the first one. Guidance and items are the role's as they are now `[inferred]` | Everything from its opening; everything from the role as it is now | It stays what it was started as, and gets corrected guidance. Accepted: a changed model or permission in the role needs a new worker |
| A worker whose role is refused when it is to go on | Nothing starts. The inbox says why and what to do; a person who asked for the resume reads it in the command's answer `[inferred]` | It goes on as it was opened; it waits without a word | Refuse rather than weaken. Accepted: its work stops until the person acts, also at night |
| A library that cannot be read at a start | The daemon tries again, up to four times in all, a second apart; then the role counts as refused `[inferred]` | Refused at once | A file that is being written is whole a moment later |
| How a child learns that it is one | It is told at its launch, in the words below, with who its orchestrator is and how to report. After a clear, ctxloom asks the program's adapter to deliver the guidance | Told again after every clear | Claude Code has it in its system prompt, which a clear leaves alone; another program may need it again |
| Whom an orchestrator may stop or close | Its own children, with a tool | Nobody; anyone | At night somebody must be able to end a child that went wrong |
| Where a child works | In a worktree of its own, as every agent in a container does (Isolation) | In its orchestrator's directory | Two children must not write the same file |
| From what a worktree starts | A new branch. A child's starts at the commit its orchestrator is on; that of the person's own worker in a container, at the last commit. If uncommitted changes are left out, the orchestrator is told at once | With the uncommitted changes copied in | A change that exists twice clashes later. Accepted: the orchestrator commits first when the child needs them |
| When a child has no worktree | When its role says "same directory": it then works in its orchestrator's directory, which for a contained orchestrator is its worktree, and the two share it. Or when the project has no version control, for an agent on the host; then its orchestrator is told. A contained agent in a project without version control or without a commit is refused at its start (Isolation). A role can say "same directory" only once today's ctxloom is gone, which refuses a role with an entry that it does not know; until then every child has a worktree of its own | Always a worktree, else refused; saying it in ctxloom-next's own settings until then | A child that only reads needs none, and nothing is built that goes again. Accepted: a role that says so and still writes can clash; until then a reading child has a worktree that it does not need |
| What becomes of the worktree at a close | With everything committed, and no small ignored file outside the usual build directories, the directory goes and the branch stays. Otherwise the directory stays too, and the answer names what keeps it and says where it is. The build directories and the size are settings, `tree.build-directories` and `tree.ignored-size`; a file counts as small up to 1 MiB, each by itself | Both always kept; the close refused; ignored files not counted | Nothing unsaved is lost, a small file that version control ignores, such as a key, is not thrown away unseen, and the disk does not fill. Accepted: branches pile up, and a large ignored file, or one in a build directory, is lost |
| Closing a worker that has open children | Refused, and the answer names them. With a flag, `--with-children` (the tool has the same), it closes them all, the deepest first `[inferred]` | Closing them with it unasked; leaving them without an orchestrator | A child whose orchestrator is gone has nobody to report to, and a close should not lose their work unseen. Accepted: one more flag; a deep tree is closed at once |
| A child's run that does not end while its orchestrator is closed | The close waits longer than the time that the child has to stop, by a time that is set (3 seconds unless changed); if the run still lives then, the orchestrator stays open and the answer names the child | Closing the orchestrator all the same | The child may be at work in its orchestrator's directory, which would go. Accepted: the close has to be asked for again |
| Who learns that a child was given up | Its orchestrator, by one message that says so and why, beside the person's inbox entry | The inbox only | The orchestrator can go on without the child, or resume it, and need not wait for the person. Accepted: one message more |
| When records are deleted | ctxloom deletes none by itself, only on the person's word: a command for closed workers, by name or age, which shows first what would go. It removes the records of one-off requests too, by age. Built later. An agent on the host can run that command, which is the accepted cost of the host | By itself after a time | History is what the person may want in a year. Accepted: disk use until then |
| Who names a worker | ctxloom, never using a name twice; a title says what the work is about | Whoever starts it | Names cannot clash, and a closed worker's history keeps its name. Accepted: the name alone does not tell the work |

## The domain `worker`
A name that one can write to, and what outlives every conversation: its role, its family, its directory, and whether it may work at all. Its aggregate lives in the daemon. The owner approved this page on 29 December 2026; what is marked `[inferred]` he has not confirmed singly.

**It decides:** who may stop, clear or close it, and wake it; whom its own agent may reach; whether a session may take a message now; whether it may close.

**It holds in mind:** kind, role, orchestrator, project · directory and branch, or that they are being made · **why it rests**, each reason beside the others: *something is missing* (its worktree, a readable store), which only its repair takes off; the person *is asked* about the host, which lasts as long as the question is open; *it waits* (stopped, given up, refused), which whoever may wake it takes off · what it was opened with: program, model, effort, permissions, and which of them a project gave · whether it may start without what is missing · whether its agent runs in a container · the person's yes for the host · children that are not closed · who wrote to it · the number of its present session, and whether the next one is awaited · messages that no session has, whole · open questions to the person · closing or closed. "A message" is what Sessions says.

**Who may wake it:** for a child, the person or its orchestrator by a message, and the person by a resume. Its own children never wake a worker. A person's own worker only a resume, since its agent needs her terminal. If then no reason is left, it rests no more, and what it held is passed on; if its directory is missing, that is made first. A start that is ready takes off "given up", "refused" and the question for the host, but never "stopped".

**Whom its agent may write to:** on the host everybody. In a container its orchestrator, its children, and each one who wrote to it first.

### Commands
| Command | From | Carries | Records | Refused as |
|---|---|---|---|---|
| **OpenWorker** | the person's door; another worker (policy) | name, kind, role, orchestrator and whether that one's agent is in a container, project, title, the first message; the directory, or that a worktree is wanted and from which commit; whether it may start without what is missing; whether the role exists, looked up at the door | WorkerOpened, MessageAccepted?, then WorktreeWanted or SessionWanted | NameTaken, BadName, NoSuchRole |
| **SendToWorker** | the person's door; another worker (policy) | id, text, urgency, who sends | MessageAccepted; if it wakes: MessagesPassedOn?, WorktreeWanted? | NoSuchWorker `[inferred]`, if it was never opened; IsClosed, IsClosing |
| **StopWorker** | the person's door; its orchestrator's agent, by a tool | who asks, until when it may take | WorkerStopped; an open question for the host is over with it | NoSuchWorker `[inferred]`, NotYourChild, IsClosed |
| **ResumeWorker** | the person's door; an orchestrator wakes its child with a message | whether it may start without what is missing | WorkerResumed, MessagesPassedOn?, WorktreeWanted? | NoSuchWorker `[inferred]`, StoreIsDamaged, IsClosed, IsClosing |
| **ClearWorker** | the person's door; its orchestrator's agent, by a tool | who asks | ClearAsked | NoSuchWorker `[inferred]`, NotYourChild, NotClearable, IsClosed |
| **CloseWorker** | the person's door; its orchestrator's agent, by a tool; its closing orchestrator (policy) | who asks, with its children or not, until when it may take | CloseAsked, then what CloseAsked waits for has come: SessionEndWanted or WorkerClosed | NoSuchWorker `[inferred]`, NotYourChild, OpenChildren (their names), IsClosed |
| **SetStoreAside** | the person's door | | StoreAsideWanted | NoSuchWorker `[inferred]`, StoreIsNotDamaged, IsClosed |
| **SendMessage** | its own agent's tool, by its run (policy) | to whom, id, text, urgency | MessageSent; if that one is not within reach: MessageAccepted from ctxloom, which names whom it can write to `[inferred]` | IsClosed |
| **OpenChild** | its own agent's tool | role, message, title, from which commit, "same directory", whether it may start without what is missing; the name is made at the door. Kind, orchestrator, project and directory come from this worker, not from the agent | ChildWanted | NoSuchRole, IsClosing |
| **AskPerson** | its own agent's tool | a question about the work with its choices; or a change to a protected file: which, the id of its present text, the new text, the reason | PersonAsked | NotInItsWorktree `[inferred]`, for a file elsewhere; NotFromAChild, for one that has no children |

An agent stops, clears and closes its child by asking the child, which knows its orchestrator and refuses everybody else. For a message and a new child it asks its own worker, which alone knows whom it may reach and which children it has. A person who resumes a worker that is in use is told so by the door, which reads the lists; a resume that crosses with a start changes nothing.

### Facts
| Fact | From | Carries | Records |
|---|---|---|---|
| **RecordWorktreeMade** | reactor `worker-files` | directory, branch, what was left out | WorktreeMade; with it, in the same step, SessionWanted, which sleeps if the worker was stopped meanwhile; or WorkerClosed if it is closing |
| **RecordWorktreeRefused** | reactor `worker-files` | why | WorktreeRefused; or WorkerClosed if it is closing |
| **RecordWorktreeEnded** | reactor `worker-files` | removed, already gone, kept or failed; what keeps it | WorktreeEnded |
| **RecordStoreSetAside** | reactor `worker-files` | which file, where it lies now; or why it could not be moved | StoreSetAside, MessagesPassedOn?; if it could not be moved, StoreDamaged with that reason, and the person can ask again `[inferred]` |
| **RecordWorkerSetUp** | session (policy), at each start | run, program, model, effort, permissions, which of them a project gave, where it runs | WorkerSetUp, MessagesPassedOn?: the first time; when it runs somewhere else; when the person switched the model; when it takes a reason to rest off. Else nothing |
| **RecordStartRefused** | session (policy) | run, why, what to do, what a yes would allow | PersonAsked, if a yes would allow it, unless that question is open; else WorkerHalted |
| **RecordSessionGivenUp** | session (policy) | run, since when, tries, the cause; or that a run could not be settled, and where its agent runs | WorkerHalted |
| **RecordSessionEnded** | session (policy) | session, how, the messages never given; the run that goes on in the next one after a typed clear | of the present session or a later one: SessionWanted for the number after it, if it is not closing, or still waits for children `[inferred]`: when the last child has reported, that session is ended; else WorkerClosed, but with a run that goes on SessionWanted and SessionEndWanted for that session. Of an earlier one: MessagesPassedOn? |
| **RecordMessagesReturned** | the policy whose messages the session refused as over | session, the messages, whole | MessagesPassedOn to a newer session; if that session is still the present one: MessagesPassedOn to none; if it is closed: MessageTurnedDown* |
| **RecordMessageTurnedDown** | the policy whose message the session refused as too much | the message, why | MessageTurnedDown |
| **RecordStoreDamaged** | session (policy) | run, what cannot be read | StoreDamaged; nothing if it is known to be damaged |
| **RecordPersonAnswered** | the person's door, from what the inbox shows | which question, the answer, who | PersonAnswered; with it for the host and yes: MessagesPassedOn?; for the host and no: WorkerHalted; for a question: MessageAccepted. Nothing if it is answered or over |
| **RecordChangeMade** | reactor `worker-files` | which question; written, or not since the file had changed, or why it could not be written | MessageAccepted, from ctxloom: its agent is told |
| **RecordEntryDismissed** | the person's door, from what the inbox shows | which entry | EntryDismissed, also after the close |
| **RecordChildNotOpened** | the policy whose OpenWorker was refused | child, why | ChildNotOpened, MessageAccepted: its agent is told |
| **RecordChildClosed** | the child's worker (policy) | child | ChildClosed; the last one of a close: SessionEndWanted or WorkerClosed |
| **RecordNews** | another worker, or a policy whose command another worker refused | about whom, what happened, what to do | MessageAccepted, from ctxloom: its agent is told |
| the alarms `close`, `person` | angzarr's scheduler | which one | `close`: CloseFailed while children are waited for, else CloseDelayed, and the alarm is set again; `person`, one for each question, with its name: PersonAnswered as declined, for the host with WorkerHalted |

### Events
| Event | Carries | What the fold does with it | Who acts on it |
|---|---|---|---|
| **WorkerOpened** | name, kind, role, orchestrator and whether its agent is in a container, project, title; the directory, if it needs no worktree; whether it may start without what is missing | sets them | |
| **WorktreeWanted** | name, project, from which commit | the worktree is being made; keeps the commit, for a second try | `worker-files` |
| **WorktreeMade** | directory, branch, what was left out | keeps directory and branch, and that they are its own; the answer of the launching tool reads what was left out | |
| **WorktreeRefused** | why, what to do; for the policy: name, orchestrator | misses its worktree | its orchestrator |
| **SessionWanted** | number; whether it sleeps, starts with a message, or starts at once; until when a stop may take, if it sleeps; for the session, which knows nothing yet: all of SessionOpened, with the yes and what may be missing, and the run that goes on in it; for the first one the title; the messages held, whole | the one event that begins a session, whatever came before it: a worktree that is made, a worker that needs none, or a session that has ended. That session is the present one; holds no message | session |
| **MessageAccepted** | the message, and whether it may wake; the session it goes to, or none | none: holds it. The sender counts as one who wrote to it. If it may wake: waits no more | session |
| **MessagesPassedOn** | the messages, whole; the session they go to, or none | holds them no more; none: holds them | session |
| **MessageTurnedDown** | id, sender, why | | the sender's worker |
| **WorkerStopped** | session or none, until when | waits: stopped; the person's yes and "without what is missing" are over, and an open question for the host too | session |
| **WorkerResumed** | session or none, whether it may start without what is missing; for the session: the person's yes; whether something still holds it | waits no more; keeps what may be missing | session, unless something holds it |
| **WorkerSetUp** | run, program, model, effort, permissions; which of them a project gave; where it runs | keeps the four of the first start for every later session, and a model that the person chose instead; where it runs; takes off "given up", "refused" and the question for the host | |
| **WorkerHalted** | why: refused, with what to do; or kept crashing, with since when and how many tries; or where an old agent still runs; for the policy: name, orchestrator | waits, for that reason; if an old agent still runs, the present session counts again, and no next one is awaited | its orchestrator |
| **StoreDamaged** | run, what cannot be read; for the policy: name, orchestrator | misses a readable store | its orchestrator |
| **StoreAsideWanted** | name; for the reactor: the session and the file that cannot be read, as StoreDamaged said `[inferred]` | | `worker-files` |
| **StoreSetAside** | where it lies; for the policy: session, name, orchestrator, and whether it still waits | has a store again | session, unless it waits; its orchestrator: something may be missing |
| **PersonAsked** | what for: the host for this worker, a question, a change; the text, the choices, until when, which only the question for the host has: a question or a change stays open `[inferred]`; for a change all that AskPerson says; for the policy, for the host: name, orchestrator | an open question, with the change that is asked for; for the host: rests while it is open, and no message starts it | alarm `person`; its orchestrator, for the host |
| **PersonAnswered** | which, the answer, who; for policy and reactor: for a yes for the host the session, and whether something else still holds it, for a yes to a change the directory, file, old id and new text | takes it off; keeps a yes for the host until a stop | session; `worker-files`, for a change |
| **EntryDismissed** | which entry | | |
| **ClearAsked** | session | the next session is awaited: messages are held | session |
| **CloseAsked** | who asked, the children to be closed, until when | closing; waits for those children, and for a directory that is being made | those children; alarm `close` |
| **CloseFailed** | the children still open; for the policy: who asked | no longer closing. Only while children are waited for | alarm; who asked |
| **CloseDelayed** | the session that has not ended, until when it is tried again; for the policy: who asked | goes on closing | session: EndSession once more; alarm `close`; who asked, the first time |
| **SessionEndWanted** | session, until when | closing for good: there is no way back | session; alarm `close` |
| **WorkerClosed** | for policy and reactor: name, orchestrator, directory, branch, whether they are its own; senders of messages that nobody took | closed: every later command is refused, facts of the person are still taken | `worker-files`; its orchestrator, if there is no worktree to settle; those senders |
| **WorktreeEnded** | how, the directory, what keeps it, why; for the policy: name, orchestrator | the directory is gone, or stays | its orchestrator |
| **MessageSent** | to whom, id, text, urgency; for the policy: its own name | | the other worker |
| **ChildWanted** | what OpenWorker carries | adds the child | the child's worker |
| **ChildNotOpened** | child | takes the child off | |
| **ChildClosed** | child | takes the child off; a close waits for one less | |

**A typed clear that crosses with a stop or a close.** The runner has gone on in the next session before the worker hears of it. SessionEnded names the run that goes on, SessionWanted hands it on, and the next session knows from its opening that this run lives: so it is stopped or ended there, and no worktree is removed under a living agent.

Two resumes at once from two terminals: both are recorded, one starts, and the other terminal is told so when its runner finds the lock taken.

A child stays in its family as long as it is open: one that was refused, given up or has no worktree can still be written to, stopped and closed.

### What is folded into lists
| Projection | Folds | Shows |
|---|---|---|
| `worker-list` | openings, directories, SessionWanted, why it rests, closings, children | who there is, whose child, in which directory, why it rests, and which session is the present one |
| `inbox`, one for all domains (Asks) | what raises an entry, and what settles it: see below; WorkerOpened, for name and role | what needs the person |

| Entry | Raised by | Settled by, besides WorkerClosed |
|---|---|---|
| yes for the host, question, change | PersonAsked | PersonAnswered; for the host also WorkerStopped |
| no worktree | WorktreeRefused | WorktreeMade |
| not started, given up | WorkerHalted | WorkerResumed, a MessageAccepted that may wake, WorkerSetUp, EntryDismissed |
| a damaged store | StoreDamaged | StoreSetAside |
| goes on without something | StartMade of the session | the next StartMade, EntryDismissed |
| a message turned down, or left at a close, of the person's | MessageTurnedDown, WorkerClosed | EntryDismissed only |
| a close that does not end | CloseDelayed | nothing else |

### What goes out to another domain, or to another worker
Each row is a policy of the daemon that follows `worker`. It sees the event alone.

| Policy | Event here | becomes | in | If it is refused |
|---|---|---|---|---|
| `ToSession` | SessionWanted | command OpenSession | session | over: fact RecordMessagesReturned, to this worker |
| | MessageAccepted with a session, MessagesPassedOn | command TakeMessage, for each | session | over: the same; too much: fact RecordMessageTurnedDown |
| | WorkerStopped with a session | command StopSession | session | nothing: it is over |
| | WorkerResumed, StoreSetAside, PersonAnswered with a yes for the host, each with a session and nothing that still holds it | command StartSession | session | nothing: it runs, or is over |
| | ClearAsked | command ClearSession | session | nothing: it is over |
| | SessionEndWanted, CloseDelayed | command EndSession | session | nothing: it is over |
| `Family` | ChildWanted | command OpenWorker | the child | fact RecordChildNotOpened, to this worker |
| | MessageSent | command SendToWorker | the other worker | fact RecordNews, to this worker |
| | CloseAsked, for each child | command CloseWorker, with its children | the child | the same |
| | PersonAsked for the host, WorktreeRefused, WorkerHalted, StoreDamaged, StoreSetAside | fact RecordNews | the orchestrator | cannot be |
| | WorktreeEnded; WorkerClosed without a directory of its own | fact RecordChildClosed, and RecordNews if the directory stays | the orchestrator | |
| | MessageTurnedDown; WorkerClosed, for messages nobody took | fact RecordNews | the sender | |
| | CloseFailed, CloseDelayed, asked by another worker | fact RecordNews | who asked | |
| `Alarms` | PersonAsked, CloseAsked, SessionEndWanted, CloseDelayed, and what ends them | sets or cancels an alarm of angzarr's | worker | |

Both stay inside the daemon; `Alarms` sets the alarms of PersonAsked, CloseAsked, SessionEndWanted and CloseDelayed, and cancels them. The flows across all domains stand in Sessions, "How it flows". A close with children is a matter of several workers, and the worker that is closing joins it: it records whom it waits for and goes on when the last has reported.

### Its reactor
| Reactor | On | Does outside | Why neither a policy nor the aggregate can | Asked twice, or killed |
|---|---|---|---|---|
| `worker-files` | WorktreeWanted; WorkerClosed with a worktree of its own; StoreAsideWanted; PersonAnswered with a yes to a change | makes a worktree, removes it, moves a damaged run store aside, or writes the agreed text, if the file is still the one that was asked about | both touch no files. A runner cannot either: no run lives when a worktree is removed, and none need live when a change is agreed to | the first commit is written down before the directory is made, and both are found again; what is removed or moved already is found so. A file that has the agreed text already counts as written; one that has neither the old nor the new is left alone |

## What a child is told
The approved text, at its launch. `{worker}` is the child's name, `{orchestrator}` the orchestrator's, `{directory}` where the child works and `{branch}` its
branch:

```
You are {worker}, a child of {orchestrator}. Only message_send reaches {orchestrator}: send it your results, questions and blockers. Your plain answers reach nobody.
You work in {directory}, your own git worktree, on branch {branch}.
```

A child that shares its orchestrator's directory is told instead of the second line:

```
You work in {directory}, which you share with {orchestrator}.
```

## Open Questions & Future Decisions
1. Does every refusal of its role stop a worker that goes on? Taken until the owner has answered: yes. The alternative is that only a lost guard and prompts
   that are off stop it, and any other refusal is said while the worker goes on as it was opened. A fragment, bundle or parent that is missing is no refusal
   here: the worker goes on without it (LIB-PROFILE-002).
