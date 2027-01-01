---
parent: high-level-design
prefix: AGENT
---
# Agents

`[inferred]` marks what the owner has not confirmed. What this page says of opencode is read from the source of version 1.18.4, unless it is in the list of
what is still to be tried; what was tried with the program itself says so. What it says of Claude Code's switches and plugins is from its documentation.

## Purpose
What the adapter of an agent's program has to do, and how each program that ctxloom drives does it. An adapter is all that ctxloom knows of one program;
no other part names one. **It is pure knowledge and holds no state**: what a line of the program means, how a message or an interrupt is written, what the conversation's file says. It keeps no queue and no note of what was given or which turn runs; that is the run's (Runs). It decides **how** something is said to its program. It does **not** decide what the agent is told (Library), when (Runs), whether it
may start (Sessions) or where (Isolation).

A rule of ctxloom's holds for every program and stands once, in the part that owns it. Its scenarios are run with every program that has an adapter. Where
programs differ, the adapter names an ability, and the rule speaks of the ability. So a new program brings an adapter and few rules, or none.

## What every adapter answers
| Question | Claude Code | opencode |
|---|---|---|
| **How does a role reach it?** The part Library gives the items, the adapter writes them in the program's form into the worker's home | command line and settings file | `opencode.json`, `AGENTS.md` and directories in the directory that `OPENCODE_CONFIG_DIR` names |
| **What of it can it not carry?** | the adapter's list | see "What opencode does not carry" |
| **How is a child spoken to?** | its own stream of JSON | ACP version 1, `opencode acp` |
| **How is a worker at a terminal spoken to?** | through Claude's own message socket, which Claude does not document, so that a new version may change it; not through hooks, which cannot wake a program that waits | through ctxloom's plugin, which runs inside it and calls the runner |
| **Which ways of delivery has it?** | see Runs | see Runs |
| **What has it presented?** Unless the adapter looks for itself, the answer is "deliver" | the conversation's file | `session/load` replays the whole conversation, each message with its text |
| **Is the conversation's last turn still open?** Only then is the program told to go on (RUN-FEED-012) | the conversation's file | see the open questions |
| **When does a turn run, and what does it answer?** | said by the program; see "What Claude Code does" | see the open questions |
| **Does it recognise a message that comes twice?** | a child: by the id. At a terminal: the same text, if it comes again at once | see the open questions |
| **By which hook is it told guidance that changed, and how much does an answer take?** | UserPromptSubmit, and PostToolUse after a compaction; 10,000 characters | none is needed: it reads its file at every step |
| **Which guidance does its conversation hold?** | the conversation's file: the last `prompt_snapshot`, and the hooks' texts after the last compaction | what its file says now |
| **Does it go on with a turn that was cut?** | yes, with a variable at its start | not by itself; see the open questions |
| **What does a clear or a compaction remove?** | what hooks gave; the system prompt stays | nothing: guidance is read from its file at every step of the model |
| **Does it wait out a usage limit?** | see Runs | yes, for as long as it takes. It says when it tries next, which is the end of the limit only if the provider names one |
| **Are its prompts off?** | said by a mode in the role's settings | also when the role's settings say nothing; see below |
| **Does it make titles?** | yes | yes, in its first turn |
| **Does its agent still run?** | a file for each process | see "How a leftover agent is known" |
| **Which of the project's files make it run something?** | `.mcp.json`, `.claude/` | `opencode.json`, `opencode.jsonc`, `tui.json`, `tui.jsonc`, `.opencode/` |
| **By which switch does it leave these out?** | `--setting-sources user` | `OPENCODE_DISABLE_PROJECT_CONFIG` |
| **How is it told of the proxy in a container?** | by the usual variables (tried against a stand-in for the provider, with a small proxy written for the trial and not with smokescreen) | the same |
| **Where do its conversation and its memory lie?** In a container they stay from run to run, and the rest of a worker's home goes | see the open questions | see the open questions |
| **Has the person plugins of her own in it?** | yes; see "The person's own plugins" | not supported yet `[inferred]` |

The adapter answers from its program's own words and records wherever there are any. A version of the program that the adapter was not tried with is used, and
the start says so `[inferred]`.

## What a program cannot carry
A role is written once, and not every program can take all of it. The start names each item that its program is not given, and why. The same list stands in
`ctxloom role show` and in the run's record, beside what was left out by choice; it is one list with one form for every program. What is missing refuses no start `[inferred]`, except a guard.

### A guard
A guard is a hook that says `on_failure: deny`, wherever it stands. If the program cannot carry it, **the start is refused**, and the refusal names the guard and the program. A
setting of the person's own allows it for a role that it names; the start then says that the guard is not given. ctxloom cannot know what a hook's program will answer,
so its author says it; a hook that says nothing or `allow` and cannot be carried is named like the rest.

**Tools that a profile denies** (`deny_tools`) are a guard too: the adapter writes them into the program's settings, and a program that cannot take them has
lost a guard `[inferred]`. They hold in a project that is not trusted as well, since they only forbid.

A worker that goes on, after a resume, a clear or a crash, is judged like a new one; it is refused only for safety (a guard that its program cannot carry, or prompts that are off, Workers), and the person's inbox
says so `[inferred]`. `--degraded` does not change that: it is for guidance that is missing.

### Several hooks for one moment
Several bundles and profiles can bring a hook for the same moment. **All of them are given to the program, and none replaces another**; the role's list names each. The
adapter hands them over in the order of the role's items. In what order they run is the program's matter: Claude Code runs them side by side, so ctxloom
promises none.

**What a hook's own failure means is its author's to say**: `on_failure: allow` or `on_failure: deny`. A hook that crashes, is missing or takes too long then either lets the
act pass or forbids it. If nothing is said it is `allow`, and the failure is noted. The adapter says it to the program in the program's own way, for Claude Code as
`onFailure: "block"`. In a container the start is refused already if the program of a hook with `deny` is not inside (ISO-GUARD-001). A program that cannot be told `deny` has lost a guard `[inferred]`. In a bundle the key can stand only once today's ctxloom is gone, which
refuses a key that it does not know; until then every hook of a bundle or profile counts as `allow` `[inferred]`. ISO-GUARD-001 goes by the key where it stands.

A hook that is written so that it cannot be given is named at the start, with the reason: a directory whose name is no moment of ctxloom's, an entry that cannot be
read, a key in it that nothing reads, and a hook that a profile brings for one program only, under `ext`, which is not supported `[inferred]`.

### What opencode does not carry
| Of a role | opencode |
|---|---|
| Fragments, commands, servers, model | all, with the exceptions below |
| A server whose value from the environment holds a quote, a backslash or a line break | given. opencode puts the value into its file as raw text, which would break the file, so the adapter hands it the value escaped, in a variable of its own (tried) |
| Skills | all that have a name and a description. The documentation asks for a name of 1 to 64 small letters, digits and single hyphens; this version loads others too (tried) |
| Hooks before and after a tool or a shell command, after an edit, at the start of a session, at the start and end of a turn | through ctxloom's plugin |
| Hooks at the end of a session, at an ask, after a group of tools, at a shown message, before and after a compaction | not given. opencode tells a plugin of some of these, so more can follow; but none of them can forbid: the hook that would answer an ask is declared and never called |
| Hooks that are not a command line | not given |
| Effort | by ACP's session option, when the model has that effort; opencode refuses another |

## What Claude Code does
Seen with version 2.1.358 on Linux, on 31 December 2026, unless the row says "documented". The figures say how often it was seen of how often it was tried.

| What is done | What Claude does | Seen |
|---|---|---|
| A child begins a turn | it says `init`, with the ids of the messages that the turn took; no `init` came without a turn. The ids on `init` are not documented, those on the first reply are, and mean the same | 130 of 130 |
| A child's turn ends | `result`, with the ids that it answered. A turn that is killed has none | 113; 17 were killed |
| A child is given a message with priority `later` in a turn | it gets a turn of its own, after that one | 3 of 3 |
| A child is given a steer (`next`) in a turn | it is read in the turn, echoed, and named by that turn's `result`; if it comes too late, it gets its own turn | 3 of 3 each |
| A background command of a child ends | it begins a turn of its own, whose `init` names nothing | 6 of 6 |
| An interrupt reaches a child without a turn | it says `success` and does nothing | 3 of 3 |
| A child is given an id again that it has | no second turn, only a bare echo without `init`; also after a restart. Another text under the same id is dropped without a word | 17 of 17 |
| A child is given the id of a message that its conversation holds unanswered | swallowed without a word. Its next message works at once | 2 of 2; 6 of 6 |
| A child is killed in a turn and started with `CLAUDE_CODE_RESUME_INTERRUPTED_TURN` | it goes on, and `init` and `result` name the message of the cut turn | 12 of 12 |
| The same, when the tool's result was just appearing | the tool can run twice | 3 of 3 |
| It is told to go on, and its last turn is over | silence: no `init` and no `result` | 6 of 6 |
| It is told to go on after an API error more than six hours old, or after a hook, the limit of turns or plan mode stopped the turn | it does not go on | documented |
| It is killed with a message in its own queue | the message is gone, and not in the conversation's file | seen |
| At a terminal, a message is posted as `later` in her turn | its own turn after hers, whose UserPromptSubmit names it | 3 of 3 |
| At a terminal, the same text of the same sender comes again | dropped, after 5 and after 20 seconds with nothing in between; the documentation calls it a short window. After another message, 14 seconds later, it ran | 2 of 2 ran |
| She presses Esc | no Stop. The hook `Interrupt`, with the prompt's id; Claude has it since 2.1.335. A message in Claude's queue can begin 4 ms before that word | 5 of 5 |
| She types a clear with a message in Claude's queue | the queue survives, and the message begins a turn in the new conversation 0.08 to 0.2 seconds later | 3 of 3 |
| At a terminal, 60 seconds have passed since an ordinary turn, a prompt that a hook blocked, a Stop hook that failed or ran out of time, an API error (after StopFailure), or a turn with a background command | the hook `Notification` with `idle_prompt`, once, with `session_id` and `prompt_id` | 2 of 2 each |
| The same after Esc (130 seconds), or while text is typed and not sent (110 seconds) | no `idle_prompt` | 2 of 2 each |
| She sends queued messages with Ctrl+Enter | neither Stop nor Interrupt | documented |
| A hook at a prompt says that a guidance block is replaced | the new text is followed, and not mentioned to the person | 3 of 3, and 2 of 2 with the default model |
| The same says that a block no longer holds, and nothing replaces it | it is followed no longer | 3 of 3, 2 of 2 |
| A compaction | takes what hooks gave; the system prompt stays, and with it the old rule, if the summary leaves the new one out | 3 of 3 |
| The replacement is given again after it | followed | 6 of 6, 2 of 2 |
| A long text comes in parts, in the words of Runs | the earlier text is followed until the last part, then the new one | 3 of 3, 2 of 2 |
| A typed clear | takes what hooks gave; the system prompt is that of the running process | seen |
| A conversation is resumed with other guidance at its start | it keeps the system prompt it began with, and what hooks gave | seen |
| The runner is killed when a hook has answered | the file has the text, as `hook_additional_context`, exactly if the resumed agent knows it | 1 of 1 |
| Another hook blocks the prompt | the text is not in the file | seen |
| A hook's answer is over 10,000 characters | it goes into a file, and the agent sees the first 2,000 | documented |
| A hook at a prompt takes over 30 seconds | it is cancelled, and the prompt goes without it | documented |

**So the adapter reads:**

| Claude says | The run is told |
|---|---|
| a child: `init` | a turn has started, with the ids it names, or none |
| a child: the echo of a message | in a turn that had not taken it: it has joined. Outside a turn: nothing |
| a child: `result` | the turn has ended, with the ids it names; completed, failed or cut |
| UserPromptSubmit, of a child too | beside what follows here: which guidance is due is asked for (Runs) |
| PostCompact, and not PreCompact, which can still be stopped | the conversation was shortened |
| a terminal: UserPromptSubmit | a turn has started, or a prompt has joined, with the ids in its text and the prompt's id |
| a terminal: Stop, StopFailure | whatever runs has ended; StopFailure `rate_limit` is a usage limit, any other a failure |
| a terminal: Interrupt | the turn of that prompt has ended, interrupted by the person |
| a terminal: `idle_prompt` | the turn of that prompt has ended, if it still runs for ctxloom; else nothing |

`command_lifecycle` in the stream says the same more simply. No page documents it, so it is not used.

## opencode as a child
The runner starts `opencode acp` in the child's directory, with a home of its own, and speaks ACP with it over its input and output. The home holds its configuration and its
database, so a worker's sessions are its own and stay as long as the worker.

- **Messages.** A wake waits in the run until the turn has ended. A second prompt during a turn joins it: opencode saves it at once and takes it
  at its next step, also when the turn was about to end. That is a steer. There is no way to end a turn at its next point, so an urgent message becomes a steer, and the
  sender is told. `session/cancel` cuts the turn.
- **What it has presented.** opencode saves a message before the model is asked. A new runner loads the session, reads the replay, and looks for the id
  in it.
- **Guidance.** opencode reads its instruction files anew at every step of the model. The adapter gives a changed fragment by writing the file, and it is
  presented with the next step `[inferred]`. Nothing has to be given again after a compaction or a clear. Commands, skills and servers are read once, when the
  program starts, so a changed one is given with the next run.
- **A clear** is a new session of the same program. ctxloom starts the program anew all the same, as for every child (Runs).
- **An ask** comes as ACP's permission request. It is recorded with the run, the inbox shows it (Asks), and the runner answers with one of the options that opencode offers: once, always, reject.
  A plain rejection ends opencode's turn, and says only that the user rejected it. The decline of an ask that nobody answered has to leave the agent at work and tell it so
  (RUN-ASK-002). opencode's own server, which the plugin can call, takes a rejection with a text, and the turn then goes on; the plugin uses that for a decline
  and for a "no" `[inferred]`. Any rejection also rejects every other ask that is open in the session, without a text, and that would end the turn after all. The
  adapter therefore sets `experimental.continue_loop_on_deny`, with which no rejection ends the turn `[inferred]`.
- **A usage limit.** opencode waits and tries again by itself, without an end. ACP does not tell of it. opencode's own stream of events does, with the time of the next
  try; ctxloom's plugin passes that on. If the provider names no time, that is only the next try, and the lists say so `[inferred]`.
- **Children.** opencode's own way of starting helpers is switched off `[inferred]`, so that every child is ctxloom's and stands in the lists.
- **Its end.** The program ends when its input is closed.

## opencode at a terminal
The person sees opencode's own screen. What the runner does by ACP for a child, the plugin does here, inside the program: a prompt, a steer, a cut, the
session's messages. The program asks its person on its own screen, and ctxloom is not asked.

ctxloom's plugin is one file for both. It carries the hooks, tells the events that the runner needs, and does what ACP cannot. It holds no rule and keeps
nothing. **It calls the runner, never the other way round** `[inferred]`: by the agent's one opening and with the key of its run, and it keeps that call open to be
told of a message. So the runner needs neither an address nor a password of the program, and nothing changes when the program is in a container, into which nobody
can call.

## When its prompts are off
Claude Code asks unless it is told not to. opencode runs every shell command and every edit in its directory unless it is told to ask; by itself it asks only about files
outside that directory, files named `.env`, and a tool that is called over and over in the same way. So for opencode ISO-PROMPTS goes by what the agent **will do**: its prompts are off when a
shell command or an edit that the role does not name would run without asking. The adapter reads the role's permissions as its program would. A role that
says nothing about permissions is such a one. A role that names all of the shell has said so itself, and is left to its word (Isolation). An
entry for everything, `"*": "allow"`, names nothing `[inferred]`.

For Claude Code its mode decides, as before: the modes that never ask count as off. See the open questions for `acceptEdits`.

## Which rules opencode keeps, and how
Every rule of Runs, Sessions and Workers that is not named here does not touch the program, and holds as it stands.

| Rule | Child | At a terminal | Why |
|---|---|---|---|
| A message arrives once, also around a crash (RUN-FEED-001) | holds | holds | its record can be asked; from which moment is to be tried |
| The four ways of delivery (RUN-FEED-010, -005) | holds, urgent becomes a steer | the same | it cannot end a turn at its next point |
| Guidance after a clear or a compaction (RUN-FEED-006, -009) | holds, nothing to do | the same | read from its file at every step |
| Changed guidance (RUN-FEED-011) | holds in another way for fragments; a command, a skill or a server comes with the next run | the same | the file is written anew; the rest is read once, at the program's start |
| A stop (RUN-STOP-001), a closed terminal (RUN-LIFE-004), never two agents (RUN-LIFE-005) | holds | holds | process number and start time |
| Going on with a cut turn (WORKER-LOST) | **not known** | does not apply | it does not go on by itself; open question 1 |
| A usage limit (RUN-LIMIT-001, -004, -002) | holds: it waits by itself. Until when is known only if the provider says it | the same | a one-off request has to be ended by the runner, since the program would wait on |
| An ask waits, is answered, is declined (RUN-ASK-001, -002, -005) | holds, the decline by the plugin | does not apply | a plain rejection ends its turn |
| "Always" and "for this session" (RUN-ASK-006) | holds; "always" lasts as long as the program runs, and "for this session" is not offered | does not apply | the program offers once, always, reject |
| It asks on its own screen (RUN-ASK-007) | does not apply | holds | |
| It can be followed (RUN-WATCH-001) | holds, piece by piece | holds, piece by piece | ACP and the plugin tell each piece |
| Prompts off (ISO-PROMPTS) | holds, read as the program reads it | the same | it allows by default |
| A guard (AGENT-GUARD-001) | holds: refused for a guard at an ask, and for one that is no command line | the same | before a tool and a shell command a plugin can forbid, at an ask it cannot |
| A project that is not trusted (AGENT-TRUST-001) | holds | holds | it has a switch |
| What a role gives (LIB-PROFILE-001, LIB-ROLE-001, LIB-BLOCK-001) | holds with a loss that is said | the same | see "What opencode does not carry" |
| A title (WORKER-TITLE) | holds; the program's own | the same | its `title` agent makes one |

## A project that is not trusted
A program reads files of the project by itself, past ctxloom, and some of them run something: a server, a plugin, a hook. "A cloned project runs nothing" is
true only if the program is kept from them. What ctxloom itself would hand over of the project's servers, hooks, commands and skills is held back as well
(high-level design). **Until the person has trusted the project, every program is started without the project's own settings, by its own
switch, and the start says so.** `ctxloom project trust` shows these files too, with what they would run (SET-TRUST-001). In a trusted project the program reads the
project's files as it always does. A program without such a switch is named at the start; both that ctxloom drives have one.

The text of instruction files loads without trust. Claude Code still reads the project's own with its switch (tried, 29 December 2026), so nothing is done for
it; opencode's switch leaves it out, so its adapter gives it to the program, by its path.

| | Claude Code | opencode |
|---|---|---|
| **The switch leaves out** | the project's settings, hooks, servers, skills, commands and helpers (tried); not its instruction file | the project's configuration, with its servers, plugins, permissions and commands (tried), and its instruction file |
| **It does not leave out** | the person's own settings and plugins, which is right. `--strict-mcp-config` is not used: it would drop the servers of her plugins too | skills in the project's `.claude/skills` and `.agents/skills` (tried). They are text for the agent, but one that a person calls by name can run a command. `OPENCODE_DISABLE_EXTERNAL_SKILLS` keeps them out too `[inferred: that it is set]` |
| **Why its own question is not enough** | it asks at a terminal only; started as a child it loads the project's servers unasked | it does not ask |

## The person's own plugins
Claude Code has plugins, which bring servers for languages, skills, hooks and more. They are the program's matter: it finds, installs, updates and asks about them, and
ctxloom has no plugins of its own and no list of them. What ctxloom owes is that a worker's own home does not get in the way: the plugins that the person has set up for herself are there
for every worker of that program, and what she has answered about one is not asked again in the next worktree.

- **Claude's own scopes count** `[inferred]`: what the person installed for herself, for every worker; what a project's settings switch on, in a trusted project only.
- **Her answers are in two files** of the program: a yes and its scope in its settings, and what she said to the question about a language's plugin in `~/.claude.json` (seen in version
  2.1.358, not documented). Both have to outlast a worker, and no later start overwrites them `[inferred]`. Where they are kept is an open question.
- **The role's list names the plugins and not what they bring** `[inferred]`; what a plugin does is the program's to show.

## How a leftover agent is known
opencode keeps no file for a running process. A child ends by itself once its runner is gone, since its input is then closed. For what does not, the
runner has the process's number and its start time from the moment it started it, and records both; the runner that settles a lost run compares them with the system `[inferred]`. For an agent in a container the container's name takes their place (Runs).

## Relies on
- **Library** for the items, **Runs** for when each question is asked, **Isolation** for where the program runs and what it may see.
- **Settings and trust** for whether the project is trusted.
- The program: its documented options first, then its source. What is neither is tried, and written into the list below until then.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| What an adapter answers when it cannot say whether its program has presented a text | Deliver, as the common default; an adapter that can look into its program's record overrides it | Each adapter decides; "unknown" as a third answer | One rule for all, and a new adapter is right from its first day. Accepted: a text can come twice, under the same id |
| In which order opencode is built | After the Library and the containers; children first, then the person's terminal with the plugin | Before the containers; both together | Containers protect the person, and children need no screen |
| With what models opencode is tried | Local ones | A paid provider's login | They are slow and cost nothing |
| How the runner speaks to opencode as a child | ACP `[inferred: as today]` | Its local server for everything; a program for each turn | The high-level design prefers ACP. Accepted: a declined ask and a usage limit need the plugin beside it |
| How the runner speaks to opencode at a terminal | The plugin calls the runner and stays connected `[inferred]` | The runner calls the program's local server, whose address the plugin tells it, as today | One road for the host and for a container, which has one opening, outwards. Accepted: a plugin that is not loaded cannot be told anything |
| What happens to an item that the program cannot carry | It is named, with the reason, wherever the role's items are shown | Left out in silence | Nothing fails silently |
| A guard that the program cannot carry | The start is refused, naming guard and program; a setting of the person's own allows it for a role that it names | Named like the rest, and the start goes on | Whoever wrote a guard relies on it. Accepted: a role with such a guard does not start with that program until the person says so |
| Several hooks for one moment | All are given, none replaces another, and the role's list names each | The last one wins; one for each moment | Each bundle's author relies on their own. Accepted: ctxloom does not promise in what order they run |
| What it means when a hook itself fails | What its author says with `on_failure: allow` or `deny`; not set is allow, with a note | Always a no; always a yes; a mark `required: true` | The author knows whether the hook is a guard or a help. Accepted: a guard whose author said nothing fails open |
| A profile's denied tools when the program cannot carry them | Like a lost guard: the start is refused, unless the person's own settings allow it for that role `[inferred]` | Named like the rest, and the start goes on | It forbids, so somebody relies on it |
| A guard that is lost when a worker goes on | Refused as at a first start, and the person's inbox says so `[inferred]` | It goes on without the guard, and says so | A guard that is gone at night is what it was written against. Accepted: that worker's work stops until the person acts |
| When a role for opencode has its prompts off | When a shell command or an edit that the role does not name would run without asking | Only when the role says so in a word; when anything at all would run unasked | opencode allows by default, so a role that says nothing would act unasked. Accepted: such a role has to say what it allows, or run in a container |
| How the project's own files are kept from the program in a project that is not trusted | By the program's own switch, for every program; the start says so, and `project trust` shows these files too. A program without a switch is named | Refusing every start there; leaving them, as today; the program's own question | A person can look at a cloned project with an agent, and nothing of it runs. Accepted: the instruction files have to be given by the adapter |
| What an adapter keeps | Nothing: it is functions over what the program says and what its files hold | A queue of messages that it writes later, and a note of the turn, as it was built | The run decides, and a second memory disagreed with it. Goes with the owner's rule that a reactor has no state |
| Plugins of Claude Code | Supported: the program goes on managing them, and what the person has set up or answered holds for every worker | Each worker asks anew, as today; plugins as a kind of item in ctxloom's library | ctxloom does not replace what the program does. Accepted: what a plugin brings is not in the role's list `[inferred]` |

## Open Questions & Future Decisions
1. How does an opencode child go on with a turn that was cut? It does not by itself. Candidate: a prompt without content, on which it takes up the session as it stands; ctxloom
   would add no word. If that fails, the adapter needs a short text of ctxloom's, which Runs has decided against, or the child waits for its next message.
2. Does the measure for "prompts off" hold for Claude Code too? In its mode `acceptEdits` edits run unasked that no entry names, and the mode counts as asking today. Proposed: leave it; the answer
   was given for opencode, and the shell is still asked about.
3. Where are the person's answers about plugins kept? Proposed: by ctxloom, in one place for all her workers, read together with her own files; nothing is written into the program's own configuration.
   The alternative is to let the program write them there, as it does without ctxloom; then her other sessions have them too, and a worker's agent changes them.
4. Would a program without a switch for the project's files be refused in a project that is not trusted, or only named? It matters with the third program. Proposed: refused, by the
   tenet "refuse rather than weaken".
5. In which files does each program keep a worker's conversation and its memory, so that these can stay from run to run in a container while the rest of the home goes? It differs from
   program to program, so each adapter names the places. A one-off request keeps neither.

To be tried with the real program and a local model, before it is built:
- Claude Code's message socket at a terminal: that a message starts a turn at the prompt, that in a turn a wake comes after it, a steer at the next step, and an urgent message and an interrupt at once, and what a new version of Claude changes. Claude does not document it; today's ctxloom uses it.
- For opencode: how it says that a turn has started and ended and which messages it answered; whether `session/load` shows that the last turn is open; and whether it recognises a message that comes twice.
- From which moment a message is in the replayed conversation, when the program is killed at different moments. The same as the plugin sees it at a terminal.
- A prompt without content after a turn that was cut in a tool call, in the model's answer, and before the first word.
- Whether a changed `AGENTS.md` reaches a program that is running at its next step.
- A rejection with a text, with two asks open: that the turn goes on, and what the agent is told of the second. Who answers first when plugin and ACP both can.
- A usage limit, by a stand-in provider that answers with the limit: that the event arrives at the plugin with the time.
- That the program ends when its runner is killed while a tool runs, and what becomes of the tool's own process.
- How soon the plugin is loaded, whether a message that comes before that waits, and that a call it holds open for hours does not disturb the program.
- With the switches: that no plugin and no hook of the project runs, at a terminal too, and that an instruction file named by its path is still read. For Claude Code
  all of it: a child and a terminal with `--setting-sources user`, the servers of `.mcp.json`, and the person's plugins, which have to be there.
- For Claude Code's plugins: which files hold the answer to its question about a language's plugin, and that a second worktree is not asked.
