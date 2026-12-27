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
| **Ports that the user opened** | single services on the machine, such as a local model | they differ from machine to machine and user to user, so only the user's own settings can open them, for each project; an entry in a role or in the project's files does not count, and the start says so |
| **A login** | a token in its environment | see "The login" |
| **Environment** | what ctxloom needs, and the variables that the role names | the rest of the person's environment may hold secrets |
| **The network** | the internet and the local network; not the services on the machine itself, ctxloom's daemon and NATS included, except the ports above | the programs need the internet. A container is no network filter |
| **Registered companions' programs** | read-only, whichever they are; a start says if one cannot run there | their hooks and tools run inside |
| **A name for version control** | the user's name and e-mail address, and no keys | agents commit; pushing is the user's, or done by a role with a token of its own |
| **ctxloom's program** | read-only, the same build as the daemon's | hooks and tools call it, and versions cannot differ |

It has nothing else of the machine: not the user's home, other projects, ctxloom's records and keys, or the container runtime, which would be as good
as an administrator's account. The agent runs as the user and not as an administrator, in the container too.

The user may add any directory, even the whole home. ctxloom's own directory stays hidden inside it.

There is one exception, for developing ctxloom itself: with the flag `--show-ctxloom-home` `[inferred: the name]` ctxloom's own directory is not hidden
inside an added directory. It is off by default and is given on the command line by the person, who then sees a warning; ctxloom's own `just` recipes give
it. No settings file can turn it on. It counts for that one start, and children do not inherit it `[inferred]`. Such an agent can change any seat's record.

ctxloom works outside the wall with files that the agent wrote. It therefore never follows a link that leads out of what the agent itself could reach.
Otherwise the agent could have ctxloom fetch a secret for it.

## The protected files
| Files | Of |
|---|---|
| `.ctxloom` | ctxloom |
| `.mcp.json`, `.claude/`, `opencode.json`, `.opencode/` `[inferred: the list]` | every assistant that has an adapter, whichever one runs in the container |
| version control's configuration and hooks, those of submodules and worktrees too | git |

A protected file that does not exist yet cannot be made either: an empty read-only stand-in lies in its place, which ctxloom clears away when no
container uses it. The folder around protected files (`.git`, `.claude`) is mounted onto itself, because the system refuses to rename or remove a mount
point. Otherwise an agent could move the folder aside and make a new one with a hook of its own. Tried with rootless podman on 2026-12-26, also from a new
user namespace inside. Users and permissions do not help there: the agent runs as the user, and an owner may rename. **This is not yet enough**: questions 1 to
3 name ways around it that were tried and work. Instruction files such as `CLAUDE.md` stay writable.

What follows from this:
- Git commands that write its configuration fail inside, such as adding a remote or `git push -u`; so do `git init` at the project's root and removing
  `.git`. Renaming a branch (`git branch -m`) fails half done. Deleting a branch, or checking out a new one from a remote's, works but prints errors and
  leaves the configuration as it was. An agent is told this at its launch.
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
- A child may not be less contained than its orchestrator without the person's yes. Less contained means for now: on the host. A
  child in a container that reaches more than its orchestrator needs no yes.
- A child's folder does not exist inside its orchestrator's container, so git there would take the child's worktree for a leftover and could clear
  away its registration (`git worktree prune`; tried on 2026-12-26). ctxloom therefore locks each worktree that it makes `[inferred]`.

## A child's project
A child with a worktree has that worktree, and version control's directory with all branches. It does not have the folder that the person works in, so
files that were never handed to version control stay out of its reach. What was once staged or stashed is **in** version control, and the child can
read it. Where the worktree starts and what becomes of it is in SEAT-TREE-001 and -002.

## The login
A child in a container gets a token from the daemon's environment. For Claude Code the person makes it with `claude setup-token`. The program's login
file never enters a container. For a person's own seat the token is taken from the terminal's environment, else from the daemon's. Without a token every
start in a container is refused, and the refusal says how to make one.

## The image
The container is made from the project's dev container if there is one, else from an image that ctxloom brings; the project's settings can choose the
latter. Only the image is taken from the dev container: mounts, options for the container runtime and commands that it would run on the machine are left
out, and the build says so. An agent can change the dev container's files, and so the tools of later containers. The agent's program is laid on top. `ctxloom container build` makes the image. A start never builds or fetches one: if it is missing, the
start is refused and names the command. At a terminal ctxloom offers to build it at once. An image that is older than ctxloom is used, and the start says so.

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
| Who may open a port of the machine to a container | Only the user's own settings, for each project | The role, as today | Ports belong to a machine and its user. A project could also open one later, unseen. Accepted: the entry moves out of the role |
| Showing ctxloom's own directory inside | Only with a flag at the start, off by default, which ctxloom's own `just` recipes give | Never; a setting, as today | Developing ctxloom needs it, and nobody else does. Accepted: an exception to the strictest rule; such an agent can change any seat's record |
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
| An image that is missing at a start | Refused, naming the command that builds it; at a terminal ctxloom offers to run it. Never built or fetched unasked | Built at the start | A start would take minutes without a word. Accepted: one more step the first time |
| An image that is older than ctxloom | Used, and the start says so | Refused | An upgrade in the evening must not cost the night. Accepted: agents may run an older program for a while |
| How the folders of protected files are kept in place | Mounted onto themselves, so that they cannot be renamed or removed | Accepting that they can; other users and permissions | Otherwise the protection stops only accidents. Accepted: `git init` and `rm -rf .git` fail inside, and empty stand-ins can show for a while |
| What "less contained" compares | Only the host with a container. **For now**; it may be reworked | Also the directories, ports and projects that are reached | Simple, and work across projects goes on at night. Accepted: an orchestrator can reach, through a child, every project that the user trusts |
| Companions' programs in a container | Every registered one is mounted, read-only | Installed in the image; only certain ones | The same version inside and outside, and none is special. Accepted: a companion has to be built so that it runs in any image |
| A login for a person's own seat in a container | As for a child: a token, or the start is refused | Starting, and logging in there | One rule, and the full login never lies inside. Accepted: one step before the first seat |
| Git's name and keys | The name and e-mail address, no keys | The keys as well; neither | A misled agent could push wherever the user can. Accepted: nothing is pushed at night unless a role has a token for it |
| Which container runtime | Podman before docker, without administrator's rights before with; never the weaker one in place of the stronger | A setting only | Rootless is the stronger wall |
| How an added directory is mounted | Read-only, unless its entry says otherwise | Writable | The safe one is what one gets by saying nothing |
| What of the network an agent in a container reaches | The internet and the local network, not the machine's own services | Closed, with exceptions | The programs need it. Accepted: it can send out what it can read |
| Rights inside a container | The user's own, never an administrator's, and never the container runtime | A setting for more | There is no use that is worth the machine |
| What an agent in a container may read of other seats | Its own record and its children's | All seats, as on the host | What other projects talk about is not its business |

## Open Questions & Future Decisions
From the adversarial review of 2026-12-26. 1 to 3 are ways out of the container that were tried with podman and work.

1. **Git reads more than its configuration and hooks.** With a file `.git/commondir`, git takes its configuration from another place, which an agent can
   write; git outside then runs what stands there. The same holds for the files with which a worktree points to its repository. Recommended: these files
   join the protected ones (for `commondir` with a stand-in that holds `.`, because git fails on an empty one). Cost: the list follows git's inner
   workings and has to be kept up. Alternative: containers get a clone, which was decided against.
2. **A change made outside opens a protected file inside.** `git config`, `git push -u` and many editors write a new file and put it in the old one's
   place. Linux then drops the mount, and the running container can write the file. Recommended: the runner watches these files, and when one is replaced
   it ends the run after the current turn and starts it again in a new container, in which the conversation goes on. Cost: a restart that the person
   did not ask for, and a short time in which the file is open. Alternative: mount whole folders wherever possible; the files at the project's root and
   `.git/config` cannot be done that way.
3. **A repository inside the project.** An agent can make one in a subfolder, with a configuration of its own, and `git status` outside runs what stands
   there. A child can do the same with its worktree. Recommended: ctxloom's own git calls run no hook, no file watcher and no filter from a project;
   the worktree's `.git` file is protected; and for git that the person runs, this is an accepted cost, written down. Alternative: look for such
   repositories after each turn and warn; this comes late, but it is seen.
4. **Hooks that run the project's files.** A protected hook often calls a tool such as lefthook, which reads its commands from a file in the project, and
   the agent can change that. Recommended: the known hook managers' files join the protected ones. Cost: changing them needs a yes. Alternative:
   accepted, like makefiles; but those a person starts, and a hook starts by itself.
5. **A child on the host starts in a worktree that a contained agent has filled.** Its program reads the assistant's settings, hooks included, from that
   worktree. The person agreed to a child and not to those. Recommended: the ask names each protected file that differs from the person's folder.
   Cost: a longer question. Alternative: such a child gets the person's versions of these files.
6. **An added directory undoes other rules.** The whole home holds the program's login and the user's keys; a parent of the project gives a second,
   writable way to the protected files. Recommended: login files stay hidden like ctxloom's own directory, and a directory that holds the project is
   refused. Cost: "even the whole home" then has exceptions, and the user's own keys are still seen, which the start says.
7. **Services on the machine that listen on every address.** They can be reached at the machine's address in the local network. Recommended: closed too, if
   the container runtime can do it without administrator's rights, which has to be tried first; otherwise an accepted cost.
8. **How long the yes for a child on the host lasts.** Such a child crashes at night, or is stopped and gets a message later: does the new run need a new
   yes? Recommended: the yes is for the seat, so it goes on after a crash; a seat that somebody stopped needs a new one. Such a child may start others on
   the host, as any agent there. Cost: one yes can last for days. Alternative: each run asks; at night the work then stops.
9. **ctxloom's own requests to a model**, such as titles, read what a contained agent wrote. Recommended: they run without any tools. Cost: none known.
10. **The agent's screen.** A program can send the terminal signs that set the clipboard. Recommended: transcripts are always shown without such signs;
    the live screen is left as it is, since the programs use it for copying. Cost: a misled agent can put a command into the clipboard.
11. **Stand-ins can be committed.** `git add -A` inside also takes the empty stand-in files. Recommended: ctxloom excludes them for git in that container.
    Cost: a real new file of that name has to come by an ask, as decided anyway.

Later: the daemon in a dev container, starting agents' containers beside its own; docker and other runtimes, and with the second one a rule for which
is preferred; macOS and Windows, where containers run in a virtual machine and may reach more of the machine's services; sending the agent's network
traffic through a firewall of the user's, on all three systems, which the owner wants.
