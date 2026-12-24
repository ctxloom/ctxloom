# High-Level Design: ctxloom

This page says what ctxloom should be, which may differ from what is built. `[proposed]` marks what no ruling or
feature says yet.

## Problem

A coding assistant is only as good as the context it is given. Left to chance, every engineer's assistant behaves
differently, and none knows the team's standards. Each engine wants its context in files of its own, so changing engine
means starting again. When guidance stops arriving, nothing says so.

It gets harder when one assistant hands work to others. Each needs its own part of the context, its own permissions and
its own place to work. Their messages must arrive, and somebody must see which of them is stuck. What was said and
decided is then scattered over each engine's private store, and goes when the engine does.

## Approach

ctxloom is one program for a person's machine. It does three things:

- **It keeps the context in a library.** Guidance, commands, skills, servers and hooks are written once, as files under
  version control, and shared between projects through git.
- **It delivers that context to an engine, in the engine's own form.** ctxloom starts the engine with exactly what its
  profile names. The project and the engine's own configuration are left as they were.
- **It runs the sessions.** An agent can start others, each with its own context, and exchange messages with them. One
  daemon records what happened, in every project, so it can be watched, resumed and looked up later.

The engine does the thinking. ctxloom decides what it is told, where it runs and what it may reach, and keeps the record.

## Target Users

- **A developer** who uses one or more coding assistants, in several projects at once.
- **A team lead** who writes the team's standards once, and wants them to reach every member's assistant.
- **An agent** that hands out work. It uses ctxloom through tools, where a person uses the command line.

## Goals

1. **Write it once, and every engine gets it**, each in its own form.
2. **What an agent was given can always be shown**: which items, which version, and what was left out and why.
3. **Leaving is easy.** Deleting `.ctxloom` and `~/.ctxloom` removes ctxloom. Only what a person asked it to write
   elsewhere stays.
4. **An agent is never told the same thing twice.** Each message or piece of context goes to it at most once, whatever
   crashes or restarts.
5. **A crash loses nothing recorded.** The next command brings the daemon back, and work goes on from the record.
6. **Nothing that comes from outside acts before the user agrees.** That covers a cloned project's settings and a changed
   dependency.
7. **Nothing fails silently.** What was dropped, refused or not delivered is said, with its reason and what to do.

## Non-Goals

- Being an engine, or a screen in place of an engine's own.
- Serving several people from one daemon, or running as a hosted service `[proposed]`.
- Making an agent obey. Guidance asks; only permissions, hooks and isolation enforce.
- Protecting the user from their own agents on their own machine. ctxloom guards against other users, the network and
  content from outside.
- Sessions that ctxloom did not start, for now: its hooks do nothing there.
- Exact order between sessions. A message that crosses a close may lose the race.

## Tenets

- **Small enough to hold in one head.** One person can know the whole design: this page and one short design per part.
- **Cover the uncommon, not the far-fetched.** What will happen in real use gets machinery. A freak chain of events is
  written down and left for a person to repair.
- **Lose a message rather than repeat it.** An agent acts on what it is told, and a repeat costs tokens and may do the
  work twice.
- **Refuse rather than weaken.** If the isolation, credential or trust that was asked for is missing, the run is refused.
- **The engine's own way first.** ctxloom uses what an engine offers before adding anything of its own.
- **angzarr's way before ours.** Delivery, order, retry, positions and timers are angzarr's. What it lacks is asked of it
  before it is built here.

## System Design

### The words

| Word | Meaning |
|---|---|
| **Engine** | The assistant program ctxloom drives, such as Claude Code or opencode. The set is fixed. |
| **Item** | One piece of content: a fragment, command, skill, MCP server or hook. |
| **Bundle** | A package of items. |
| **Profile** | A named choice of bundles and items. |
| **Agent** | An engine with its settings, its profiles, and where it runs. |
| **Library** | The bundles, profiles and agents a directory can use: the project's `.ctxloom` and the user's own. |
| **Loadout** | Exactly what one run was given, each item with its version. |
| **Project** | One body of work, whatever the number of clones and worktrees. Its id is committed with it. |
| **Session** | One conversation, with a name that never changes. It may have a parent and children. |
| **Run** | One life of the engine within a session. A resumed session has a new run. |
| **Runner** | The process beside the engine that starts it, speaks to it, and reads and writes files for it. |
| **Daemon** | The one process per user that keeps the record and decides. |

### How it fits together

```mermaid
flowchart LR
  person[Person] --> cli[Command line, watch screen]
  subgraph beside[Beside each engine]
    runner[Runner] <-->|the engine's own way| engine[Engine]
    engine --> tools[ctxloom's MCP server and hooks]
  end
  cli <-->|gRPC| daemon
  runner <-->|gRPC| daemon
  tools -->|gRPC| daemon
  daemon[Daemon: aggregates, policies, projectors, on angzarr] <--> store[(Event store)]
  cli <--> files[(Library files)]
  runner <--> files
```

The daemon is an application on **angzarr**, embedded. How aggregates, projectors, policies and reactors work, and how
messages travel between them, is in angzarr's high-level design and is not repeated here. Every other process is the
daemon's client.

### The parts

| Part | Responsible for | Not responsible for |
|---|---|---|
| **Library** | Items, bundles, profiles and agents; composing, editing and searching them; noticing changes to their files | Where they came from; writing them for an engine |
| **Dependencies** | Remotes, pins, pull and upgrade; showing what a change of pin would run | Whether a project is trusted |
| **Trust** | The user's word on a project's settings; credentials and secrets; what may reach an engine | What the operating system enforces |
| **Engines** | One adapter for each engine: writing a loadout in its form, starting it, speaking to it, reading its transcript | Deciding what it is told, or when |
| **Sessions** | Names, parents and children, messages between them, limits, closing | How an engine is run |
| **Runs** | One life of an engine: its launch, loadout, turns, permission asks and end; the runner | Who may talk to whom |
| **Isolation** | Worktrees and containers: what a run can see and reach | What it is told |
| **Daemon** | Starting, stopping and replacing itself; who may call it; what clients hold while it is away | Any business decision |
| **Watching** | Session lists, logs, transcripts, the watch screen, finding an old conversation | Changing anything, except to answer an ask |
| **Command line** | The verbs, their previews, output, errors and exit codes; init and doctor | Any rule another part owns |

## Key Design Decisions

### The library is files, and git is its history
The files are the truth. The event store records what changed, by content id, and never their contents. Keeping the
contents in events was the alternative; two copies could disagree, and secrets in files would be stored for good.
ctxloom commits only in the home library it created itself. In a project it changes files, and the user commits.

### A run is given its context at launch, and that is recorded first
The loadout is recorded before the engine starts, and goes into the engine's system prompt, where clearing the
conversation does not lose it. A later change to an item the run loaded is offered to the run once.

### Nothing is written into the project or the engine's configuration
Each session has a home of its own for the engine's files. Writing into the engine's shared configuration was the
alternative; it would change the assistant for those who do not use ctxloom, and leaving would mean repairs. A person can
ask for files in the project instead (materialize).

### An agent is told a thing once, and a rare loss is accepted
Before anything goes to an engine, the daemon records that it was given. A repeat is recognised and does nothing, and
rebuilding a read model never feeds an engine. If the machine dies between the record and the hand-over, that message is
lost. Recording afterwards was the alternative; after a crash the agent would do the same work twice. A cleared or fresh
conversation is given its context again, as a new delivery that is decided and recorded.

### One daemon, one record
One daemon per user owns the one event store, for all projects. The first command that needs it starts it, and it exits
when idle. It holds nothing in memory that matters: a new one reads the record and goes on.

### Whoever is beside the files does the file work
The runner reads and writes files for its session, and the command line for its user. The daemon may not see those files
at all, if the engine is in a container. It decides, and they report what they did.

### Every engine runs the same way
A terminal session, a child and a one-off request are all runs, with a runner beside the engine. The differences between
engines stay in their adapters. Separate paths for each were the alternative, and behaved differently.

### An open connection means alive
A runner holds a connection to the daemon while its engine lives. When it goes and does not return in time, the run is
ended and the reason recorded. Only an end that was reported or asked for counts as proven: nothing that destroys a
session's files acts on a guess.

### An ask waits for a person
What an engine may do is the engine's own permission system, written in the agent's settings and passed on unchanged.
When it asks, the ask goes to the user, in whichever terminal they are, and is denied if nobody answers in time. ctxloom
never answers it itself.

### Trust is given to what was shown
A cloned project's settings that reach beyond the project (which program runs, with which credentials) do nothing until
the user has seen them and agreed. If they change, the agreement no longer covers them `[proposed]`. The same holds for a
dependency: a new version is shown before its pin moves.

### Secrets are referred to, never copied
Files under version control name a secret; its value stays outside them. What must pass through the record is encrypted
with the project's own key. No secret is written to a log, a report, or anything an engine reads as context.

### Destroying history needs another build
The ordinary `ctxloom` cannot destroy recorded history: that code is not in it. `ctxloom-purge` can. A switch at run time
was the alternative; an agent could turn it on.

### Old records are lifted, not migrated
When a stored shape changes, a small converter reads the old one as the new one. A read model is instead thrown away and
rebuilt.

## Success Metrics

- The same profile gives each engine the same items, and any it cannot carry is named.
- Starting a session or a command takes no longer after a year of use than on the first day.
- A daemon killed at any instant is followed by one that goes on, with nothing told twice.
- Every moving part in the code traces to a rule, and every rule to these documents. One that does not is removed.
- The code gets much smaller `[proposed]`.

## References

- Rules and their scenarios: `crates/root/bin/ctxloom-acceptance/features/`. How they are written:
  [gherkin-rules.md](gherkin-rules.md).
- Names: [reviews/2026-11-06-vocabulary.md](reviews/2026-11-06-vocabulary.md).
- angzarr's high-level design, in its repository.
