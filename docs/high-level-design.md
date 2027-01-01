# High-Level Design: ctxloom

This page says what ctxloom should be, which may differ from what is built. `[inferred]` marks what the owner has not confirmed: it was
taken from today's code and documents, or is the writer's suggestion. The mark goes when the owner has confirmed or changed it. Everything
else is decided.

## Problem

A coding assistant is only as good as the context it is given. Left to chance, every engineer's assistant behaves
differently, and none knows the team's standards. Each agent wants its context in files of its own, so changing agent
means starting again. When guidance stops arriving, nothing says so.

It gets harder when one assistant hands work to others. Each needs its own part of the context, its own permissions and
its own place to work. Their messages must arrive, and somebody must see which of them is stuck. What was said and
decided is then scattered over each agent's private store, and goes when the agent does.

## Approach

ctxloom is one program for a person's machine. Running agents is its heart; the rest serves that.

1. **It runs agents.** One agent hands work to others, each with its own context, permissions and place to work. They
   exchange messages, and a person watches and answers. One daemon records what happened.
2. **It keeps the context in a library**, which is what makes those agents good. Guidance, commands, skills, servers and
   hooks are written once, as files, and shared between projects through version control.
3. **It delivers that context to any agent in the agent's own form.** This is wanted, and may wait when it holds up the
   first two.

When two of these pull apart, the earlier one wins.

A person plans with the agents while present, seldom watching each step. Then the agents work alone for long stretches,
often overnight. Both must work, and so must watching an agent closely and answering it as it goes. That is the more
straightforward case. Working alone is the harder one and shapes the design: what keeps an agent safe may not depend on
somebody being there.

The agent does the thinking. ctxloom decides what it is told, where it runs and what it may reach, and keeps the record.

## Target Users

- **One developer who runs many agents**, in several projects at once. This version is built for them, and where goals
  conflict, theirs win.
- **An agent** that hands out work. It uses ctxloom through tools, where a person uses the command line.
- **A team**, later. Sharing content by version control, with pinned versions, stays as it is; nothing new is designed for teams yet.

## Goals

1. **Write it once, and every agent gets it**, each in its own form.
2. **What an agent was given can always be shown**: which items, which version, and what was left out and why. The text
   itself can be shown as long as version control or the file still has that version.
3. **Leaving is easy.** Deleting `.ctxloom` and `~/.ctxloom` removes ctxloom, with the checkouts its agents worked in.
   Only what a person asked it to write elsewhere, and the branches of those checkouts, stay.
4. **An agent is told each thing, and told it once.** After a crash ctxloom asks the program's adapter what the agent's own
   conversation holds, and gives only what is not in it. A child whose turn was cut off goes on with it by itself. Only where the adapter
   cannot say is a text given again, under the same id, by which the repeat can be known.
5. **A crash loses nothing recorded.** The daemon is started again by its supervisor or, after the computer was restarted, by the
   next command, and work goes on from the record.
6. **A cloned project cannot take over.** It runs nothing until the user agrees, and a dependency changes version only
   after the user has seen what the new one would run.
7. **A container protects the user from their own agent.** That is what containers are for. An agent that runs in one
   reaches only what it was given, even with its permission prompts turned off.
   An agent whose prompts are off runs in one; started anywhere else, it is refused. Until containers are
   built into the new version, a setting that is off by default can allow it.
   In the long run nearly every agent runs in one, orchestrators too, and an agent that runs directly on the machine is the rare exception.
   A role therefore says where its agent runs; one that does not say it is refused.
8. **Nothing fails silently.** What was dropped, refused or not delivered is said, with its reason and what to do.

## Non-Goals

- Being an agent, or a screen in place of an agent's own.
- Serving several people from one daemon, or running as a hosted service.
- Protecting the user from an agent that runs directly on their machine. There it runs as them and can do what they can;
  a checkout of its own, or its worker's own home, is a place to work, not a wall.
- Judging the words a cloned project brings. Its guidance loads without trust, and bad advice in it is met by permissions
  and isolation.
- Agents that ctxloom did not start, for now: its hooks do nothing there.
- Exact order between workers. A message that crosses a close may lose the race.

## Tenets

- **Guidance asks; hooks and containers enforce, to some degree.** What must hold does not rest on guidance alone.
- **Small enough to hold in one head.** One person can know the whole design: this page and one short design per part.
- **Cover the uncommon, not the far-fetched.** What will happen in real use gets machinery. A freak chain of events is
  written down and left for a person to repair.
- **When it cannot be known whether a text arrived, deliver it.** So does angzarr. A repeat carries the same id and can be known by it; a message
  that is missing cannot.
- **Refuse rather than weaken.** Isolation or trust that was asked for and is missing refuses the run. So does a hook whose failure forbids the act (`on_failure: deny`) and that the
  agent's program cannot carry, unless the user's own settings allow it for that role. A missing login
  refuses a child, which nobody could help, and every start in a container; a person's own worker on the machine starts and says so.
- **The agent's own way first.** ctxloom uses what an agent offers before adding anything of its own.
- **ctxloom does not replace what the models and their programs do.** It gives no summary of a session and feeds no task again after a
  compaction. That is for the program's own tooling.
- **angzarr's way before ours.** Delivery, order, retry, positions and alarms are angzarr's; ctxloom hands it a clock.
  What it lacks is asked of it before it is built here.

## System Design

### The words

| Word | Meaning |
|---|---|
| **Agent** | The assistant program ctxloom drives, such as Claude Code or opencode, and that program at work, as a worker's agent. |
| **Item** | One piece of content: a fragment, command, skill, MCP server or hook. |
| **Bundle** | A package of items. |
| **Profile** | A named choice of bundles and items: what an agent is told, and nothing else. |
| **Role** | A named, reusable setup: an agent with its settings, its profiles, and where it runs. Written once in a file, used many times. |
| **Library** | The bundles, profiles and roles that a directory can use: in a project those of its `.ctxloom`, elsewhere the user's own. Roles are read from both. |
| **Loadout** | Exactly what one run was given, each item with its version. |
| **Project** | One body of work, whatever the number of clones and worktrees. Its id is committed with it. |
| **Worker** | One use of a role, with a name of its own, kept until it is closed, through crashes and clears: its name, which ctxloom makes up, the messages that it is still owed, who spawned it and its children, its worktree. It has one live session at a time, for now: a rule that its aggregate holds in one place, with nothing stored counting on it (Workers). The program that does its work is its agent; the process beside that agent is the runner. Today's ctxloom says "session" for what is a worker here. |
| **Session** | One conversation with an agent, through crashes and resumes. A clear ends it and begins the worker's next one, empty, with the current guidance. A one-off request has one without a worker. The programs and ACP use the word in the same sense. |
| **Run** | One life of the agent within a session. A session that is resumed has a new run. |
| **Runner** | The process that starts one worker's agent, speaks to it, and reads and writes files for it. It decides for its run and keeps that run's record. |
| **Daemon** | The one process per user that keeps the record of everything but the runs: workers with their messages and families, sessions, and what changed in the library. |
| **Spawning, spawned** | The relation between two workers, whatever their roles: the spawning worker started the spawned one, its child, which reports to it. The spawning agent is itself the agent of a worker and is addressed by that worker, so the bond outlasts a clear, a crash and a new run. *Orchestrator* is a role, a way of working with children; no rule, field or message about this relation names it. |
| **Companion** | Another program on the machine that the user registered, and that brings content of its own. Which roles get it is said in the user's own settings of this machine, never in a shared file. |

### Where one word ends and the next begins

Each fact has one home. The home is the thing whose end is also the end of the fact.

| | Answers | Holds | Does not hold | Lasts until |
|---|---|---|---|---|
| **Profile** | What is the agent told? | A choice of bundles, items and other profiles | Program, model, permissions, a name to write to | It is edited in the library |
| **Role** | What is a worker started with? | Program, model, effort, permissions, profiles, tools, and whether it runs on the host or in a container | Anything about one particular worker | It is edited in the library |
| **Worker** | Which one, where, and what is it still owed? | Its name, every message to it until a turn has answered it, who spawned it and its children, its worktree, which role it is a use of and what it was opened with, and why it rests | What the agent is told or remembers | It is closed |
| **Session** | What does the agent remember? | The program's own id for the conversation, when its agent is started again, its title; and, in the program, the conversation itself and any yes given "for this session" | The name, any message, what the agent did in its turns | A clear, or the close of its worker |
| **Run** | What is alive now? | The place it set up, the agent's input and output, the process, the loadout it was given, a working copy of the messages it was passed, its turns and asks, how it ended | Anything needed after its end, except as record | The program ends, or its session does |

**Each of the last three is a domain of its own**, an aggregate with its own events, because each ends at another moment:

| Domain | Program | One stream for each | Decides | Reactors on it |
|---|---|---|---|---|
| `worker` | daemon | worker | who may write to it and ask what of it; what is owed to its agent; whether it has finished; whether it may work at all: stopped, given up, refused, a damaged store, the person's yes; what it was opened with; its family and closing | **`worker-files`**: makes and removes its worktree, moves a damaged store aside, writes an agreed change |
| `session` | daemon | session | starting, starting again after a crash or a limit, giving up; its title | **`start-maker`**: puts a start together from the files. **`runner-processes`**: starts the runner's process, and ends one that hangs. **`titles`**: asks a model for a title, if the program makes none |
| `run` | runner | life of the agent | turns, what the agent is given and when, asks, its end | **`agent-driver`**: holds the agent; looks up what the conversation holds, starts the program, gives it messages, ends it |
| `library-changes` | daemon | library | whether a change is new, and who made it | none |

These five are all. How big one is follows from who holds the thing outside, and from what may wait for what.

A policy or a reactor follows one domain. What one domain wants of another a policy sends as a command or a fact. Each reactor does something outside that neither a policy nor an aggregate can do, and its defence is written in its part's design. `session` in one
aggregate with `worker` is how it was built first, without having been decided: the worker's stream then holds every start of its whole life.

**What crosses from one domain to another is always an event there, a policy, and a command or a fact here.** No domain reads another's stream.

| From | To | What the policy carries | Over |
|---|---|---|---|
| worker | session | open, start, stop, clear, end, end as finished | inside the daemon |
| worker | run | its messages; it alone holds them | gRPC |
| session | worker | that a run is there and what it was set up with, start refused, given up, a damaged store, ended | inside the daemon |
| session | run | begin, stop, clear, finished | gRPC |
| run | session | started, ended; the title, the first words and the model that a person chose | gRPC |
| run | worker | which messages are done with; a message that its agent sends; that its agent thinks it has finished | gRPC |
| worker | another worker | open, message, stop, clear, close, agree that it has finished; and back: news of it, closed | inside the daemon |

Every command, fact and event, with what it carries and which one it becomes elsewhere, stands in the design of its domain: [`worker`](intent/workers/workers-design.md), [`session`](intent/sessions/sessions-design.md), [`run`](intent/runs/runs-design.md), [`library-changes`](intent/library/library-design.md). A crossing is written down once, with the domain that sends.

**An event says what is new, and time does the rest.** What is true now is the fold of all events of a stream: an aggregate folds them into what it decides from, a projection into what it shows. So for each field of an event one question is asked: *who could not know this otherwise?*

1. **What changed** is in it, and nothing that the fold of its own stream holds already: no count of tries, no role again, no state as a whole.
2. **What a policy or a reactor needs to act** is in it too, because it sees this one event and no fold. Such a field is there for a named reader, and the design says so ("for the policy").
3. **The stream, the order and the time of recording** come with every event and are not written into it. A time of its own stands only where something is told later than it happened.
4. **A stream that begins** is told once, in its first event, what it needs for its whole life. So the first events are large and the later ones small.
5. **A judgement is recorded, not worked out again** in the fold (why a run ended, which messages are done with), so that a later version of ctxloom does not see the past differently.

The launch is the one event that is large each time: it opens a run, which can know nothing from before.

**What the person has to decide is a projection too.** The inbox is one projector over several domains; the application reads it and sends the answer as a fact to the domain that needs it (Asks).

**There is no process manager.** angzarr has no kind of its own for one: what joins several streams is an aggregate that is told by policies, records how far the whole has got, and is followed by a policy that sends what comes next. Two of ours do that beside their own work: a session joins the start (wanted, put together,
started), and a worker that closes joins the closing of its children. A policy that remembered something between two events would be a second record that a crash loses.

**How an agent gets its context:** the session wants a start; a reactor reads the role, its profiles and their items, judges them and puts the text together; the session records it as ready, *with everything the start needs, the text included*; a policy turns that event into the run's first command; the run records it, and a reactor starts
the agent with it. The runner puts nothing together for a start. It adds one thing that no event may hold: the entries of servers, which can hold secrets and which it reads from the files. Companions are asked by the same reactor, since what they bring is composed like all other items (Library). The text named by an id and kept in a file was the alternative: smaller events, but content that travels
beside the record, files to be cleaned up, and an event that is worth nothing without its file. Accepted: about 65 KB for each start of a large role.

A worker is one use of a role: three developers at work are one role and three workers. The role is edited; the worker is written to, stopped,
resumed and closed. A worker has the same role for its whole life; another role needs another worker. A command takes one kind of name, never both:
`ctxloom run developer` starts a worker, and `ctxloom worker stop copper-moth` ends its agent. A one-off request makes no worker and belongs to none: a role runs once, in a session of its own. Without a role it runs the role `default`, and if there is none it is refused and the roles are listed. A role and a profile are definitions: they can be used many times and know nothing of who uses them. A worker, a session and a run
are particular: there is one of each at a time, one inside the other, and each keeps its record after its end. A definition that is
edited changes no run by itself; the run's loadout says what it was really given.

### How it fits together

```mermaid
flowchart LR
  person[Person] --> cli[Command line, watch screen]
  subgraph beside[Beside each agent]
    runner[Runner] <-->|the agent's own way| agent[Agent]
    agent -->|hooks, asks for a permission, ctxloom's tools: gRPC| runner
  end
  cli <-->|gRPC| daemon
  runner <-->|commands, facts, queries, the run's events: one gRPC connection, opened by the runner| daemon
  daemon[Daemon: aggregates, policies, projectors, on angzarr] <--> store[(Event store)]
  cli <--> files[(Library files)]
  runner <--> files
  runner <--> runstore[(The run's store)]
```

The daemon is an application on **angzarr**, embedded, and ctxloom always runs that way: never as angzarr's distributed form. How aggregates, projectors, policies and reactors work, and how
messages travel between them, is in angzarr's high-level design and is not repeated here. The runner is a small angzarr
application of its own. Every other process is the daemon's client. An agent calls only its runner: with its
hooks, its asks for a permission, and the tools with which it starts children and sends messages. A message, and that the agent thinks it has finished, the runner records and sends on; the call of any other tool it passes to
the daemon at once. It says whose agent is calling, so a container has one opening, and an agent cannot pose as another worker's.

### The parts

A part makes decisions that no other part makes. It need not be an aggregate. The order is the order of design. What is designed and not
built is built in another order (the owner, 30 December): the person's own worker at the terminal, the old core out, children on the machine; then containers: a one-off request, children, the person's own worker (Isolation). Then ctxloom-next is installed. opencode and the VS Code extension come later.

| Part | Decides | Leaves to others |
|---|---|---|
| **Runs** | One life of an agent, in its runner: its turns and asks, what it is fed and when, stopping, the run's store | Whether it may start; what happens when its runner is gone |
| **Asks** | What needs the person: what lies in the inbox, what an entry shows and is called, who may answer | Whether the matter is still open, and acting on the answer: that is for the domain that raised it |
| **Workers** | Names, spawning and spawned workers, who may write to a worker and ask what of it, whether it may work at all, its worktree, the messages that are owed, the timer on a child's answer, whether a child has finished, closing; the history and the lists | When its agent is started, and how it is fed |
| **Sessions** | One session through crashes: whether a launch may go ahead, what it is launched with, starting again and giving up, ending a run whose runner is gone, its title | Its messages; how an agent is fed |
| **Isolation** | Containers and what they let through; worktrees; where an agent with prompts off may run; keeping the stores out of reach | What the agent is told |
| **Agents** | What each program's adapter must do: write a loadout in its form, start it, speak to it, tell whether it still runs, read its transcript, and say what it cannot carry | What the agent is told, or when |
| **Settings and trust** | Where each setting lives and which one wins; roles; a project's identity; what is held back until the user agrees | The content the settings point to |
| **Library** | Items, bundles and profiles; composing, editing, searching; distilled forms; noticing changed files | Where they came from |
| **Dependencies** | Remotes, pins, pull and upgrade, companions; showing what a change of pin would run | Whether a project is trusted |
| **Daemon** | Starting, stopping and replacing itself; who may call it | Any business decision |
| **User interfaces** | How a person or an agent sees and asks: the command line and its watch screen, the opencode plugin, the VS Code extension, the tools an agent calls | Every rule another part owns |

Every user interface talks to the daemon, the VS Code extension by way of the command line and what an agent's program holds by way of its runner, and may start a runner. What binds all parts (lifting old records, destroying history) stays on this page.

## Key Design Decisions

### The library is files, and version control is its history
The files are the truth, under version control or not; version control, today git, is what keeps their older versions. Of a change to the library the event store records what changed, by content id, and never the contents. A start is another matter: its event holds the text that the agent is given. Keeping the
contents in events was the alternative; two copies could disagree, and secrets in files would be stored for good.
ctxloom commits only in the home library it created itself. In a project it changes files, and the user commits.

A child reads the library of the directory where its spawning worker was started, edits that are not committed included. The library in the child's own
worktree was the alternative; it lacks those edits, and a project whose version control ignores `.ctxloom` would have no roles for children. Accepted:
what a child changes in the `.ctxloom` of its worktree counts only after the merge.

### A run is given its context at launch, and that is recorded first
The loadout is recorded before the agent starts, and goes into the agent's system prompt, where a clear
does not lose it. All fragments of its profiles are given then; none is held back and offered. Each stands in a block that carries its
name, so that a person, another fragment or the agent can refer to it. When guidance changes while the agent runs, its runner reads the files at the next prompt, the run decides and records what is due, and the agent is told, once, what no longer holds and what replaces it; never what was said in the session.

### Nothing is written into the project or the agent's configuration
Each worker has a home of its own for the agent's files. Writing into the agent's shared configuration was the
alternative; it would change the assistant for those who do not use ctxloom, and leaving would mean repairs. A person can
ask for files in the project instead (materialize). The home does not get in the way of the program's own plugins: those that the person has set up for herself
are there for every worker, and managing them stays the program's matter.

### Whatever goes into an agent goes one way: intent, act, confirm, close
A message goes to it in the order that angzarr has for every act (guidance that changes is recorded first too, and is the answer to a hook of the program's): the intent is recorded, the
program's adapter hands the text over, the adapter confirms that the program has presented it, and the intent is closed. A repeated call is recognised
and does nothing, and rebuilding a read model never feeds an agent. The reactor that holds the agent keeps nothing in memory but its handles on the process. If the runner is killed on the way, the next one asks the adapter before
it gives anything. What the agent's own conversation holds is not given again; everything else is. An adapter that cannot say answers "deliver", and that is the answer of every
adapter that does not look for itself. The adapter also has the agent go on with a turn that was cut; ctxloom writes no text for it.
Recording afterwards was one alternative; after a crash the agent would do the same work twice, though its program could have said so. Another was to
take what is not known for lost and leave it to the person in the inbox; the work then waits for them. Accepted: where the program cannot say, an agent can be told a thing
twice, and knows it by the id. A turn that was cut on purpose, by a stop or a closed terminal, is not repeated.

### One daemon, one record
One daemon per user owns the event store for all projects. Only the runs are recorded elsewhere, by their runners. The first command that needs it starts it, and it runs
until it is stopped or the computer shuts down. The daemon is event sourced: whatever it
must still do is in its events, and a new one resumes from them. angzarr
offers an event again only at its stream's next event, or when it is asked to. What is meant for a runner that is away waits in the daemon, and goes on when the runner connects. Runners connect again after
the daemon restarts, so that is covered too. At its start it looks only at the runs that its sessions show
as running, ending or not settled, to see whether their runners still exist.

### A run is decided and recorded by its runner
The runner keeps its run in a store of its own: one file for each run, so a worker that was resumed or cleared has one for each of its runs, and a one-off request has one too. It is open in one process at a time. The run is an
aggregate of the runner's; session and worker are the daemon's. Each side owns its events; neither reads the other's store. The daemon's projectors follow the run's events, which the runner delivers to them; nothing in the daemon decides on them.
**A policy on each side carries what the other needs.** In the daemon they follow the session and the worker and send the run what is wanted of it (the session: begin, stop, end; the worker: its messages); one in the runner follows the run
and sends the session and the worker a fact for what each decides something by, and the worker a command when its agent writes to somebody. A policy sees the event alone: it chooses which events matter and where they go, and decides nothing, so an event that is meant for a runner names its run.

```mermaid
flowchart LR
  subgraph D[Daemon: one angzarr program]
    W[Worker, aggregate] <-->|policies| S[Session, aggregate]
    S -->|its events| DP[Policies: session to run, worker to run]
    W -->|its events| DP
    S --- DS[(the daemon's store)]
    W --- DS
    J[Projectors: worker-list, transcript, inbox]
  end
  subgraph R[Runner: an angzarr program of its own, one for each worker]
    A[Run, aggregate] -->|its events| RP[Policy: run to daemon]
    A --- RS[(its store)]
  end
  DP ==>|command, fact: gRPC| A
  RP ==>|fact: gRPC| S
  RP ==>|fact; command, for a message: gRPC| W
  A -.->|its events, to be shown| J
```

Daemon and runner are two programs on purpose: a daemon that stops, crashes or is replaced touches no agent. **What one wants of the other crosses as a command, a fact or a query, over one gRPC connection that the runner opened; and over the same one the runner delivers its run's events to the daemon's projectors `[inferred]`, to be shown and nothing else**; the daemon looks for no runner. Otherwise an event stays in the program that recorded it: angzarr hands it to
the policies there directly, without a bus and without a read over the network.

While one side is away, what is meant for it waits in the other's store, for as long as it takes, and nothing is given up: the agent works on and what it did is recorded, but nothing new reaches it. Two things do not wait, because somebody waits for the answer: a tool of the agent's other than a message or the claim that it has finished is refused while the daemon is away, and the person's answer to a permission ask is not kept when the runner cannot be reached.

**Whatever changes or reports something between daemon and runner is angzarr's: a command, a fact or an event.** A query reads and changes nothing. Calls of ctxloom's own are for the edges, where a person or an agent speaks. One exception between the two: the text of a turn while it is written, which is passed on for whoever watches and never recorded; the finished turn is in the run's record.

Commands over NATS were the design until 29 December 2026: they want an answer, and angzarr's distributed form sends them over gRPC. Letting the events themselves cross over JetStream, angzarr's event bus, with the policy on the receiving side, was the other way: each side would then know the other's events,
each runner would need a stream of its own on the bus, and the bus forgets what waits too long. Accepted: ctxloom does not use the event bus of angzarr's distributed form. It is the road for a further program that is to follow another's events, should one come.
The runner listens only for its own agent: its hooks, its asks for a permission, and its use of ctxloom's tools. The daemon's transcript shows
each finished turn, from the run's events, and watching a run live shows what the runner sends over its own connection to the daemon, from a given place on `[inferred]`. If a runner dies with something undelivered, a
runner that settles its run delivers it, started for that alone (Sessions). Keeping runs in the daemon was the alternative; the runner then had to be fed from another
process's store.

The person's answer to a permission ask goes straight to the run, which records it with who gave it.

### A run's store is out of the agent's reach
The runner is in the same space as the daemon and outside the agent's container. It launches the agent into the container,
and the store is never mounted there. That space is the person's machine, also when the agent is an orchestrator in a container. The agent's hooks call the
runner back, over a gRPC service of ctxloom's own that the runner opens for them: on a port for an agent on the machine, at a socket file mounted into the container for one that
is inside. The runner decides what a call means and records it; angzarr is not open to the container.

Without a container the agent runs as the user, so ctxloom keeps the agent's file tools away from the store, and any
other command that would reach it is asked about like every command. That is a guard and not a wall, which is why an agent
with its prompts off is refused outside a container. Hiding the store with the operating system's sandbox, or running
ctxloom as a user of its own, were the alternatives; the first is separate work on every system, the second needs an
administrator and gets in the way of working on the user's files.

### Whoever is beside the files does the file work
The runner reads and writes files for its worker, and the command line for its user. The daemon may not see those files
at all, if the agent is in a container. What a person
does by command changes the files at once and is then reported, like an edit by hand.

### Every agent runs the same way
A worker at a terminal, a child and a one-off request are all runs, with a runner beside the agent. The differences between
agents stay in their adapters. Separate paths for each were the alternative, and behaved differently.

### A runner is alive while its process is
A runner is lost when
its process is gone, not when it is only silent; then the run is ended and the reason recorded. Only an end that was reported or asked for counts as proven: nothing that destroys a
worker's files acts on a guess.

### A container is the wall
An agent in a container has a fresh home, a worktree of the project that it works on, and the directories and ports of the machine that the user's own settings add;
nothing else of the machine, not ctxloom's record or keys either. Any directory may be added by the user, the whole home too, and the start then warns, naming what it opens. The one exception is a flag for developing ctxloom itself, off unless the person gives it at that start. A companion that keeps data outside the project says itself, at each start,
which directories and variables it needs inside; the user's own registering is the yes, each start lists what was mounted, and ctxloom's own directory is refused. One that only a trusted project registers
gets no directory, and one that the user has left out for a role is not in that role's container. If the container cannot be had, the run is refused, and the reason is named. The wall also holds
for ctxloom's own part: a child of a contained agent is in a container too, unless the person agrees to that child (it may reach another project that the user trusts), and the project's `.ctxloom` is mounted read-only,
so it cannot leave a hook, server or setting there for a later worker outside to run. An edit there is refused, and the
refusal says what to do: ask the spawning worker for the change, which asks the person before making it. Letting the agent
write there and asking the user afterwards was the alternative; it needs tracking, and the mount needs none. Relying on the agent's permission
prompts was another; people turn those off, because nobody can work while approving every step.

The wall has gates. The agent can change its project, use the internet and the agent login it was given, and send
messages to its spawning worker, its children and whoever wrote to it first. What it leaves in the project is the user's to look at before running it.
Every agent in a container, orchestrators and the person's own workers too, works in a worktree of its own, on a branch of its own from the last commit, a child's
from the commit its spawning worker is on. A spawning worker merges its children's branches there, and the person takes the result. The worktree is what the agent is there for, so it may do nearly
anything to it. It sees that worktree and can read the project's version control, not the directory that the user works in, where there may be secrets that were never
committed. It commits into a repository of its own, which borrows the project's history; the project's version control is read-only as a whole. ctxloom brings its work in, checked by git in a place apart: at the end of a
turn, before a message of its leaves, before a child of its starts, and at its end or after a crash. What does not pass stays outside the project and is named. Sharing the project's version control was the
alternative; then git outside reads what an agent may have planted there, which git itself advises against. Accepted: commits are in the project only when they are brought in; the person's open
editor shows no change until the merge, and unsaved work in it is not in the worktree; tidying up the project with `git gc --prune=now` can take what an agent still uses.

A one-off request in a container has such a worktree too. It goes at the end, with its branch, if nothing changed in it and nothing was committed; else both stay, and the command names them. A worker's
conversation and memory stay from run to run, and the rest of the home goes.

The login is a token made for this purpose. The program's own login file stays outside: it holds more, and a copy that cannot be renewed ends a
long run. The person chooses for each role which token goes in: that of their plan, which is the default, or an API key. Accepted: one step to set up, and the agent can read the
token and send it away, until the person withdraws it.

**The way out is a proxy.** Agent and proxy share a closed network made for that run, and only the proxy leads out. It lets the agent reach the internet, or only the sites that the user's
own settings list for a project or a role; never the machine, and never a private network. If the proxy fails, nothing is reached; it is started again, until 3 starts in a row have failed, and how the agent gets on meanwhile is its own affair. What stays of
the connections is the proxy's own log, as it writes it. The proxy is a ready one, smokescreen, and which one is used is a setting of the user's own. Podman and docker hold the same wall, without administrator's
rights. That it holds is shown by ctxloom's own tests; a start checks only that what it needs is there. iron-proxy, which keeps the login outside, was the alternative and stays a possible second proxy; it has to open the encrypted traffic.
A proxy of ctxloom's family is wanted later, a program of its own with rules like a firewall's and a part for each agent's program that keeps the login outside. It is planned only, and nothing of it is decided.
Accepted: programs that know no proxy have no network inside, an agent can send what it can read to any site that is open, and a company's network with public addresses looks
like such a site unless the user names it.

The same holds for the project's other files that make a program run something: the assistants' settings and version control's own
configuration and hooks are read-only too, and a change is asked for in the same way. Instruction files such as `CLAUDE.md` stay writable; they are text, and show in the diff. So do the files of hook managers such as lefthook,
husky and pre-commit: not protected, which is accepted and documented. ctxloom's own calls of version control run no hook, file watcher or filter that a
project brings; what the person runs in a repository that an agent made is an accepted cost, also documented.

An agent on the host cannot be contained: a child started there reads the settings in its directory as they stand, and the ask for it says so. The person's yes
holds for that worker until somebody stops it, and a stop needs a new one. A project without version control or without a commit allows no worktree, so a
start in a container is refused there, naming the commands that make a repository and a first commit. ctxloom's own requests to a model run without tools, and a transcript is shown
without control signs.

### Which roles get a companion is the user's to say
A companion is input like any other bundle: one more source behind the same interface, with no path of its own. It belongs to one machine, and a project's
profiles and roles are shared. A trusted project's shared settings may register a companion, and a program that is missing is a warning. Only the user's own
settings of this machine say which roles get it, by role, and none is left out unless said; they can leave out a single item of it by the same mechanism as for
any bundle. Naming companions in profiles was the alternative; it was decided in the belief that profiles are local.

### The order of guidance is made in one place
One function sorts the chosen fragments, and it is handed to the place where their texts are put together, so that another can take its place in the
code. The order is by how a fragment was reached, then by name. No setting names it and there are no priorities `[inferred]`. An interface with
such a setting, and priorities, were the alternative. Accepted: whoever wants to compare two orders changes the code.

### ctxloom reports about itself with OpenTelemetry
What ctxloom measures and traces about its own work it sends as OpenTelemetry, together with what angzarr measures. A
program that ctxloom starts, such as the proxy, does not send for it. How is a design of its own, made after the containers `[inferred: when]`. Until then a record that could be
sent on uses OpenTelemetry's names where it has them.

### An ask waits for a person, and is declined if nobody answers
What an agent may do is the agent's own permission system, written in the role's settings and passed on unchanged. When it asks, the ask appears at once and the agent waits. If nobody answers in time, not counting the time in which the computer sleeps, the ask is
declined and closed; the agent is told that nobody answered, and goes on with something else. The record shows what was
declined. Keeping the ask open for a late answer was the alternative; ctxloom would have to remember answers and give them
again, which is the program's business. Waiting on was another; one ask at night would cost the whole night. Accepted: work
that needed the permission is not done until the agent asks again.

### After a usage limit, work goes on by itself
When a child reaches its provider's usage limit, the lists show until when, and its work goes on when the limit lifts. How differs from
program to program, and the adapter says so: one that waits and resumes by itself is left to it, and its run goes on; for another, the
run ends and a new one goes on, as after a crash. Without a time from the provider it tries again after growing waits. A worker that a person
types into is left to its program, which waits and goes on by itself. Waiting for the person was the alternative; one limit
at night would end the work of every agent on the account. So was a paused run: a second mechanism beside the one for
crashes. Accepted: what the agent left running in the background ends with its run.

### Unusual use is warned about, not stopped
Unusual spending, or very many children, is put in the person's inbox, and the work goes on. Accepted: a real runaway
continues until somebody looks. Limits that hold work back were the alternative; set wrongly, they cost the night too.

### A spawned worker that goes quiet is asked, and then its spawning worker is told
A message of the spawning worker to the spawned one makes the spawned worker owe an answer, until its agent sends the spawning worker anything or says that it has finished, or it is stopped, cleared or closed. ctxloom counts the agent's silence, not the time since the message: 30 minutes unless set otherwise, from its last sign of life, which is any output of the agent. A sign of life is recorded nowhere: the runner keeps the time in memory, and the daemon asks it when the alarm falls due. An agent that shows signs of life is never asked, without an upper limit; an agent that goes in circles is found only when somebody looks. After 30 minutes of silence with the turn over and a plain answer, that answer goes to the spawning worker whole, marked as the agent's last answer that it did not send itself, and no question is put. After 30 minutes of silence otherwise ctxloom asks the agent for its status on the spawning agent's behalf, and 30 minutes of silence later a second time; after 30 more the spawning worker gets one message: no answer, the state of the spawned worker (at work since, at rest, waiting for a yes, waiting for a limit until), and its last plain answer if there is one. Then it is quiet until the spawning worker writes again. While the spawning worker rests, the silent child stands in the person's inbox. The spawned worker's own aggregate decides it (Workers).

### A message has one holder: the worker
Every message to a worker stays in the worker's record until a turn of its agent has answered it, or a turn that had taken it was cut on purpose. The run gets a working copy, since it feeds the agent while the daemon is away, and reports what became of each; the session holds none. What
a run does not report is still owed, so an agent that dies silently loses nothing, and every mistake errs towards giving a message again under the same id. A message that the agent has, but that no turn took before a stop, goes to the next run, unless the conversation holds it. Two alternatives: the session holds what its run
was passed and gives back the rest, which makes two records that must agree; or a domain of its own for the messages, which would live exactly as long as the worker, and in which a message could overtake a stop. Accepted: a start and its messages are no longer one step, and an agent can sit idle for a moment before they come (Workers).

### A child says that it has finished, and its spawning worker agrees
A child's agent judges by itself that it has finished, and says so with a tool. The lists show it, and its spawning worker is asked. If that one's agent agrees, the child ends after its turn, as at a clear, and is closed, as at a close; if not, it writes to the child what is missing, and the claim is off. ctxloom closes nothing on
the claim alone. Closing at once was the alternative; a child can be wrong about what was asked of it. Accepted: a child whose spawning worker never answers stays open, and the list says how it stands (Workers).

### What needs the person is in one place: the inbox
Permission asks and questions about the work ("which of these two designs?") are in the same inbox, whichever agent or
project they come from, and so is what only tells: a child given up, a worker that did not start, a run store that cannot be read, a silent child whose spawning worker rests, a message that no turn had answered when its worker was closed (whether `resend` is still needed is open, see Asks). Each entry has a short name of its own,
and `ctxloom inbox` lists, shows, answers, resends or dismisses it. Each can be understood by somebody who has forgotten the matter.

How it gets there depends on its kind. A permission ask comes straight to the person, and no agent can answer it. A
question about the work goes to the spawning worker first. It answers what the plan settles, says which it answered, and puts
the rest in the inbox with what the person needs to decide. A change to `.ctxloom` goes through the spawning worker too, but
ctxloom makes it only on the person's yes. Sending everything straight to the person was the alternative; the same
question then comes from three agents, without context. Leaving questions in messages,
reports and files was the alternative; the person must then hunt for them.

### A cloned project runs nothing until the user trusts it
Until then only what is known to be safe applies: its guidance text, and settings that cannot run a program, reach a
credential or loosen a protection. Everything else is held back and named: hooks, MCP servers, commands and skills (both can hold a line that
the program runs, and a skill can bring hooks), companions that the project registers, the editor command, which program an agent is, turning prompts off, leaving a container. The agent's program reads settings in the project by itself; until then it is
started without them, by its own switch, and the start says so. A new kind of item or setting is held until
it is known to be safe. A command of its own, `ctxloom project trust`, shows the user what the project would run, the files that the agent's program reads by itself included, also those of the directory where the agent will work `[inferred]`; the user agrees once for
the project, and the yes stands in the user's own settings; it covers what the project brings later too. Letting hooks and
servers run without asking was the alternative; opening a stranger's project could then run their code.

The agreement lasts until the user takes it back, whatever the project brings later: a changed hook, server, command, skill, script, setting or role, an import, a subdirectory and a child's worktree of the project do not undo it (decided 29 December). Accepted: a commit in a
trusted project can bring a hook that runs unseen. Asking again when what runs has changed, and showing only the
difference, stays a possible later feature, not built. The one thing that stays unseen and refused: a project that holds more program files than are read. A dependency is different: each new version is shown before its pin moves.

### Every start is judged anew, in one place `[inferred]`
A worker can go on for weeks, and its role, the user's settings and her trust in the project can change meanwhile. So one judgement decides whether a
worker may start as things stand, whatever began the start: the first run, a resume, a clear, a crash, a message. If the role is refused, nothing
starts, and the inbox says why and what to do. What is only missing does not refuse a worker that goes on (Library). Judging only the first start was the
alternative; a worker could then go on with its prompts off, or without its guard, although neither is allowed any more. Accepted: such a worker's work
stops until the user acts, also at night.

### Secrets are referred to, never copied
Files under version control name a secret; its value stays outside them. So does a bundle that is exported: it names what it needs, and whoever takes
it in gives the values. Before ctxloom ships, what must pass through the record is encrypted, with angzarr's
sealing. Until then launch values are recorded as they are, on the developer's own machine only, and those stores are wiped
before anything ships. No secret is written to a log, a report, or anything an agent reads as context.

### One build, and it can destroy history
Every `ctxloom` can remove a worker with its events, and make one secret unreadable by destroying its key. Two builds, an ordinary one
without that code and `ctxloom-purge` with it, were the alternative; that is twice the work to build and test, for a program that nobody
would use. Removing refuses a worker that is running, unless an option of its own overrides that, and one that ended a short time ago, is marked to be kept or holds unsaved work, and does not
ask who runs the command. ctxloom deletes no record by itself, only on the person's word, by a command for closed workers, by name or age, that shows first what would go; the records of one-off requests go with it, by age. It comes later. An agent on the host can run it, which is the accepted cost of the host. Accepted: an agent that runs directly on the machine can remove an older worker. Until the second build's removal
has been agreed in detail, both exist.

### The Agent Client Protocol's words and shapes come first
Where the Agent Client Protocol (ACP, agentclientprotocol.com) has a word or a message for something, ctxloom uses it. The
protocol itself is spoken where ctxloom meets another program: the agents it runs that offer it, and later the editors
that show its workers. ctxloom's own processes speak gRPC to each other. Speaking ACP between them too was the
alternative; it is made for driving an agent and not for keeping a record, and would need many additions.

| ACP | In ctxloom |
|---|---|
| agent, prompt, message ID, stop reason | the same |
| session | the same: one conversation with an agent |
| permission request; elicitation | what needs the person: a permission ask; a question about the work |
| `running`, `idle`, `requires_action`, `unknown` | the states a worker's agent is shown in |
| subagent, session message | a child, and the messages between workers |
| `idempotencyKey` | the key that makes a second sending do nothing |

ACP has nothing for these, so they are ctxloom's own: steering a turn that is running, prompting a child
directly, limits, clearing, the loadout, the role, the run and the runner.

### Old records are lifted, not migrated
When a stored shape changes, a small converter reads the old one as the new one. A read model is instead thrown away and
rebuilt. That holds from the first build that is installed; the new version starts with an empty record.

It goes one way only. Going back to an older build is not supported: an older build refuses a record that a newer one wrote, as a whole, and names the
reason. Going on as far as it can was the alternative; single workers would then fail without a word why. Accepted: after an upgrade there is no way back
with the same record.

## Success Metrics

- The same profile gives each agent the same items, and any it cannot carry is named.
- Starting a worker or a command takes hardly longer after a year of use than on the first day. A read model may grow a little; growth is
  avoided wherever it can be.
- A daemon killed at any instant is followed by one that goes on, and nothing is told twice that the agent's program can say it took.
- Every moving part in the code traces to a rule, and every rule to these documents. One that does not is raised with the
  owner, in concept, before anything is removed.
- The code gets much smaller.

## References

- Today's rules and scenarios: `crates/root/bin/ctxloom-acceptance/features/`. How they are written:
  [gherkin-rules.md](gherkin-rules.md).
- Names: [reviews/2026-11-06-vocabulary.md](reviews/2026-11-06-vocabulary.md).
- angzarr's high-level design, in its repository.
