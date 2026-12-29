---
parent: high-level-design
prefix: AGENT
---
# Agents

`[inferred]` marks what the owner has not confirmed. What this page says of opencode is read from the source of version 1.18.4, unless it is in the list of
what is still to be tried.

## Purpose
What the adapter of an agent's program has to do, and how each program that ctxloom drives does it. An adapter is all that ctxloom knows of one program;
no other part names one. It decides **how** something is said to its program. It does **not** decide what the agent is told (Library), when (Runs), whether it
may start (Workers) or where (Isolation).

A rule of ctxloom's holds for every program and stands once, in the part that owns it. Its scenarios are run with every program that has an adapter. Where
programs differ, the adapter names an ability, and the rule speaks of the ability. So a new program brings an adapter and few rules, or none.

## What every adapter answers
| Question | Claude Code | opencode |
|---|---|---|
| **How does a role reach it?** The part Library gives the items, the adapter writes them in the program's form into the worker's home | command line and settings file | `opencode.json`, `AGENTS.md` and folders in the directory that `OPENCODE_CONFIG_DIR` names |
| **What of it can it not carry?** | the adapter's list | see "What opencode does not carry" |
| **How is a child spoken to?** | its own stream of JSON | ACP version 1, `opencode acp` |
| **How is a worker at a terminal spoken to?** | through its hooks | through ctxloom's plugin, which runs inside it and calls the runner |
| **Which ways of delivery has it?** | see Runs | see Runs |
| **What has it presented?** Unless the adapter looks for itself, the answer is "deliver" | the conversation's file | `session/load` replays the whole conversation, each message with its text |
| **Does it go on with a turn that was cut?** | yes, with a variable at its start | not by itself; see the open questions |
| **What does a clear or a compaction remove?** | see Runs | nothing: guidance is read from its file at every step of the model |
| **Does it wait out a usage limit?** | see Runs | yes, for as long as it takes, and it says until when |
| **Are its prompts off?** | said by a mode in the role's settings | also when the role's settings say nothing; see below |
| **Does it make titles?** | yes | yes, in its first turn |
| **Does its agent still run?** | a file for each process | see "How a leftover agent is known" |
| **Which of the project's files make it run something?** | `.mcp.json`, `.claude/` | `opencode.json`, `opencode.jsonc`, `.opencode/` |

The adapter answers from its program's own words and records wherever there are any. A version of the program that the adapter was not tried with is used, and
the start says so `[inferred]`.

## What a program cannot carry
A role is written once, and not every program can take all of it. The start names each item that its program is not given, and why. The same list stands in
`ctxloom role show` and in the run's record, beside what was left out by choice; it is one list with one form for every program. What is missing refuses no start `[inferred]`.

### What opencode does not carry
| Of a role | opencode |
|---|---|
| Fragments, commands, servers, model | all, with the exceptions below |
| A server whose value from the environment holds a quote, a backslash or a line break | not given: opencode puts the value into its file as raw text, and the file would break |
| Skills | those whose name is 1 to 64 small letters, digits and single hyphens, and whose description has 1 to 1024 characters; the others not |
| Hooks before and after a tool or a shell command, after an edit, at the start of a conversation, at the start and end of a turn | through ctxloom's plugin |
| Hooks at the end of a conversation, at an ask, after a group of tools, at a shown message, before and after a compaction | not given |
| Effort | by ACP's session option, when the model has that effort |

## opencode as a child
The runner starts `opencode acp` in the child's folder, with a home of its own, and speaks ACP with it over its input and output. The home holds its configuration and its
database, so a worker's conversations are its own and stay as long as the worker.

- **Messages.** A wake waits in the runner until the turn has ended. A second prompt during a turn joins it: opencode saves it at once and takes it
  at its next step, also when the turn was about to end. That is a steer. There is no way to end a turn at its next point, so an urgent message becomes a steer, and the
  sender is told. `session/cancel` cuts the turn.
- **What it has presented.** opencode saves a message before the model is asked. A new runner loads the conversation, reads the replay, and looks for the id
  in it.
- **Guidance.** opencode reads its instruction files anew at every step of the model. The adapter gives a changed fragment by writing the file, and it is
  presented with the next step `[inferred]`. Nothing has to be given again after a compaction or a clear.
- **A clear** is a new session of the same program. ctxloom starts the program anew all the same, as for every child (Runs).
- **An ask** comes as ACP's permission request. The runner passes it on, and answers with one of the options that opencode offers: once, always, reject.
  A plain rejection ends opencode's turn. The decline of an ask that nobody answered has to leave the agent at work and tell it so (RUN-ASK-002). opencode's
  own interface for its plugins takes a rejection with a text, and the turn then goes on; the plugin uses that for a decline and for a "no" `[inferred]`.
- **A usage limit.** opencode waits and tries again by itself, without an end. ACP does not tell of it. opencode's own stream of events does, with the time of the next
  try; ctxloom's plugin passes that on.
- **Children.** opencode's own way of starting helpers is switched off `[inferred]`, so that every child is ctxloom's and stands in the lists.
- **Its end.** The program ends when its input is closed.

## opencode at a terminal
The person sees opencode's own screen. What the runner does by ACP for a child, the plugin does here, inside the program: a prompt, a steer, a cut, the
conversation's messages. The program asks its person on its own screen, and ctxloom is not asked.

ctxloom's plugin is one file for both. It carries the hooks, tells the events that the runner needs, and does what ACP cannot. It holds no rule and keeps
nothing. **It calls the runner, never the other way round** `[inferred]`: by the agent's one opening and with the key of its run, and it keeps that call open to be
told of a message. So the runner needs neither an address nor a password of the program, and nothing changes when the program is in a container, into which nobody
can call.

## When its prompts are off
Claude Code asks unless it is told not to. opencode allows nearly everything unless it is told to ask. A role for opencode that says nothing about
permissions therefore gives an agent that never asks. ISO-PROMPTS goes by what the agent **will do**: the adapter reads the role's permissions as its
program would, and an agent that would run any shell command or change any file unasked counts as one with its prompts off `[inferred]`.

## Which rules opencode keeps, and how
Every rule of Runs and Workers that is not named here does not touch the program, and holds as it stands.

| Rule | Child | At a terminal | Why |
|---|---|---|---|
| A message arrives once, also around a crash (RUN-FEED-001) | holds | holds | its record can be asked; from which moment is to be tried |
| The four ways of delivery (RUN-FEED-010, -005) | holds, urgent becomes a steer | the same | it cannot end a turn at its next point |
| Guidance after a clear or a compaction (RUN-FEED-006, -009) | holds, nothing to do | the same | read from its file at every step |
| Changed guidance (RUN-FEED-011) | holds in another way | the same | the file is written anew |
| A stop (RUN-STOP-001), a closed terminal (RUN-LIFE-004), never two agents (RUN-LIFE-005) | holds | holds | process number and start time |
| Going on with a cut turn (WORKER-LOST) | **not known** | does not apply | it does not go on by itself; open question 3 |
| A usage limit (RUN-LIMIT-001, -004, -002) | holds: it waits by itself | holds | a one-off request has to be ended by the runner, since the program would wait on |
| An ask waits, is answered, is declined (RUN-ASK-001, -002, -005) | holds, the decline by the plugin | does not apply | a plain rejection ends its turn |
| "Always" and "for this session" (RUN-ASK-006) | holds; "always" lasts as long as the program runs, and "for this session" is not offered | does not apply | the program offers once, always, reject |
| It asks on its own screen (RUN-ASK-007) | does not apply | holds | |
| It can be followed (RUN-WATCH-001) | holds, piece by piece | holds, piece by piece | ACP and the plugin tell each piece |
| Prompts off (ISO-PROMPTS) | holds, read as the program reads it | the same | it allows by default |
| What a role gives (LIB-PROFILE-001, LIB-ROLE-001, LIB-BLOCK-001) | holds with a loss that is said | the same | see "What opencode does not carry" |
| A title (WORKER-TITLE) | holds; the program's own | the same | its `title` agent makes one |

## A project that is not trusted
A program reads files of the project by itself, past ctxloom, and some of them run something: a server, a plugin, a hook. "A cloned project runs nothing" is
true only if the program is kept from them. opencode has a switch that leaves out the project's configuration, `OPENCODE_DISABLE_PROJECT_CONFIG`; it leaves
out the project's instruction file too, which the adapter then names to it by its path, because text loads without trust. In a trusted project the program reads the
project's files as it always does.

## How a leftover agent is known
opencode keeps no file for a running process. A child ends by itself once its runner is gone, since its input is then closed. For what does not, the
runner has the process's number and its start time from the moment it started it, and records both; the next runner compares them with the system `[inferred]`.

## Relies on
- **Library** for the items, **Runs** for when each question is asked, **Isolation** for where the program runs and what it may see.
- **Settings and trust** for whether the project is trusted.
- The program: its documented options first, then its source. What is neither is tried, and written into the list below until then.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| What an adapter answers when it cannot say whether its program has presented a text | Deliver, as the common default; an adapter that can look into its program's record overrides it | Each adapter decides; "unknown" as a third answer | One rule for all, and a new adapter is right from its first day. Accepted: a text can come twice, under the same id |
| In which order opencode is built | Children first, then the person's terminal with the plugin | Both together | Children need no screen |
| With what models opencode is tried | Local ones | A paid provider's login | They are slow and cost nothing |
| How the runner speaks to opencode as a child | ACP `[inferred: as today]` | Its local server for everything; a program for each turn | The high-level design prefers ACP. Accepted: a declined ask and a usage limit need the plugin beside it |
| How the runner speaks to opencode at a terminal | The plugin calls the runner and stays connected `[inferred]` | The runner calls the program's local server, whose address the plugin tells it, as today | One road for the host and for a container, which has one opening, outwards. Accepted: a plugin that is not loaded cannot be told anything |
| What happens to an item that the program cannot carry | It is named, with the reason, wherever the role's items are shown | Left out in silence | Nothing fails silently |
| How the project's own files are kept from the program in a project that is not trusted | By the program's own switch `[inferred]` | Refusing every start there; leaving them, as today | A person can look at a cloned project with an agent, and nothing of it runs. Accepted: a program without such a switch has to be refused there |

## Open Questions & Future Decisions
1. When does a role for opencode count as having its prompts off? Proposed: when a shell command or an edit that no entry names would run without asking.
2. May a start go on when a **hook that can forbid something** is among what the program cannot carry? Proposed: yes, and it is named, like the rest; guidance asks,
   hooks enforce to some degree, and the wall is the container.
3. How does an opencode child go on with a turn that was cut? It does not by itself. Candidate: a prompt without content, on which it takes up the conversation as it stands; ctxloom
   would add no word. If that fails, the adapter needs a short text of ctxloom's, which Runs has decided against, or the child waits for its next message.
4. Is a project's own `opencode.json` or `.claude/settings.json` left out where the project is not trusted, as above? Proposed: yes, for every program.

To be tried with the real program and a local model, before it is built:
- From which moment a message is in the replayed conversation, when the program is killed at different moments. The same as the plugin sees it at a terminal.
- A prompt without content after a turn that was cut in a tool call, in the model's answer, and before the first word.
- Whether a changed `AGENTS.md` reaches a program that is running at its next step, and whether its commands, skills and servers do.
- A rejection with a text: that the turn goes on, and that other asks of the conversation stay open.
- A usage limit, by a stand-in provider that answers with the limit: that the event arrives at the plugin with the time.
- That the program ends when its runner is killed while a tool runs, and what becomes of the tool's own process.
- How soon the plugin is loaded, whether a message that comes before that waits, and that a call it holds open for hours does not disturb the program.
- That `OPENCODE_DISABLE_PROJECT_CONFIG` keeps out servers, plugins, commands and agents of the project, and that an instruction file named by its path is still
  read. For Claude Code, that a child can be started without the project's settings and servers.
