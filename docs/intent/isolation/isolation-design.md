---
parent: high-level-design
prefix: ISO
---
# Isolation

`[inferred]` marks what the owner has not confirmed.

## Purpose
What an agent can reach on the person's machine, and where it may run. A container is the wall; this part says what goes through it. It does **not**
decide how a run is started, recorded and ended (Runs), whether it may start at all (Workers), who answers when the person is asked (Asks), or what the
agent is told (Library).

Nearly every agent runs in a container, the person's own workers at a terminal too, and every one of them works in a worktree of its own, orchestrators
included. Running directly on the machine is the rare exception, and such an agent cannot be contained. Which of the two it is, the role says
(RUN-LIFE-006). An agent whose permission prompts are off runs in a container only; until containers are built, a setting can allow it
elsewhere (ISO-PROMPTS). For a program that allows by default, such as opencode, prompts are off when a shell command or an edit that the role does not name would
run without asking, so also when the role says nothing (Agents).

## How it fits together
```mermaid
flowchart LR
  terminal[Person's terminal] <--> runner
  subgraph machine[The person's machine]
    runner[Runner, one for each worker] <-->|NATS| daemon[Daemon]
    protected[(.ctxloom, assistants' settings,<br/>version control's folder)]
    tree[(The agent's worktree)]
    rest[(Everything else)]
  end
  subgraph box[Container, made for one run]
    agent[Agent]
  end
  runner -->|creates it, connects the terminal or pipes| agent
  agent -->|one opening: hooks, permission asks, ctxloom's tools| runner
  agent <-->|reads and writes| tree
  protected -->|read-only| agent
```
Daemon, runner and all of ctxloom's records are outside. The agent has one opening to them, its own runner, with a key that is good for that run only
(RUN-PLACE-004). How the opening crosses the wall is left to the adapter of the container runtime; the agent is only given an address `[inferred]`. It
never looks for a daemon, and never starts one.

## What an agent in a container has
| What | How | Why |
|---|---|---|
| **Its worktree** | read and write: a folder of its own with a branch of its own, made by ctxloom (see "The worktree"). Version control's folder beside it is read-only as a whole, but where commits go | it is what the agent is there for |
| **The project's protected files** (below) | read-only | they make programs run outside the container |
| **A home** | fresh, written by ctxloom for each run. Only the program's own conversation files stay from run to run, so that a conversation can be resumed `[inferred]` | nothing planted there reaches the next run |
| **Directories that the user added** | read-only, unless the entry says "write". Any directory is allowed, with a warning that names what it opens | only the user's own settings can add them, for each project; the project's files cannot |
| **Ports that the user opened** | single services on the machine, such as a local model | they differ from machine to machine and user to user, so only the user's own settings can open them, for each project; an entry in a role or in the project's files does not count, and the start says so |
| **A login** | a token in its environment | see "The login" |
| **Environment** | what ctxloom needs, and the variables that the role names | the rest of the person's environment may hold secrets |
| **The network** | the internet and the local network; not the services on the machine itself, ctxloom's daemon and NATS included, except the ports above. Services that listen on every address are closed off too, if the container runtime can do that without administrator's rights, which is to be tried first; otherwise that stays open and is an accepted cost | the programs need the internet. A container is no network filter |
| **The person's own plugins of the agent's program** | read-only (AGENT-PLUGIN-001) `[inferred]`; what a plugin starts, such as a language's server, has to be in the image | they are hers, for every worker |
| **Registered companions' programs** | read-only, whichever they are; a start says if one cannot run there | their hooks and tools run inside |
| **A name for version control** | the user's name and e-mail address, and no keys | agents commit; pushing is the user's, or done by a role with a token of its own |
| **ctxloom's program** | read-only, the same build as the daemon's | hooks and tools call it, and versions cannot differ |

It has nothing else of the machine: not the user's home, other projects, ctxloom's records and keys, or the container runtime, which would be as good
as an administrator's account. The agent runs as the user and not as an administrator, in the container too.

The user may add any directory: the whole home, with the program's login files and the user's keys in it, and a parent of the project, which holds the
folder that the person works in with its protected files. Everything is allowed, and each start warns, naming what the entry opens. ctxloom's own
directory stays hidden inside an added one.

There is one exception, for developing ctxloom itself: with the flag `--show-ctxloom-home` `[inferred: the name]` ctxloom's own directory is not hidden
inside an added directory. It is off by default and is given on the command line by the person, who then sees a warning; ctxloom's own `just` recipes give
it. No settings file can turn it on. It counts for that one start, and children do not inherit it `[inferred]`. Such an agent can change any worker's record.

ctxloom works outside the wall with files that the agent wrote. It therefore never follows a link that leads out of what the agent itself could reach.
Otherwise the agent could have ctxloom fetch a secret for it.

## The protected files
| Files | Of |
|---|---|
| `.ctxloom` | ctxloom |
| `.mcp.json`, `.claude/`, `opencode.json`, `opencode.jsonc`, `tui.json`, `tui.jsonc`, `.opencode/` `[inferred: the list]` | every assistant that has an adapter, whichever one runs in the container |
| version control's own folder (`.git`), all of it but what a commit needs to write; and the file `.git` of a worktree | git |

A protected file that does not exist yet cannot be made either: an empty read-only stand-in lies in its place, which ctxloom clears away when no
container uses it, and keeps out of version control inside (see "What follows"). The folders of the assistants' settings (`.claude`, `.opencode`) are
mounted onto themselves, because the system refuses to rename or remove a mount point; otherwise an agent could move the folder aside and make a new
one with a hook of its own. opencode writes a `.gitignore` into each `.opencode` that it finds, and does not start if it cannot (tried with version 1.18.4, on an empty
read-only `.opencode`; it starts when the file is there). So the read-only `.opencode`, the project's own or the stand-in, always has that file `[inferred: how]`. Users and permissions do not help there: the agent runs as the user, and an owner may rename. Instruction files such as
`CLAUDE.md` stay writable.

### Version control's folder
Version control's folder is mounted read-only **as a whole**, and in it only `objects`, `refs` and `logs` are writable. For a worktree, its own folder
under `worktrees` is writable too, except the files `commondir`, `gitdir` and `config.worktree`; and the worktree's `.git` file is read-only. Tried
in rootless podman, in a worktree: adding, committing, amending, switching, stashing, merging, rebasing, resetting, tagging and fetching work.
Configuration, hooks and `commondir` stay closed, also while `git config`, `git gc` and `git pack-refs` run outside meanwhile. This replaces mounting
the folder onto itself: a read-only folder cannot be renamed, whatever is written to it outside, and no list of git's inner files has to be kept
current.

- **`config.worktree`.** Git reads the worktree's own configuration file only when `extensions.worktreeConfig` is on. A person's `git sparse-checkout
  init` turns it on, and then git reads a command to run (`core.fsmonitor`) from that file; checked with git 2.47.3. The file is therefore protected like
  the rest, with an empty stand-in when there is none (git takes an empty file). Cost: commands that write it, such as `git sparse-checkout`, fail inside.
- **Fails inside:** deleting a branch or a stash entry, `git gc`, `git pack-refs`, and adding a worktree. ctxloom or the person does that outside. So do
  commands that write version control's configuration, such as adding a remote or `git push -u`; renaming a branch (`git branch -m`) fails half done
  `[inferred]`. `git init` at the worktree's root and removing its `.git` fail too. An agent is told this at its launch.
- **Still possible inside:** a misled agent can move a branch to another commit, and can damage `objects` and `logs`, which it has to write. What was
  never pushed anywhere else is then lost. Accepted; see the decisions.
- **Submodules** keep their own folder in `.git/modules`, which is read-only; their commits fail inside `[inferred]`.

What follows from the protected files:
- Changing to a branch, or merging one, in which a protected file differs fails inside. The person does that outside.
- An agent can still **commit** a changed protected file, because git can do that without touching the folder. Nothing outside uses it until it is in
  the folder that the person works in. Roles, profiles and settings are always read from there, never from a worktree. Whoever merges an
  agent's branch looks at it first, as with any other code.
- Other files that run something outside, such as a makefile, an editor's tasks or a dev container's start commands, stay writable. They are the
  project's code. So are the files of the hook managers (lefthook, husky, pre-commit): a protected hook often calls one of them, which reads its
  commands from a file that the agent can change. **Not protected; accepted and documented**, in this design and where users read about containers.
- Protected files at the worktree's root are mounted one by one. If somebody replaces one **outside** while the agent runs, by writing a new file and
  moving it over the old, Linux drops the mount and the running container can write the file. This is rare now: nobody outside works in the agent's
  worktree, and version control's folder is mounted whole. Accepted `[inferred]`, with no restart.
- Version control keeps the person's own files too. A stand-in that lies in place of a missing protected file would be taken by `git add -A`, so ctxloom
  excludes the stand-ins from version control inside that container. A real new file of that name has to come by an ask.

### Repositories inside the project
An agent can make a repository in a subfolder, with a configuration and hooks of its own, and `git status` outside would run what stands there.
**ctxloom's own calls of version control run no hook, no file watcher and no filter that comes from a project.** For what the person runs there it is
an accepted cost, written down where users read about containers.

### How a change is asked for
1. The agent's edit fails. From a file tool, the refusal says what to do; from a shell command only the system's "read-only" appears, so the agent is
   told at its launch as well `[inferred]`.
2. A child tells its orchestrator. An orchestrator, or the agent of any worker of a person's own, asks with a tool of ctxloom's, giving the new text and
   the reason.
3. The person finds it in the inbox, with the difference between old and new. The agent does not wait; it is told the answer in a message
   `[inferred]`.
4. On a yes, the worker's runner writes exactly that into the worker's worktree, onto its branch, and it counts when the branch is merged. A changed role has
   no effect before that. If the file has changed since, nothing is written and the agent is told to ask again.

This goes through the inbox also when the person sits at that agent's terminal: a question on the agent's own screen could be answered by the program
itself when its prompts are off.

## A person's own worker in a container
`ctxloom run planner` is the runner, as it is on the host. The person sees the agent's screen and nothing of the container.

1. Everything is checked first, and everything that is missing is said at once: a container runtime that answers, the image, the login, the
   directories that the settings add.
2. The run is recorded, the worker's worktree is made on a branch of its own from the last commit, the container is created with that worktree, and the
   person's terminal is connected to the program in it.
3. Every key goes to the agent, and a changed window size too. (Container runtimes keep a key combination for leaving a container; ctxloom turns it
   off.)
4. When the agent exits or the terminal is closed, the container goes too (RUN-LIFE-004, RUN-PLACE-006). `ctxloom worker resume` makes a new one.

What the program does with the person's desktop does not work inside, such as pasting a picture or opening a browser `[inferred]`.

The worker does not work in the folder that the person works in: in that folder git could not even `add`, since the index lies in version control's folder,
which is read-only. The worker works in its worktree, merges the branches of its children there, and the person takes the result from its branch.
Accepted: an editor that is open on the person's folder shows no change until the person has merged, and what is unsaved in that editor is not in the
worktree.

### Starting children from inside
Nothing is needed in the container for it. The agent uses ctxloom's tool; the call goes to its runner and on to the daemon, which starts the child's
runner **outside**. The child gets a container of its own, beside its orchestrator's and not within it.

- An orchestrator in a container sees the child's branch, because both share version control, but not the child's folder. It merges its children's
  branches in its own worktree, and the person takes the result from the orchestrator's branch.
- A child may not be less contained than its orchestrator without the person's yes. Less contained means for now: on the host. A
  child in a container that reaches more than its orchestrator needs no yes.
- A child's folder does not exist inside its orchestrator's container, so git there would take the child's worktree for a leftover (`git worktree
  prune`). Version control's folder is read-only there, so that command fails and clears away nothing; no lock is needed for it `[inferred]`.

### A child on the host
An agent on the host is not contained, and an agent in a container that starts one is asked about it, with the person's yes for that child.

- **The yes holds for the worker until somebody stops it.** It goes on after a crash and after an upgrade. After a stop, the next start needs a new yes.
  Such a child may start others on the host, as any agent there `[inferred]`.
- **Accepted: an agent on the host cannot be contained.** The program of such a child reads the settings in its folder as they stand, hooks included, in
  a worktree that a contained agent may have filled. The ask says so in plain words; it does not list the files that differ.

## The worktree
Every agent in a container works in a worktree, orchestrators and the person's own workers too, on a branch of its own that starts at the last commit (a
child's: at the commit its orchestrator is on). It has that worktree and version control's folder with all branches, as above. It does not have the folder
that the person works in, so files that were never handed to version control stay out of its reach. What was once staged or stashed is **in** version
control, and the agent can read it. Where a worktree starts and what becomes of it is in WORKER-TREE-001 and -002; ctxloom makes it outside, since adding a
worktree fails inside.

A role that says "same folder" (Workers says from when it can) gives a contained child its orchestrator's worktree, which the two then share. A project without version control, or
without a commit, allows no worktree at all: the start in a container is refused, and the refusal names the commands that make a repository and a first
commit.

## The login
A child in a container gets a token from the daemon's environment. For Claude Code the person makes it with `claude setup-token`. The program's login
file never enters a container. For a person's own worker the token is taken from the terminal's environment, else from the daemon's. Without a token every
start in a container is refused, and the refusal says how to make one.

opencode takes its login from the variables of its provider, or all of it as one text in `OPENCODE_AUTH_CONTENT`; the role names which variable `[inferred]`. A
local model needs no login, but its port opened in the user's settings.

## The image
The container is made from the project's dev container if there is one, else from an image that ctxloom brings; the project's settings can choose the
latter. Only the image is taken from the dev container: mounts, options for the container runtime and commands that it would run on the machine are left
out, and the build says so. An agent can change the dev container's files, and so the tools of later containers. The agent's program is laid on top. `ctxloom container build` makes the image. A start never builds or fetches one: if it is missing, the
start is refused and names the command. At a terminal ctxloom offers to build it at once. An image that is older than ctxloom is used, and the start says so.

Rootless podman comes first and is preferred; docker follows. Until a runtime is supported it is refused, and says so.

## Relies on
- **Runs** for creating the container for one run, removing it and finding a leftover one. **Workers** for the decision to launch and for worktrees'
  place in a worker's life: where one starts, "same folder", and what becomes of it at a close.
- **Asks** for the person's yes to a changed protected file and to a less contained child.
- **Agents** for the list of protected files of each program, its conversation files and its login variable.
- **Settings and trust** for reading the user's settings, and for holding back what an untrusted project says.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| A child that would be less contained than the agent that starts it | Starts only when the person agrees to that child | Refused always; left to the role | Some work needs the machine, and the person can judge it. Accepted: declined at night, when nobody answers, and a hurried yes opens the wall |
| Whom an agent in a container may write to | Its orchestrator, its own children, and whoever wrote to it first | Any agent | A misled agent should not be able to talk to every agent on the machine. Accepted: it cannot begin a talk with another project's agent; its orchestrator passes that on |
| How ctxloom's tools get out of a container | Through its runner, by the same opening as its hooks | A second opening, to the daemon | One opening and one key, and the daemon never listens to a container |
| What may add a directory to a container | Only the user's own settings, for each project | The project's files | A project could open its own wall |
| Who may open a port of the machine to a container | Only the user's own settings, for each project | The role, as today | Ports belong to a machine and its user. A project could also open one later, unseen. Accepted: the entry moves out of the role |
| Showing ctxloom's own directory inside | Only with a flag at the start, off by default, which ctxloom's own `just` recipes give | Never; a setting, as today | Developing ctxloom needs it, and nobody else does. Accepted: an exception to the strictest rule; such an agent can change any worker's record |
| A child whose permission prompts are off, outside a container | Refused, unless a setting allows it; the setting is off by default, and each such start says so. **Only until containers are there** | Refused always; allowed always | Without containers a child could do little by itself at night. Accepted: an exception to the goal, which has to go again |
| When a role's prompts are off, for a program that allows by default | When a shell command or an edit that the role does not name would run without asking | Only when the role says so in a word | A role that says nothing would act unasked (Agents) |
| A role that allows a whole tool, such as all of Bash, on the host | Left to the role, without a notice | Refused like prompts that are off; a notice at the start | It is the program's own setting, and the person writes the role. Accepted: the setting for prompts protects less than its name says |
| How much of the project an agent in a container may change | Nearly everything in its worktree; not `.ctxloom`, the assistants' settings, and version control's folder, which is read-only but for `objects`, `refs`, `logs` and the worktree's own folder in it | A clone for each container, whose branch ctxloom fetches; the project's own folder, with `.git` mounted onto itself | The project is what the agent is there for. Accepted: a misled agent can still move a branch or damage objects and logs, and what was never pushed is then lost; deleting a branch or a stash entry, `git gc`, `git pack-refs` and adding a worktree fail inside |
| What an agent in a container sees of the project | Its worktree, and the project's version control as above | The folder the person works in as well, read-only | Uncommitted work and ignored files, such as secrets, stay outside. Accepted: something it needs that is not in version control has to be added in the settings |
| How the agent's program logs in inside a container | With a token made for it, from the daemon's environment; without one the start is refused, saying how to make it | The program's login file, read-only | The file holds more than a token, and a login that cannot be renewed ends a long run. Accepted: one step to set up |
| A role that does not say where its agent runs | Refused, naming both places | A container; the host, as today | Neither place is chosen by accident. Accepted: a role without the entry has to be edited once |
| How a companion that keeps data outside the project works in a container | Its directory is added in the user's settings, as any other; the companion's own documentation says which, so that an agent can write that setting | Knowledge of particular companions in ctxloom; no companions inside | It has to work and must not be special. Accepted: whatever is added can be changed from inside. For taskloom this is the way until it has a daemon of its own; then the container is given only an address |
| Which image a container is made from | The project's dev container, else one that ctxloom brings; the project can choose the latter | Always ctxloom's | The project's tools are there already |
| An image that is missing at a start | Refused, naming the command that builds it; at a terminal ctxloom offers to run it. Never built or fetched unasked | Built at the start | A start would take minutes without a word. Accepted: one more step the first time |
| An image that is older than ctxloom | Used, and the start says so | Refused | An upgrade in the evening must not cost the night. Accepted: agents may run an older program for a while |
| How the folders of protected files are kept in place | The assistants' folders mounted onto themselves; version control's folder mounted read-only as a whole, with `objects`, `refs` and `logs` writable, and for a worktree its own folder in it writable but for `commondir`, `gitdir`, `config.worktree`, and the worktree's `.git` file read-only | `.git` mounted onto itself; accepting that they can be renamed; other users and permissions | A read-only folder cannot be renamed, whatever is written to it outside, and no list of git's inner files has to be followed. Tried in rootless podman, also while `git config`, `git gc` and `git pack-refs` ran outside. Accepted: `git init` and removing `.git` fail inside, and empty stand-ins can show for a while |
| The worktree's own configuration file, `config.worktree` | Protected like the rest, with an empty stand-in when there is none | Left writable, since git reads it only when `extensions.worktreeConfig` is on | A person's `git sparse-checkout init` turns the extension on, and git then runs a command that the file names. Accepted: commands that write it fail inside |
| A project without version control, or without a commit | The start in a container is refused, naming the commands that make a repository and a first commit | The project's folder itself, writable; a start on the host | No worktree is possible, and the person's folder is not given to a contained agent. Accepted: one step before the first start |
| Where an approved change to a protected file is written | Into the worker's worktree, onto its branch; it counts when the branch is merged | Into the folder that the person works in, where it counts at once | That folder may hold edits of the person's own. Accepted: a changed role has no effect before the merge |
| Who has a worktree | Every agent in a container, orchestrators and the person's own workers too, on a branch of its own from the last commit, a child's from the commit its orchestrator is on; an orchestrator merges its children's branches there and the person takes the result | The person's own folder for the person's own workers | In that folder git could not even `add`, because the index lies in version control's folder. Accepted: the person's open editor shows no change, and unsaved work in it is not in the worktree |
| A protected file at the worktree's root that somebody replaces outside while the agent runs | Not watched; an accepted cost `[inferred]` | The runner watches these files and restarts the run in a new container | It is rare now: nobody works in the agent's worktree, and version control's folder is mounted whole. Accepted: a short time in which the file is open |
| Repositories inside the project | ctxloom's own calls of version control run no hook, no file watcher and no filter that comes from a project; for what the person runs there, an accepted cost, written down | Looking for such repositories after each turn and warning | Nothing of ctxloom's runs what the agent wrote. Accepted: `git status` that the person runs inside one runs what it holds |
| The hook managers' files (lefthook, husky, pre-commit) | Not protected; accepted and documented, in this design and where users read about containers | Protected like the hooks that call them | Changing them would need a yes each time, and they are the project's code like a makefile. Accepted: a hook that the person's commit starts may run what the agent wrote there |
| A child on the host that a contained agent started | Reads the settings in its folder as they stand. Accepted: agents on the host cannot be contained; the ask says so in plain words | The ask names each protected file that differs; the child gets the person's versions of these files | Nothing on the host can be held back from an agent that runs as the user. Accepted: the person's yes covers it |
| How long the yes for a child on the host lasts | For the worker, until somebody stops it; it goes on after a crash or an upgrade, and after a stop the next start needs a new yes | A yes for each run | Such a child crashes at night; a new yes would end the work. Accepted: one yes can last for days |
| An added directory that opens a great deal | Allowed, with a warning that names what it opens, also a parent of the project and the home with logins in it | Hiding login files like ctxloom's directory and refusing a directory that holds the project | It is the user's own setting. Accepted: the agent can then read the keys, and write the project's protected files through a writable parent |
| ctxloom's own requests to a model, such as titles | Run without tools | With tools, as an agent's | They read what a contained agent wrote. Accepted: none known |
| What a transcript shows of an agent's terminal signs | A transcript is shown without control signs; the live screen is left as it is | Stripped on the live screen too | The programs use the signs for copying. Accepted: a misled agent can put a command into the clipboard |
| Empty stand-ins and version control inside | ctxloom excludes them from version control in that container | Left to the agent | `git add -A` would commit them. Accepted: a real new file of that name has to come by an ask |
| What "less contained" compares | Only the host with a container. **For now**; it may be reworked | Also the directories, ports and projects that are reached | Simple, and work across projects goes on at night. Accepted: an orchestrator can reach, through a child, every project that the user trusts |
| Companions' programs in a container | Every registered one is mounted, read-only | Installed in the image; only certain ones | The same version inside and outside, and none is special. Accepted: a companion has to be built so that it runs in any image |
| A login for a person's own worker in a container | As for a child: a token, or the start is refused | Starting, and logging in there | One rule, and the full login never lies inside. Accepted: one step before the first worker |
| Git's name and keys | The name and e-mail address, no keys | The keys as well; neither | A misled agent could push wherever the user can. Accepted: nothing is pushed at night unless a role has a token for it |
| Which container runtime | Podman before docker, without administrator's rights before with; never the weaker one in place of the stronger | A setting only | Rootless is the stronger wall |
| How an added directory is mounted | Read-only, unless its entry says otherwise | Writable | The safe one is what one gets by saying nothing |
| What of the network an agent in a container reaches | The internet and the local network, not the machine's own services | Closed, with exceptions | The programs need it. Accepted: it can send out what it can read |
| Services of the machine that listen on every address | Closed off too, if the container runtime can do it without administrator's rights, which is to be tried first; otherwise an accepted cost | Left open | They can be reached at the machine's address in the local network |
| Rights inside a container | The user's own, never an administrator's, and never the container runtime | A setting for more | There is no use that is worth the machine |
| What an agent in a container may read of other workers | Its own record and its children's | All workers, as on the host | What other projects talk about is not its business |

## Open Questions & Future Decisions
None at present.

To be tried before it is built: whether rootless podman can close the services that listen on every address without administrator's rights; whether each agent's program
starts with all protected files and stand-ins read-only, opencode at a terminal too.

Later: the daemon in a dev container, starting agents' containers beside its own; docker and other runtimes, and with the second one a rule for which
is preferred; macOS and Windows, where containers run in a virtual machine and may reach more of the machine's services; sending the agent's network
traffic through a firewall of the user's, on all three systems, which the owner wants.
