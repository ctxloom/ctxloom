---
parent: high-level-design
prefix: ISO
---
# Isolation

`[inferred]` marks what the owner has not confirmed.

## Purpose
What an agent can reach on the person's machine, and where it may run. A container is the wall; this part says what goes through it. It does **not**
decide how a run is started, recorded and ended (Runs), whether it may start at all (Seats), who answers when the person is asked (Asks), or what the
agent is told (Library).

Nearly every agent runs in a container, the person's own seats at a terminal too. Running directly on the machine is the rare exception. Which of the
two it is, the role says (RUN-LIFE-006). An agent whose permission prompts are off runs in a container only (ISO-PROMPTS).

## How it fits together
```mermaid
flowchart LR
  terminal[Person's terminal] <--> runner
  subgraph machine[The person's machine]
    runner[Runner, one for each seat] <-->|NATS| daemon[Daemon]
    protected[(.ctxloom, assistants' settings,<br/>git's configuration and hooks)]
    project[(Project)]
    rest[(Everything else)]
  end
  subgraph box[Container, made for one run]
    agent[Agent]
  end
  runner -->|creates it, connects the terminal or pipes| agent
  agent -->|one opening: hooks, permission asks, ctxloom's tools| runner
  agent <-->|reads and writes| project
  protected -->|read-only| agent
```
Daemon, runner and all of ctxloom's records are outside. The agent has one opening to them, its own runner, with a key that is good for that run only
(RUN-PLACE-004). How the opening crosses the wall is left to the adapter of the container runtime; the agent is only given an address `[inferred]`. It
never looks for a daemon, and never starts one.

## What an agent in a container has
| What | How | Why |
|---|---|---|
| **Its project** | read and write, version control's history included | it is what the agent is there for |
| **The project's protected files** (below) | read-only | they make programs run outside the container |
| **A home** | fresh, written by ctxloom for each run. Only the program's own conversation files stay from run to run, so that a conversation can be resumed `[inferred]` | nothing planted there reaches the next run |
| **Directories that the user added** | read-only, unless the entry says "write" | only the user's own settings can add them, for each project; the project's files cannot |
| **A login** | a token in its environment | see "The login" |
| **Environment** | what ctxloom needs, and the variables that the role names | the rest of the person's environment may hold secrets |
| **The network** | the internet and the local network; not the services on the machine itself, ctxloom's daemon and NATS included | the programs need the internet. A container is no network filter |
| **ctxloom's program** | read-only, the same build as the daemon's | hooks and tools call it, and versions cannot differ |

It has nothing else of the machine: not the user's home, other projects, ctxloom's records and keys, or the container runtime, which would be as good
as an administrator's account. The agent runs as the user and not as an administrator, in the container too.

The user may add any directory, even the whole home. ctxloom's own directory stays hidden inside it.

ctxloom works outside the wall with files that the agent wrote. It therefore never follows a link that leads out of what the agent itself could reach.
Otherwise the agent could have ctxloom fetch a secret for it.

## The protected files
| Files | Of |
|---|---|
| `.ctxloom` | ctxloom |
| `.mcp.json`, `.claude/`, `opencode.json`, `.opencode/` `[inferred: the list]` | every assistant that has an adapter, whichever one runs in the container |
| version control's configuration and hooks, those of submodules and worktrees too | git |

A protected file that does not exist yet cannot be made either; how that is done is question 2. Instruction files such as `CLAUDE.md` stay writable.

What follows from this:
- Git commands that write its configuration fail inside, such as adding a remote or `git push -u`.
- Changing to a branch, or merging one, in which a protected file differs fails inside. The person does that outside.
- An agent can still **commit** a changed protected file, because git can do that without touching the folder. Nothing outside uses it until it is in
  the folder that the person works in. Roles, profiles and settings are always read from there, never from a child's worktree `[inferred]`. Whoever
  merges an agent's branch looks at it first, as with any other code.
- Other files that run something outside, such as a makefile, an editor's tasks or a dev container's start commands, stay writable. They are the
  project's code.

### How a change is asked for
1. The agent's edit fails. From a file tool, the refusal says what to do; from a shell command only the system's "read-only" appears, so the agent is
   told at its launch as well `[inferred]`.
2. A child tells its orchestrator. An orchestrator, which every seat of a person's own is, asks with a tool of ctxloom's, giving the new text and the
   reason.
3. The person finds it in the inbox, with the difference between old and new. The agent does not wait; it is told the answer in a message
   `[inferred]`.
4. On a yes, the seat's runner writes exactly that. If the file has changed since, nothing is written and the agent is told to ask again.

This goes through the inbox also when the person sits at that agent's terminal: a question on the agent's own screen could be answered by the program
itself when its prompts are off.

## A person's own seat in a container
`ctxloom run planner` is the runner, as it is on the host. The person sees the agent's screen and nothing of the container.

1. Everything is checked first, and everything that is missing is said at once: a container runtime that answers, the image, the login, the
   directories that the settings add.
2. The run is recorded, the container is created, and the person's terminal is connected to the program in it.
3. Every key goes to the agent, and a changed window size too. (Container runtimes keep a key combination for leaving a container; ctxloom turns it
   off.)
4. When the agent exits or the terminal is closed, the container goes too (RUN-LIFE-004, RUN-PLACE-006). `ctxloom seat resume` makes a new one.

What the program does with the person's desktop does not work inside, such as pasting a picture or opening a browser `[inferred]`.

### Starting children from inside
Nothing is needed in the container for it. The agent uses ctxloom's tool; the call goes to its runner and on to the daemon, which starts the child's
runner **outside**. The child gets a container of its own, beside its orchestrator's and not within it.

- An orchestrator in a container sees the child's branch, because both share version control, but not the child's folder. It takes the work from the
  branch.
- A child may not be less contained than its orchestrator without the person's yes. Less contained means: on the host. Whether it also means "reaches
  a directory, a port or a project that its orchestrator does not" is question 3.
- A child's folder does not exist inside its orchestrator's container, so git there would take the child's worktree for a leftover and could clear
  away its registration (`git worktree prune`; tried on 2026-12-26). ctxloom therefore locks each worktree that it makes `[inferred]`.

## A child's project
A child with a worktree has that worktree, and version control's directory with all branches. It does not have the folder that the person works in, so
files that were never handed to version control stay out of its reach. What was once staged or stashed is **in** version control, and the child can
read it. Where the worktree starts and what becomes of it is in SEAT-TREE-001 and -002.

## The login
A child in a container gets a token from the daemon's environment. For Claude Code the person makes it with `claude setup-token`. The program's login
file never enters a container. A child without a token is refused, and the refusal says how to make one. A person's own seat without one: question 1.

## The image
The container is made from the project's dev container if there is one, else from an image that ctxloom brings; the project's settings can choose the
latter. The agent's program is laid on top. `ctxloom container build` makes the image. A start never builds or fetches one: if it is missing, the
start is refused and names the command.

Rootless podman comes first and is preferred; docker follows. Until a runtime is supported it is refused, and says so.

## Relies on
- **Runs** for creating the container for one run, removing it and finding a leftover one. **Seats** for the decision to launch and for worktrees'
  place in a seat's life.
- **Asks** for the person's yes to a changed protected file and to a less contained child.
- **Agents** for the list of protected files of each program, its conversation files and its login variable.
- **Settings and trust** for reading the user's settings, and for holding back what an untrusted project says.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| A child that would be less contained than the agent that starts it | Starts only when the person agrees to that one start | Refused always; left to the role | Some work needs the machine, and the person can judge it. Accepted: declined at night, when nobody answers, and a hurried yes opens the wall |
| Whom an agent in a container may write to | Its orchestrator, its own children, and whoever wrote to it first | Any agent | A misled agent should not be able to talk to every agent on the machine. Accepted: it cannot begin a talk with another project's agent; its orchestrator passes that on |
| How ctxloom's tools get out of a container | Through its runner, by the same opening as its hooks | A second opening, to the daemon | One opening and one key, and the daemon never listens to a container |
| What may add a directory to a container | Only the user's own settings, for each project | The project's files | A project could open its own wall |
| A child whose permission prompts are off, outside a container | Refused, unless a setting allows it; the setting is off by default, and each such start says so. **Only until containers are there** | Refused always; allowed always | Without containers a child could do little by itself at night. Accepted: an exception to the goal, which has to go again |
| A role that allows a whole tool, such as all of Bash, on the host | Left to the role, without a notice | Refused like prompts that are off; a notice at the start | It is the program's own setting, and the person writes the role. Accepted: the setting for prompts protects less than its name says |
| How much of the project an agent in a container may change | Nearly everything, its version control's history included; not `.ctxloom`, the assistants' settings, and version control's own configuration and hooks | A clone for each container, whose branch ctxloom fetches | The project is what the agent is there for. Accepted: a misled agent can destroy branches, and what was never pushed is then lost |
| What a child with a worktree sees of the project | Its worktree, and the project's version control | The folder the person works in as well, read-only | Uncommitted work and ignored files, such as secrets, stay outside. Accepted: something it needs that is not in version control has to be added in the settings |
| How the agent's program logs in inside a container | With a token made for it, from the daemon's environment; without one the start is refused, saying how to make it | The program's login file, read-only | The file holds more than a token, and a login that cannot be renewed ends a long run. Accepted: one step to set up |
| A role that does not say where its agent runs | Refused, naming both places | A container; the host, as today | Neither place is chosen by accident. Accepted: a role without the entry has to be edited once |
| How a companion that keeps data outside the project works in a container | Its directory is added in the user's settings, as any other; the companion's own documentation says which, so that an agent can write that setting | Knowledge of particular companions in ctxloom; no companions inside | It has to work and must not be special. Accepted: whatever is added can be changed from inside. For taskloom this is the way until it has a daemon of its own; then the container is given only an address |
| From what a child's worktree starts | A new branch from the commit its orchestrator is on; if uncommitted changes are left out, the orchestrator is told at once | With the uncommitted changes copied in | A change that exists twice clashes later. Accepted: the orchestrator commits first when the child needs them |
| What becomes of the worktree at a close | With everything committed the folder goes and the branch stays; otherwise the folder stays too, and the answer says where | Both always kept; the close refused | Nothing unsaved is lost, and the disk does not fill. Accepted: branches pile up |
| When a child has no worktree | When its role says "same folder", or the project has no version control; then its orchestrator is told | Always a worktree, else refused | A child that only reads needs none. Accepted: a role that says so and still writes can clash |
| Which image a container is made from | The project's dev container, else one that ctxloom brings; the project can choose the latter | Always ctxloom's | The project's tools are there already |
| An image that is missing at a start | Refused, naming the command that builds it; never built or fetched at a start | Built at the start | A start would take minutes without a word. Accepted: one more step the first time |
| Which container runtime | Podman before docker, without administrator's rights before with; never the weaker one in place of the stronger | A setting only | Rootless is the stronger wall |
| How an added directory is mounted | Read-only, unless its entry says otherwise | Writable | The safe one is what one gets by saying nothing |
| What of the network an agent in a container reaches | The internet and the local network, not the machine's own services | Closed, with exceptions | The programs need it. Accepted: it can send out what it can read |
| Rights inside a container | The user's own, never an administrator's, and never the container runtime | A setting for more | There is no use that is worth the machine |
| What an agent in a container may read of other seats | Its own record and its children's | All seats, as on the host | What other projects talk about is not its business |

## Open Questions & Future Decisions
1. **A person's own seat in a container without a token.** The row on the login above refuses every container; the high-level design says that a
   person's own seat starts and says so. Recommended: refuse here too, and take the token from the terminal's environment, else the daemon's. It costs
   one step, once. Alternative: start, and the person signs in on the screen; that login then lies in the seat's home, where the agent can read all of
   it, and is asked for again in each new seat.
2. **Can the protection be walked around?** A read-only file does not stop an agent from renaming the folder around it: `mv .git old`, then a new
   `.git` with a hook of its own, which runs at the person's next git command. The same goes for `.claude`. Recommended: pin these folders in place,
   so that they cannot be renamed or removed inside, and put an empty read-only stand-in where a protected file does not exist. Cost: `rm -rf .git`
   and `git init` fail inside, and empty files can be left in the project, which ctxloom removes when no container uses them. Alternative: accept it,
   as was ruled for `.git` on 2026-12-02, before its configuration was protected; it costs nothing, and the protection then stops accidents and not a
   misled agent.
3. **What does "less contained" compare?** Decided is the host against a container. Recommended: also ask when the child would reach a directory, a
   port or another project that its orchestrator does not reach, since an orchestrator could otherwise read it through the child. Cost: such children
   do not start at night. Alternative: compare only host and container; simpler, and any orchestrator can then send a child into every project that
   the user trusts.
4. **How do a companion's programs get into a container?** Its hooks run there and need, for example, `taskloom`. Earlier ruled: the programs of
   taskloom, ltk and reprise are mounted read-only. Newer: no companion is special, and nothing else of the machine is inside. Recommended: mount
   every registered companion's program read-only, and say at the start if it cannot run there. Cost: a companion must be built so that it runs in any
   image, which two of the three are not yet. Alternative: install them in the image; that works with every program, but its version can differ from
   the one that ctxloom asks for the guidance.
5. **Git's name and keys.** Inside there is no user's git configuration, so a commit fails for want of a name, and nothing can be pushed. Recommended:
   ctxloom gives the name and e-mail address and no keys; the person pushes. Cost: with orchestrators in containers too, nothing is pushed at night
   unless a role names a token for it. Alternative: hand in the user's keys; a misled agent can then push anywhere that the user can.
6. **A missing image at a terminal.** Decided is to refuse. Now that containers are the ordinary case, this is what a new user meets first.
   Recommended: at a terminal, offer to build it at once, and show the progress; without a terminal, refuse as decided. Cost: one question more to
   build and test. Alternative: leave it; the person copies one command.
7. **An image that is older than ctxloom.** Its name says what went into it, so after an upgrade of ctxloom the old image counts as missing and every
   child is refused until somebody builds. Recommended: use the old one, say so at each start, and refuse only when there is none. Cost: agents may
   work with an older program for a while. Alternative: refuse, as today; always current, and an upgrade in the evening can cost the night.
8. **Ports of the machine.** Today a role can name ports of services on the machine that its container may reach, such as a local model. A role may
   stand in the project's files. Recommended: count a port like a directory, so that only the user's own settings add one. Cost: one entry moves.
   Alternative: leave it to the role; an untrusted project's is held back, but a trusted project can open one later unseen.
9. **Showing ctxloom's own directory inside.** Today a setting (`ctxloom_home: as-is`) can do that. It contradicts "not ctxloom's record or keys".
   Recommended: the new program does not have it. Cost: whoever works on ctxloom's own data does so on the host. Alternative: keep it, and with it an
   exception to RUN-PLACE-003.

Later: the daemon in a dev container, starting agents' containers beside its own; docker and other runtimes, and with the second one a rule for which
is preferred; macOS and Windows, where containers run in a virtual machine and may reach more of the machine's services; sending the agent's network
traffic through a firewall of the user's, on all three systems, which the owner wants.
