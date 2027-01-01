---
parent: high-level-design
prefix: ISO
---
# Isolation

`[inferred]` marks what the owner has not confirmed.

## Purpose
What an agent can reach on the person's machine, and where it may run. A container is the wall; this part says what goes through it. It does **not**
decide how a run is started, recorded and ended (Runs), whether it may start at all (Sessions), who answers when the person is asked (Asks), or what the
agent is told (Library).

Nearly every agent runs in a container, the person's own workers at a terminal too, and every one of them works in a worktree of its own, orchestrators
included. Running directly on the machine is the rare exception, and such an agent cannot be contained. Which of the two it is, the role says
(RUN-LIFE-006). An agent whose permission prompts are off runs in a container only; until containers are built, a setting can allow it
elsewhere (ISO-PROMPTS); when that setting goes is asked again. For a program that allows by default, such as opencode, prompts are off when a shell command or an edit that the role does not name would
run without asking, so also when the role says nothing (Agents).

## How it fits together
```mermaid
flowchart LR
  terminal[Person's terminal] <--> runner
  subgraph machine[The person's machine]
    runner[Runner, one for each worker] <-->|gRPC| daemon[Daemon]
    protected[(.ctxloom, assistants' settings,<br/>version control's directory)]
    tree[(The agent's worktree)]
    rest[(Everything else)]
  end
  subgraph closed[Closed network, made for one run]
    subgraph box[The agent's container]
      agent[Agent]
    end
    subgraph way[The proxy's container]
      proxy[Proxy]
    end
  end
  runner -->|creates it, connects the terminal or pipes| agent
  agent -->|one opening, a socket file: hooks, permission asks, ctxloom's tools| runner
  agent -->|every connection| proxy
  proxy -->|what is allowed| internet[The internet]
  runner -->|starts it, and again if it dies;<br/>writes its settings, keeps its log| proxy
  agent <-->|reads and writes| tree
  protected -->|read-only| agent
```
Daemon, runner and all of ctxloom's records are outside. The agent has one opening to them, its own runner, with a key that is good for that run only
(RUN-PLACE-004). The opening is a socket file of the runner's in a directory of this run, mounted read-only; ctxloom's program in the container speaks to it
directly. It does not go through the proxy, and nothing on the closed network leads to it. The agent never looks for a daemon, and never starts one. Daemon
and runner are on the machine also when the agent is an orchestrator.

## What is built first
A **one-off request in a container**, with Claude Code and podman: `ctxloom run ROLE --one-shot "..."`. What this page says beyond the following comes with later layers.

**The first layer has**
- the check before a start, and the steps under "A one-off request in a container"
- the worktree, the agent's own repository and the protected files, as told below
- what the agent committed, brought into the project at the end, and after a crash at the next start
- a fresh home that goes afterwards, the person's own Claude plugins, a token, the name for commits
- the registered companions that the person has not left out for the role: their programs, their hooks and servers, and what they ask for
- the closed network with smokescreen, and the whole internet through it
- two commands: `ctxloom run` with `--one-shot`, and `ctxloom container build`

**It does not have**
- ctxloom's own tools and hooks inside: no children, no messages, no asks, no changed guidance. So there is neither the opening to the runner nor ctxloom's
  program in the container
- a worker of the person's own, children, resuming
- directories and ports that the user adds, and a list of sites
- docker, opencode, and the setting for another proxy
- an ask for a change of a protected file

Since nothing inside can ask, what the role's permissions do not allow is declined at once, and the agent goes on without it. That holds for the
first layer; how an ask is answered later is told by Runs and Asks.

**The second layer: children in containers** (approved by the owner on 30 December), after the children on the machine. The spawning worker's agent runs on the machine. It adds
- the opening to the runner and ctxloom's program in the container: hooks, permission asks, ctxloom's tools, messages into a turn
- a worker's conversation and memory from run to run, and its directory for downloaded packages
- what follows when something is missing at a child's start (see "The image")
- of the directories that the user adds, only the one that takes the place of a child's packages
- children that such a child starts: in containers of their own, or on the host with the person's yes (see "A child on the host")

**The third layer: the person's own worker in a container** (approved by the owner on 30 December), after the second. It adds
- the person's terminal connected to the agent in the container; messages reach it there through the program's own message socket, which its runner has to reach from
  outside `[inferred: how]`
- the directories that the user's own settings add
- the login by a token, also for a person who is otherwise logged in on the machine: without one the start is refused and says so

It does not have ports, a list of sites, docker, opencode, an ask for a change of a protected file, and `--show-ctxloom-home`. After it ctxloom-next is installed.

## What an agent in a container has
| What | How | Why |
|---|---|---|
| **Its worktree** | read and write: a directory of its own with a branch of its own, made by ctxloom (see "The worktree"). It commits into a repository of its own; the project's version control beside it is read-only as a whole (see "Version control") | it is what the agent is there for |
| **The project's protected files** (below) | read-only | they make programs run outside the container |
| **A home** | fresh, written by ctxloom for each run. A worker's conversation and memory stay from run to run; the adapter of the agent's program names the places. A one-off request keeps neither | a session can be resumed, and nothing else that was planted there reaches the next run |
| **A directory for downloaded packages** | read and write: one for each worker, kept from start to start, gone when the worker is closed. The user's own settings, for a project, can put a directory of hers in its place, read-only unless the entry says "write". The role's variables point the tools at it, such as `CARGO_HOME` where the image keeps that in the read-only system; ctxloom knows no tool | without it every start fetches everything again; one shared by several workers could be used to plant something for another |
| **Directories that the user added** | read-only, unless the entry says "write". Any directory is allowed, with a warning that names what it opens | only the user's own settings can add them, for each project; the project's files cannot |
| **Ports that the user opened** | single services on the machine, such as a local model | they differ from machine to machine and user to user, so only the user's own settings can open them, for each project; an entry in a role or in the project's files does not count, and the start says so. The port is found inside at its usual address, 127.0.0.1; it comes in as a socket file, like the runner's, so no other port opens with it |
| **A login** | a token in its environment, which the agent can read | see "The login" |
| **Environment** | the token, the proxy's address, the name for version control, what else ctxloom needs, and the variables that the role and the registered companions name; nothing else. A role names a variable with its `env` key, as today's program has it: `${env:NAME}` is read from the environment of whoever starts the agent (a one-off request: the command), `${dotenv:NAME}` from the project's `.env`, read where the person is; any name, no list. The runtime is told to pass nothing of the person's environment in (podman: `--env-host=false` and `--http-proxy=false`, which override its own `containers.conf`), so that only these come in. What ctxloom sets itself is not replaced by a role, and the start says so. A project's `env` and `.env` count only for a project the person agreed to. `.env` is the recommended place for a project's values; the file itself stays out of the container | the rest of the person's environment may hold secrets. A value is in no event, log, refusal or command line, a name may be in them |
| **The network** | the internet, through a proxy, or only the sites on a list in the user's own settings; never a private network, and no service of the machine, ctxloom's daemon included, except the ports above | see "The way out" |
| **The person's own plugins of the agent's program** | read-only (AGENT-PLUGIN-001); what a plugin starts, such as a language's server, has to be in the image | they are hers, for every worker |
| **Registered companions' programs** | read-only, whichever they are, but for those that the person has left out for the role; a start says if one cannot run there | their hooks and servers run inside |
| **What a registered companion asks for** | variables; and directories, read-only or writable as it says, if the person registered it herself | see "What a companion asks for" |
| **A name for version control** | the user's name and e-mail address, and no keys | agents commit; pushing is the user's, or done by a role with a token of its own |
| **ctxloom's program** | read-only, the same build as the daemon's | hooks and tools call it, and versions cannot differ |
| **Rights and limits** | the person's own user, without an administrator's rights; the system is read-only. Only the system calls on Docker's list, whichever runtime makes the container. Half of the machine's memory, or what the user's own settings say; at the limit a program inside is ended. Processes as many as the runtime allows. Temporary directories start empty | with more rights it could undo the wall; without a limit one build could bring down the machine, the daemon included |

It has nothing else of the machine: not the user's home, other projects, ctxloom's records and keys, or the container runtime, which would be as good
as an administrator's account. The agent has no right of an administrator, in the container too, and its files belong to the user. A runtime may still call it
the administrator inside: docker without administrator's rights does, where that name stands for the user outside; podman makes it an ordinary user.

**What the wall does not protect from:** a fault in the machine's kernel, which every container shares. Through one an agent could get out, and then has at least what the person's own user has. Accepted by the owner. The list of system calls
stops about half of the faults of this kind that were published lately; only a mended kernel stops them all, so **the kernel has to be kept up to date**, which also stands where users read about containers.

**System calls.** Docker's own list, unchanged, comes with ctxloom and is named for every container that ctxloom makes, so the runtime's own configuration cannot choose another. Podman's own list is wider: it lets an agent make namespaces, mount, and open
the kind of socket by which one of this year's faults was used. What follows: a browser's own sandbox, and containers, do not run inside.

**Memory.** The limit is for each container; several together can want more than the machine has. If the program that is ended is the agent's, the run ends as after any crash.

**Temporary directories** take nothing over from the image. Filling them from it is the way in of a fault that is open in a runtime (CVE-2026-133553).

The user may add any directory: the whole home, with the program's login files and the user's keys in it, and a parent of the project, which holds the
directory that the person works in with its protected files. Everything is allowed, and each start warns, naming what the entry opens. ctxloom's own
directory stays hidden inside an added one.

There is one exception, for developing ctxloom itself: with the flag `--show-ctxloom-home` `[inferred: the name]` ctxloom's own directory is not hidden
inside an added directory. It is off by default and is given on the command line by the person, who then sees a warning; ctxloom's own `just` recipes give
it. No settings file can turn it on. It counts for that one start, and children do not inherit it `[inferred]`. Such an agent can change any worker's record.

### What a companion asks for
A companion that keeps data outside the project says itself what it needs in a container, in the document that ctxloom asks it for at each start (Library): directories,
each as a finished path and writable or not, and variables. It works them out for the project at hand; ctxloom knows nothing special of any companion. taskloom, for example, asks for
its directory of this project, writable, and for two variables: where its data lies and the project's name.

- **The user's own registering is the yes.** Nobody is asked again, and each start lists what was mounted, with what is writable.
- **What only the project registers gets no directory and no variable** (the owner, 1 January: "same rule as directories"). A companion that stands only in the shared settings of a trusted
  project brings its texts, hooks and servers, and its program is mounted. What it asks for is mounted and set only once the user has registered it in her own settings; until then each
  start names what it asked for (each directory with its path, each variable by its name alone, never a value) and says to register it in her own settings. How the person is asked comes
  later, as a design of its own.
- **Registering is full consent** (the owner, 1 January). Nothing a registered companion asks for is refused because it holds logins, keys or the person's home: whoever registers a
  companion lets the agent at whatever that companion asks for. What ctxloom protects of its own stays refused: its own directory and what holds it, the project and the person's
  checkout, the agent's repository and protected files, and the box's temporary places.
- **Companions are asked twice at a start `[inferred]`**: once for guidance, hooks and servers when the session is made, and once for directories and variables when the box is made. What
  each answer came to is never silent: a companion that fails, does not answer or whose program is not found is named by the start.
- **A companion that the user has left out for a role is not in that role's container at all**: neither its program nor directories nor variables.
- **ctxloom's own directory, what lies in it and what lies above it is refused by name.** The start goes on without it and says so. A directory that does not exist is named, and the
  start goes on without it too.
- **A directory is looked at with every link in it followed before it is decided `[inferred]`.** What is mounted is the place that the path leads to, at the path that the
  companion named. The path as written and the place it leads to are each held to the rules here, so that a link that leads into ctxloom's own directory is refused as the
  directory itself is.
- **A directory may not be, hold or lie in what the box is made of `[inferred]`:** the worktree, the version control directory, the agent's own repository, a protected
  file and the agent's home, and the person's own checkout: the project directory where she works, whole (so what holds it or lies in it, and its `.ctxloom` and `.claude`), and every
  worktree of its version control. ctxloom's settings and library of the person lie in ctxloom's own directory. Such a directory would cover what is mounted read-only or
  open what the wall shuts. It is refused by name, as ctxloom's own directory is, and the start goes on without it.
- **Directories among themselves `[inferred]`.** One that lies in another that is mounted writable (any companion's) is left out and named: the outer mount holds it already,
  and "read-only" there would be untrue. The same directory asked twice is mounted once, writable only if every ask says so, and the second is named.
- **One bad ask never stops a start.** A path that a mount cannot carry (a colon, a comma, a control character), one that lies where the box has a temporary directory of its own
  (`/tmp`, `/var/tmp`, `/run`, `/dev/shm`), a bad variable name or value: each is left out and named. Where the real place of a path differs from the path named (a link), the
  start shows both: `/path (really /real/place, writable)`.
- **What is left of the risk of a link `[inferred]`.** The path is resolved once, at the start, and the real place is mounted, so an agent of this start cannot redirect it. An
  agent of another box that shares a directory asked for writable, or of an earlier start, can leave a link in it that a later ask passes through; no rule closes that without a
  stored list of what was ever given writable. The start shows both places, and a person who sees a real place she does not know reads it there.
- **A line names each directory that is not mounted and why** (not absolute, does not exist, is no directory, refused, asked twice, lies in another, or only the project
  registers the companion), and the line `mounted: ...` lists the companions and for each its directories with "writable" or "read-only".
- **Variables `[inferred]`.** Registering is full consent: a registered companion's variables are set as it names them, none is refused for what it decides. What ctxloom (or the role) has set
  already is never replaced, and is named. A name or a value that no variable can have (an empty name, a name with a space or `=`, a value with a line end or a zero) is left out and
  named. The start names each variable it set for a companion, by its name, never its value. A companion that only the project registers sets none (see above).
- **What a companion is asked with `[inferred]`.** `PATH` and, named one by one for the companion, the variables that decide where its data lies: for taskloom `TASKLOOM_HOME`, when
  the person set it. No login, never the whole environment.
- **What a companion's directory brings back out is written by the agent.** Nothing of ctxloom's outside follows a link in it, reads it back or runs it. The companion's own program
  outside meets it as any data of its own, and has to guard against a planted link or file itself.
- **A companion's hooks and servers run inside.** If the program of one is not there, the start says so. If it is a hook whose failure forbids the act
  (`on_failure: deny`, Agents), the start is refused.

ctxloom works outside the wall with files that the agent wrote. It therefore never follows a link that leads out of what the agent itself could reach.
Otherwise the agent could have ctxloom fetch a secret for it.

## The protected files
| Files | Of |
|---|---|
| `.ctxloom` | ctxloom |
| `.mcp.json`, `.claude/`, `opencode.json`, `opencode.jsonc`, `tui.json`, `tui.jsonc`, `.opencode/` `[inferred: the list]` | every assistant that has an adapter, whichever one runs in the container |
| the project's version control directory (`.git`), all of it; and the file `.git` of a worktree | git |

A protected file that does not exist yet cannot be made either: an empty read-only stand-in lies in its place, which ctxloom clears away when no
container uses it, and keeps out of version control inside (see "What follows"). The directories of the assistants' settings (`.claude`, `.opencode`) are
mounted onto themselves, because the system refuses to rename or remove a mount point; otherwise an agent could move the directory aside and make a new
one with a hook of its own. opencode writes a `.gitignore` into each `.opencode` that it finds, and does not start if it cannot (tried with version 1.18.4, on an empty
read-only `.opencode`; it starts when the file is there). So the read-only `.opencode`, the project's own or the stand-in, always has that file `[inferred: how]`. Users and permissions do not help there: the agent runs as the user, and an owner may rename. Instruction files such as
`CLAUDE.md` stay writable.

### Version control
**An agent in a container has a repository of its own.** The project's version control directory is mounted read-only **as a whole**, without an exception. Git outside never runs in what the agent wrote
there; its work comes into the project only as a stream that is checked. That is git's own rule for a repository that somebody else wrote: it "must be re-cloned through the transport layer rather than trusted in
place" (gitsecurityboundary(7)). Docker's sandboxes have the same shape in their clone mode.

| Where | What | Inside | Outside |
|---|---|---|---|
| `project/.git` | the person's | read-only | as always |
| `trees/swift-otter/` | a real worktree of the project | read and write | the person looks at it with git as at any worktree |
| `trees/swift-otter/.git` | the file that names the repository | read-only, and another file lies over it, which names the agent's own | names the project's |
| `boxes/swift-otter/repository` | the agent's own | read and write | **no git ever runs in it** |
| `refs/ctxloom/in/swift-otter` | in the project: the last commit brought in | read-only | ctxloom's |

- **It is small.** It holds no copy of the project's history but borrows it from the project. Making it took 17 ms beside the worktree's 1.5 s, and 2 MB at most, in a project of 490 MB; a full clone took 11 s and as much disk as the project.
- **It behaves like the project.** It takes the project's configuration, hooks and lists of ignored files `[inferred: the list that the person keeps in version control's directory too]`, and the person's name and e-mail address. Branches and tags are there under their own names, as
  they were at the start. Later ones come with `git fetch project`. The person's stash is not listed, but what it holds can be read.
- **Works inside** (tried with git 2.47.3 in rootless podman): status, diff, log, adding, committing, stashing, tagging, resetting, `git branch -D`, `git gc`, `git config` and adding a worktree. Not tried yet: switching, merging and rebasing.
- **Fails inside:** whatever writes to the project's version control, and replacing or removing the worktree's `.git`. The agent is told at its launch that its commits lie in a repository of its own and how it gets later branches `[inferred]`.
- **Other kinds of project:** shallow ones, ones with SHA-256 and ones with reftable work. A project that itself borrows from another one needs that directory as well, read-only; if it cannot be mounted, the start is refused.

**How its work comes into the project.** One act, "bring in", the same for a living container, an ended one and after a crash:
1. A **second container** of the same image, without a network, a worktree or a token, has the agent's repository read-only. It writes a bundle of the new commits to its output, and says where the agent's branch stands, so that a branch that was moved back is known too `[inferred]`.
2. ctxloom reads that into a file of its own, with a limit of size and of time. Only a plain bundle is taken, by its first line.
3. **Quarantine.** It is fetched, with all of git's checks on, into an empty throwaway repository of ctxloom's. Only from there does it go into the project, as `refs/ctxloom/in/swift-otter`. What does not pass leaves nothing in the project.
4. The branch `ctxloom/swift-otter` is moved there from where it stood, and the worktree outside then shows just what is not committed.

The agent's own branch goes first and alone, so that damage elsewhere does not hold it up. Then come the rest, in a second bundle:
- **Other new branches, a last commit that is on no branch, and stash entries** come as `ctxloom/swift-otter-2` and so on. The names that the agent gave them are only said. **Tags** are only named.
- **A history that does not come from the commit it started at** is brought in, and ctxloom says so.

**What cannot be brought in stays.** If the image is gone, the runtime does not answer, a check refuses it or the time is up, the agent's repository stays where it is and is named, with the reason, and the next start tries again. ctxloom never deletes
it then, and never has git read it outside. It lies in ctxloom's own directory, away from the worktrees, and no message tells the person to work in it: git run there would run what the agent configured. After a bring-in that succeeded, a one-off request's goes; a worker's stays until its close.

**When.**

| Moment | Why | From |
|---|---|---|
| at the end of the agent's work, and after a crash | nothing that was committed is lost | the first layer |
| at the end of each turn | the person sees the commits | the second |
| before a message of its leaves | whoever reads it finds the commits that it speaks of | the second |
| before a child of its starts | the child starts at the commit that the agent is on | the second, for a child in a container that starts others |

- **The command or the worker's runner brings in,** since it has the container. After a crash the next start does it for a one-off request, and for a worker the runner that settles the lost run; the old container has to be shown to be gone first. For one worker there is one at a time.
- **Open, for the children's layer:** which step stands between the word and the bring-in. A message leaves by MessageSent, and an answer by TurnEnded; the work has to be in before. Recommended `[inferred]`: the runner brings in first and only then reports the turn's end or the message, or
  passes on the call that opens a child. No event is needed for it, since nobody decides anything by it, and a repeat changes nothing. If it fails, the message leaves all the same and says that the commits are not there.
- **A spawning agent in a container** sees a child's new commits after a `git fetch project` in its own container, which its runner runs before it hands over the child's message. One on the machine sees them at once.

**What it costs.** Accepted by the owner on 31 December:
- Commits are in the project when they are brought in, and no longer the moment they are made. The files of the worktree are seen live, as before.
- What was *staged* shows outside as merely changed. A rebase that was half done cannot be continued outside; the end says that there was one.
- **Tidying up outside can take what the agent still uses.** The agent borrows, so `git gc --prune=now` in the project could remove a commit that nothing there names any more. ctxloom keeps its `refs/ctxloom/in/` until no container that may use it lives. What remains: the person deletes
  a branch of her own that an agent uses and prunes at once; by itself git waits two weeks.

**Still possible inside:** a misled agent can spoil its own repository and its own branch, and nothing else: no other branch, no stash entry of the person's and nothing that the project keeps. It can also **read the project's version control settings**, with a password that stands in them, such as in the address of a remote. Each start warns of one and names the remote, never the value. What remains outside is git's own reading of a bundle, as with a fetch from a stranger's server.

What follows from the protected files:
- Changing to a branch, or merging one, in which a protected file differs fails inside. The person does that outside.
- An agent can still **commit** a changed protected file, because git can do that without touching the directory. Nothing outside uses it until it is in
  the directory that the person works in. Roles, profiles and settings are always read from there, never from a worktree. Whoever merges an
  agent's branch looks at it first, as with any other code.
- Other files that run something outside, such as a makefile, an editor's tasks or a dev container's start commands, stay writable. They are the
  project's code. So are the files of the hook managers (lefthook, husky, pre-commit): a protected hook often calls one of them, which reads its
  commands from a file that the agent can change. **Not protected; accepted and documented**, in this design and where users read about containers.
- Protected files at the worktree's root are mounted one by one. If somebody replaces one **outside** while the agent runs, by writing a new file and
  moving it over the old, Linux drops the mount and the running container can write the file. This is rare now: nobody outside works in the agent's
  worktree, and version control's directory is mounted whole. Accepted `[inferred]`, with no restart.
- Version control keeps the person's own files too. A stand-in that lies in place of a missing protected file would be taken by `git add -A`, so ctxloom
  excludes the stand-ins in the agent's own repository. A real new file of that name has to come by an ask.

### Repositories inside the project
An agent can make a repository in a subdirectory, with a configuration and hooks of its own, and `git status` outside would run what stands there.
**ctxloom's own calls of version control run no hook, no file watcher and no filter that comes from a project.** For what the person runs there it is
an accepted cost, written down where users read about containers.

### How a change is asked for
1. The agent's edit fails. From a file tool, the refusal says what to do; from a shell command only the system's "read-only" appears, so the agent is
   told at its launch as well `[inferred]`.
2. A child tells its spawning worker. A spawning worker, or the agent of any worker of a person's own, asks with a tool of ctxloom's, giving the new text and
   the reason.
3. The person finds it in the inbox, with the difference between old and new. The agent does not wait; it is told the answer in a message
   `[inferred]`.
4. On a yes, ctxloom writes exactly that, outside the container and whether or not a run lives (Workers, `worker-files`), into the worker's worktree, onto its branch, and it counts when the branch is merged. A changed role has
   no effect before that. If the file has changed since, nothing is written and the agent is told to ask again.

This goes through the inbox also when the person sits at that agent's terminal: a question on the agent's own screen could be answered by the program
itself when its prompts are off.

## A one-off request in a container
```
$ ctxloom run developer --one-shot "Add a test for the parser and commit it"
developer: podman, plan token, whole internet
worktree: branch ctxloom/swift-otter, from commit 493e40e4
not included: 3 files that are not committed
mounted: ltk, reprise, taskloom; for taskloom ~/.taskloom/projects/high-tight-gulf (writable)
... the answer ...
kept: branch ctxloom/swift-otter in ~/.ctxloom-next/trees/swift-otter, 1 commit
```
Everything else that the command says goes to standard error; the runner's technical lines go into the run's log (RUN-TERMINAL-005). The exit code is that of a one-off request on the host.

1. **Check.** Before anything is made: the container runtime, the image, the proxy's program, the token, which is taken from the command's environment as on the host, and the role itself. Everything that is missing is
   named at once, with what to do. Nothing is built or fetched; at a terminal the build of the image is offered.
2. **Read.** The role, the library and the trust are those of the directory where the person is, not of the worktree. The companions are asked there.
3. **Make.** The session and the run, as on the host; then the worktree from the last commit, the agent's own repository, the closed network and the proxy.
4. **Start.** The agent's program starts in the container, with the guidance in its system prompt and the request on its input, as on the host. The program's settings hold the
   role's permissions.
5. **Work.** In the first layer nobody is asked: what the permissions do not allow is declined at once. A role with its prompts off needs no leave in a container.
6. **End.** The answer goes out. Container, proxy, network and home go. What the agent committed is brought in (see "Version control"), and its repository goes. The worktree goes, and its branch with it, if nothing changed in it and nothing was
   committed; else both stay, and the command names the branch and the directory. A file that version control ignores counts as at a worker's close (Workers): a small one outside the
   build directories is a change; build output and larger ones are not.

Closing the command or pressing Ctrl-C ends the container, by its name. What a killed command left is cleared by the next start, which finds it by ctxloom's label,
and brings in what was committed.

## A person's own worker in a container
`ctxloom run planner` is the runner, as it is on the host. The person sees the agent's screen and nothing of the container.

1. Everything is checked first, and everything that is missing is said at once: a container runtime that answers, the image, the login, the proxy, the
   directories that the settings add.
2. The worker is recorded and its worktree is made on a branch of its own from the last commit. Then the run is recorded, the container is created with that worktree, and the
   person's terminal is connected to the program in it.
3. Every key goes to the agent, and a changed window size too. (Container runtimes keep a key combination for leaving a container; ctxloom turns it
   off.)
4. When the agent exits or the terminal is closed, the container goes too (RUN-LIFE-004, RUN-PLACE-006). `ctxloom worker resume` makes a new one.

What the program does with the person's desktop does not work inside, such as pasting a picture or opening a browser `[inferred]`.

The worker does not work in the directory that the person works in: in that directory git could not even `add`, since the index lies in version control's directory,
which is read-only. The worker works in its worktree, merges the branches of its children there, and the person takes the result from its branch.
Accepted: an editor that is open on the person's directory shows no change until the person has merged, and what is unsaved in that editor is not in the
worktree.

### Starting children from inside
Nothing is needed in the container for it. The agent uses ctxloom's tool; the call goes to its runner and on to the daemon, which starts the child's
runner **outside**. The child gets a container of its own, beside its spawning worker's and not within it.

- A spawning worker in a container sees the child's branch in the project's version control, once it is brought in and fetched, but not the child's directory. It merges its children's
  branches in its own worktree, and the person takes the result from the spawning worker's branch.
- A child may not be less contained than its spawning worker without the person's yes. Less contained means for now: on the host. A
  child in a container that reaches more than its spawning worker needs no yes.
- Tidying up inside (`git worktree prune`) touches no child's worktree: the agent's own repository knows none, and the project's is read-only.

### A child on the host
An agent on the host is not contained, and an agent in a container that starts one is asked about it, with the person's yes for that child.

- **The yes holds for the worker until somebody stops it.** It goes on after a crash and after an upgrade. After a stop, the next start needs a new yes.
  Such a child may start others on the host, as any agent there `[inferred]`.
- **Accepted: an agent on the host cannot be contained.** The program of such a child reads the settings in its directory as they stand, hooks included, in
  a worktree that a contained agent may have filled. The ask says so in plain words; it does not list the files that differ.

## The worktree
Every agent in a container works in a worktree, orchestrators and the person's own workers too, on a branch of its own that starts at the last commit (a
child's: at the commit its spawning worker is on). It has that worktree, a repository of its own and the project's version control to read, with all branches, as above. It does not have the directory
that the person works in, so files that were never handed to version control stay out of its reach. What was once staged or stashed is **in** version
control, and the agent can read it. Where a worktree starts and what becomes of it is in WORKER-TREE-001 and -002; ctxloom makes it outside, as a
worktree of the project's. The worktree of a one-off request starts at the last commit, and what becomes of it is told above.

A role that says "same directory" (Workers says from when it can) gives a contained child its spawning worker's worktree, which the two then share. A project without version control, or
without a commit, allows no worktree at all: the start in a container is refused, and the refusal names the commands that make a repository and a first
commit.

## The login
A child in a container gets a token from the daemon's environment. Which one is the person's choice for each role: the token of their plan unless the role
says otherwise, or an API key, whose spending the provider can limit. The start says which one goes in. For Claude Code the person makes the plan's token
with `claude setup-token`. The program's login file never enters a container. For a person's own worker the token is taken from the terminal's environment, else from the daemon's; for a one-off request, from the environment of the command. Without a token every
start in a container of a program that has to log in is refused, and the refusal says how to make one.

**The agent can read the token**, and while the internet is open it can send it to any site. Whoever has it can use the plan, or spend the money of the API key,
until the person withdraws it. What limits that: a token made only for this, a limit on spending, and a list of sites. A new token does not end the
old one, so users read beside the setup that the old one has to be withdrawn.

opencode takes its login from the variables of its provider, or all of it as one text in `OPENCODE_AUTH_CONTENT`; the role names which variable `[inferred]`. A
local model needs no login, but its port opened in the user's settings. A plan whose login the program renews in its login file, such as ChatGPT's, cannot be used
in a container; the refusal names an API key instead `[inferred]`.

## The way out
Each run has a **closed network** of its own, which leads nowhere. On it are two containers and nothing else: the agent's and that of a **proxy**. Only the proxy's has
a second network, which leads out. The proxy connects for the agent, refuses what is not allowed, and writes down each connection. The wall is the closed
network and not the proxy: if the proxy is gone, the agent reaches nothing. Tried with docker and podman, both without administrator's rights, against the
machine under 23 names and addresses: none answered. With the proxy's refusal of private addresses taken away 5 of them answered on docker and 6 on podman; the others
prove nothing about that refusal. A name that changes where it points, and a change of the machine's addresses during a run, are not tried yet.

- **Never reached:** the machine, every private network, other runs and their proxies. A closed network still has an address of the runtime's own on it, and what
  listens beside that could be reached; so ctxloom has the runtime leave that address out, and turns IPv6 off in both containers.
- **Public addresses of the machine itself** look like any site. ctxloom reads them from the machine's network cards at each start and has the proxy refuse
  them; when they change during a run, the proxy is started anew with the new list, and the run goes on. That of a router is not on the machine; the user can name it in their settings
  `[inferred]`. A company's network that uses public addresses, such as one behind a VPN, looks like any site too, and is named in the same place `[inferred]`. Sites that have only
  IPv6 are not reached.
- **A list of sites**, for a project or a role, only in the user's own settings. Without one the whole internet is open. When a project and a role both have a list, a
  site has to stand in both `[inferred]`.
- **The proxy's container** has no login, no project and no opening to the runner; it is read-only, without rights, with an empty environment and with limits. It listens
  on the closed network only.
- **What does not work inside:** programs that know no proxy, and looking up names by themselves. git over ssh needs a helper. Programs on Node are told of the proxy by a
  variable of their own, which ctxloom sets.
- **A start does not attack the wall.** It checks that what it needs is there, and ctxloom has no command that tries the wall. That the wall holds is shown by ctxloom's own tests, against a
  container started as for any run: private addresses, the machine's services, other containers, and writing to the protected files and anywhere in the
  project's version control directory.
- **It all goes together.** Proxy and networks are made and removed with the run, and carry its label, by which the runner that settles a lost run finds what a dead one left and
  removes it. While the runtime does not answer, nothing is started.
- **A proxy that dies is started again**, and the run goes on. Until it is there the agent reaches nothing. How the agent's program gets on meanwhile, and whether it connects again, is its own
  affair; if it fails, that is an end like any other. After 3 failed starts in a row ctxloom gives up and says so, with the reason. It does not end the run for it: the agent
  is without a connection, and ends as it ends.
- **What stays of the connections is the proxy's own log**, as the proxy writes it. It is kept beside the run's record and goes with it. ctxloom does not translate it and has no
  command for it. An agent in a container cannot reach it, as it cannot reach the record.

### The proxy
**smokescreen**, of Stripe. ctxloom takes the released program, version 1.0.1, fixed by its checksum; its certificate of origin was verified, and the one for Linux on amd64 equals,
byte for byte, a build of the source that was read. The one for ARM is another file, and is compared in the same way before it is taken. Any other file is refused. `ctxloom container
build` fetches it; a start fetches nothing. ctxloom writes its settings for each run from the user's own; nobody writes them by hand, and
nothing in the project is read for them, nor anything of the daemon's environment, where a variable could name another proxy. Encrypted traffic stays closed to it, but for the first gap below. A later version is taken after its differences have been read and the
attacks on the wall have been repeated.

**Which proxy is used is a setting of the user's own**, for the machine, not of a project or a role; smokescreen if nothing is set. Each proxy has an adapter. ctxloom gives it
the addresses to refuse, the sites, the place in the closed network and the limits; it gives back the proxy's settings, how to start it, when it is ready, what it cannot do, and what it needs in the agent's container. That can be two things only: a public certificate, and a placeholder in place of the token.
smokescreen needs neither. What only one proxy understands stands in the settings under its name, and its adapter alone reads it. What
is asked for and cannot be done refuses the start, by name.

**What smokescreen leaves open.** None of it lets an agent reach the machine or a private network. Accepted:

| Gap | What it means |
|---|---|
| A program that asks it for an encrypted site without the usual tunnel has it open the encryption, and it does not check the certificate | such a program could give its login to somebody in between. Claude Code, git and curl use the tunnel |
| It writes "allowed" before it has tried to connect | that it then failed, or that there were too many at once, stands in a second line of its log; whoever reads it needs both |
| At an allowed site every port is open | a list limits the sites, not what is done there |
| The real address stands only in the line that closes a connection | of a connection that is open or was cut by a crash, only the name is known |
| An unencrypted request is logged when it ends | until then its log does not show it, and never if the proxy is killed before; how much went each way is not said |
| Very long names of sites cost it time | an agent can slow its own proxy, nobody else's. The makers have mended it and not released it |

## The image
The container is made from the project's dev container if there is one, else from an image that ctxloom brings; the project's settings can choose the
latter. Only the image is taken from the dev container: mounts, options for the container runtime and commands that it would run on the machine are left
out, and the build says so. The dev container of a project that is not trusted is held back: the container is made from ctxloom's own image, and the build names what was held back. The tools may stand there as a Dockerfile or as the name of an image; a dev container that says them in another way, such as several services, is
refused, naming what was found `[inferred]`. An agent can change the dev container's files, and so the tools of later containers. The agent's program is laid on top. `ctxloom container build` makes the image. A start never builds or fetches one: if it is missing, the
start is refused and names the command. At a terminal ctxloom offers to build it at once. For a child, which exists by then, the user is told, not only the spawning agent: the inbox and the list of workers say that
the image is missing and which command builds it. The child stays, not started, with its task and its worktree; a resume starts it. The same holds for anything else that is missing at a child's start `[inferred]`. An image that is older than ctxloom is used, and the start says so.

Podman and docker hold the same wall, both without administrator's rights and with the same list of system calls. When both are there, podman is preferred. Docker with administrator's rights is tried first, by ctxloom's own tests, and then
allowed; until then it is refused. A runtime that is not supported is refused `[inferred]`. The refusal says why.

## Relies on
- **Runs** for creating the container for one run, removing it and finding a leftover one. **Sessions** for the decision to launch. **Workers** for worktrees'
  place in a worker's life: where one starts, "same directory", and what becomes of it at a close.
- **Asks** for the person's yes to a changed protected file and to a less contained child.
- **Library** for asking the companions, and for what their document holds.
- **Agents** for the list of protected files of each program, the places of its conversation and memory, what a hook's own failure means, its login variable, how it is told of a proxy and which sites it needs.
- **Settings and trust** for reading the user's settings, and for holding back what an untrusted project says.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| A child that would be less contained than the agent that starts it | Starts only when the person agrees to that child (confirmed by the owner on 30 December: "it's an escape") | Refused always; left to the role | Some work needs the machine, and the person can judge it. Accepted: declined at night, when nobody answers, and a hurried yes opens the wall |
| Whom an agent in a container may write to | Its spawning worker, its own children, and whoever wrote to it first | Any agent | A misled agent should not be able to talk to every agent on the machine. Accepted: it cannot begin a talk with another project's agent; its spawning worker passes that on |
| How ctxloom's tools get out of a container | Through its runner, by the same opening as its hooks | A second opening, to the daemon | One opening and one key, and the daemon never listens to a container |
| What may add a directory to a container | Only the user's own settings, for each project | The project's files | A project could open its own wall |
| Who may open a port of the machine to a container | Only the user's own settings, for each project | The role, as today | Ports belong to a machine and its user. A project could also open one later, unseen. Accepted: the entry moves out of the role |
| Showing ctxloom's own directory inside | Only with a flag at the start, off by default, which ctxloom's own `just` recipes give | Never; a setting, as today | Developing ctxloom needs it, and nobody else does. Accepted: an exception to the strictest rule; such an agent can change any worker's record |
| A child whose permission prompts are off, outside a container | Refused, unless a setting allows it; the setting is off by default, and each such start says so. **Only until containers are there**; the moment is asked again | Refused always; allowed always | Without containers a child could do little by itself at night. Accepted: an exception to the goal, which has to go again |
| When a role's prompts are off, for a program that allows by default | When a shell command or an edit that the role does not name would run without asking | Only when the role says so in a word | A role that says nothing would act unasked (Agents) |
| A role that allows a whole tool, such as all of Bash, on the host | Left to the role, without a notice | Refused like prompts that are off; a notice at the start | It is the program's own setting, and the person writes the role. Accepted: the setting for prompts protects less than its name says |
| How much of the project an agent in a container may change | Nearly everything in its worktree; not `.ctxloom`, the assistants' settings, and the project's version control directory, which is read-only as a whole | The project's own directory, with `.git` mounted onto itself; version control's directory with `objects`, `refs` and `logs` writable | The project is what the agent is there for. A misled agent can spoil its own branch and nothing else that the project keeps |
| What an agent in a container sees of the project | Its worktree, and the project's version control, to read | The directory the person works in as well, read-only | Uncommitted work and ignored files, such as secrets, stay outside. Accepted: something it needs that is not in version control has to be added in the settings |
| How the agent's program logs in inside a container | With a token made for it, from the daemon's environment; without one the start is refused, saying how to make it | The program's login file, read-only; a proxy that puts the login in outside | The file holds more than a token, and a login that cannot be renewed ends a long run. Such a proxy has to open the encrypted traffic. Accepted: one step to set up, and the agent can read the token and send it away |
| Which token goes in | The person's choice for each role, the plan's token by default; the start says which | API keys only; the plan's token only | An API key can have a limit in money, and the plan is paid for already. Accepted: whoever takes the plan's token can use the plan until it is withdrawn |
| Where the token is to be seen while the box lives | Nowhere that the runtime keeps: the values are not given to it. The box's first process (`sh -c`, a script of ctxloom's with no value in it) reads them from the box's input, before the request, puts them in its own environment and becomes the program; a box whose input ends before them does not run its program. So `podman inspect`, the runtime's storage (`config.json` of the box, its database), its argument lists and its logs hold none, and no layer. Found on real podman 5.4: `--env-file=/dev/stdin` and `--env` both left the value in `inspect` and in `config.json` of the box for as long as the box exists, and after a kill until the next start | A secret of the runtime (kept on a disk); `--preserve-fds` (only `run` has it, not `create` and `start`, which this start is made of) | What stays: the person's own user can read the program's environment in `/proc` as they can read its memory; a program that is not Debian-like with a `sh` in its image is not started. Accepted `[inferred]` |
| A role that does not say where its agent runs | Refused, naming both places | A container; the host, as today | Neither place is chosen by accident. Accepted: a role without the entry has to be edited once |
| How a companion that keeps data outside the project works in a container | It says itself, at each start, which directories it needs, as finished paths and writable or not, and which variables | The user adds its directory in their settings, by the companion's documentation; paths with places that ctxloom fills in; knowledge of particular companions in ctxloom; no companions inside | It has to work and must not be special. Accepted: whatever is writable can be changed from inside |
| Who agrees to the directories that a companion asks for | The user, by registering it in her own settings; each start lists what was mounted. For one that only a trusted project registers they are named as not mounted. ctxloom's own directory, what lies in it and above it is refused by name, and the start goes on without | A yes of the person's to each directory; the project's registering as well | She has registered it for its hooks and servers already, and a project must not open its own wall. What follows: a newer version of a companion can ask for more, which the next start lists |
| A companion's hook or server whose program is not in the container | The start says so; for a hook with `on_failure: deny` it is refused | Refused always; said only | Such a hook is a guard, and a guard is not lost unseen |
| Which image a container is made from | The project's dev container, else one that ctxloom brings; the project can choose the latter. A Dockerfile or the name of an image is taken, anything else refused by name `[inferred]` | Always ctxloom's; only a Dockerfile; all of it, through a program that runs the project's commands | The project's tools are there already |
| An image that is missing at a start | Refused, naming the command that builds it; at a terminal ctxloom offers to run it. Never built or fetched unasked | Built at the start | A start would take minutes without a word. Accepted: one more step the first time |
| A child whose image is missing | It stays, not started, with its task; the user and the spawning agent are told what is missing and how to mend it. The owner, 30 December | The child is closed again | Nothing is given twice. Accepted: a child that cannot run stands in the list until somebody acts |
| Downloaded packages | A directory for each worker; the user can put her own in its place. The owner, 30 December | One for each project; the user's own, read-only; none | No worker can plant a package for another. Accepted: each worker's first start fetches everything, and the disk fills with the number of workers |
| An image that is older than ctxloom | Used, and the start says so | Refused | An upgrade in the evening must not cost the night. Accepted: agents may run an older program for a while |
| How the directories of protected files are kept in place | The assistants' directories mounted onto themselves; the project's version control directory mounted read-only as a whole, and the worktree's `.git` file read-only | `.git` mounted onto itself; accepting that they can be renamed; other users and permissions | A read-only directory cannot be renamed, whatever is written to it outside, and no list of git's inner files has to be followed. Accepted: empty stand-ins for the assistants' files can show for a while |
| Where an agent in a container commits | Into a repository of its own that borrows the project's history, beside a real worktree of the project. Git outside never runs in it | The project's version control, shared, with `objects`, `refs` and `logs` writable; a full clone | The owner, 31 December: "Yes, build it this way". What a shared directory lets an agent plant for git outside is an open list, and each look for it was one more hole; git's own rule is not to trust such a repository in place, and Docker's sandboxes do the same. The worktree stays the project's, so uncommitted work is seen live. Against the full clone: 11 s and the project's size again. Accepted: commits come later, staged work shows as changed, and `git gc --prune=now` outside can take what an agent borrows |
| How its work comes into the project | A second container without a network writes a bundle; git checks it in a throwaway repository, and only what passes goes into the project | Git outside reading the agent's repository; a fetch straight into the project; a program that looks for planted things | What the agent wrote is read as one stream by git's own means. Hosts of repositories check what comes in likewise, and keep a push apart until it is checked. A refused fetch can leave pieces in the project, hence the throwaway one. Accepted: about a second more at each bring-in in a big project |
| When its work comes into the project | At the end of a turn, before a message of its leaves, before a child of its starts, and at its end or after a crash | At each commit | Whoever reads its word finds the commits. Accepted: a commit is not seen the moment it is made |
| What else the agent made in version control | Other branches and stash entries come along as `ctxloom/NAME-2` and so on, and their own names are said; tags are only named | Only its own branch | The owner, 31 December: "Branches and stashes come along". Nothing that it kept is lost, and it puts no name of its choice into the project |
| A history that does not come from the commit it started at | Brought in, and ctxloom says so | Left in the agent's repository | Nothing is lost, and the person looks before she merges |
| What cannot be brought in | The agent's repository stays and is named, and the next start tries again | Deleted; opened by git outside all the same | Nothing that was committed is lost, and nothing unchecked comes in. Accepted: it takes up disk until it is dealt with |
| A project without version control, or without a commit | The start in a container is refused, naming the commands that make a repository and a first commit | The project's directory itself, writable; a start on the host | No worktree is possible, and the person's directory is not given to a contained agent. Accepted: one step before the first start |
| Where an approved change to a protected file is written | Into the worker's worktree, onto its branch; it counts when the branch is merged | Into the directory that the person works in, where it counts at once | That directory may hold edits of the person's own. Accepted: a changed role has no effect before the merge |
| Who has a worktree | Every agent in a container, orchestrators and the person's own workers too, on a branch of its own from the last commit, a child's from the commit its spawning worker is on; a spawning worker merges its children's branches there and the person takes the result | The person's own directory for the person's own workers | In that directory git could not even `add`, because the index lies in the project's version control directory. Accepted: the person's open editor shows no change, and unsaved work in it is not in the worktree |
| A protected file at the worktree's root that somebody replaces outside while the agent runs | Not watched; an accepted cost `[inferred]` | The runner watches these files and restarts the run in a new container | It is rare now: nobody works in the agent's worktree, and version control's directory is mounted whole. Accepted: a short time in which the file is open |
| Repositories inside the project | ctxloom's own calls of version control run no hook, no file watcher and no filter that comes from a project; for what the person runs there, an accepted cost, written down | Looking for such repositories after each turn and warning | Nothing of ctxloom's runs what the agent wrote. Accepted: `git status` that the person runs inside one runs what it holds |
| The hook managers' files (lefthook, husky, pre-commit) | Not protected; accepted and documented, in this design and where users read about containers | Protected like the hooks that call them | Changing them would need a yes each time, and they are the project's code like a makefile. Accepted: a hook that the person's commit starts may run what the agent wrote there |
| A child on the host that a contained agent started | Reads the settings in its directory as they stand. Accepted: agents on the host cannot be contained; the ask says so in plain words | The ask names each protected file that differs; the child gets the person's versions of these files | Nothing on the host can be held back from an agent that runs as the user. Accepted: the person's yes covers it |
| How long the yes for a child on the host lasts | For the worker, until somebody stops it; it goes on after a crash or an upgrade, and after a stop the next start needs a new yes | A yes for each run | Such a child crashes at night; a new yes would end the work. Accepted: one yes can last for days |
| An added directory that opens a great deal | Allowed, with a warning that names what it opens, also a parent of the project and the home with logins in it | Hiding login files like ctxloom's directory and refusing a directory that holds the project | It is the user's own setting. Accepted: the agent can then read the keys, and write the project's protected files through a writable parent |
| ctxloom's own requests to a model, such as titles | Run without tools | With tools, as an agent's | They read what a contained agent wrote. Accepted: none known |
| What a transcript shows of an agent's terminal signs | A transcript is shown without control signs; the live screen is left as it is | Stripped on the live screen too | The programs use the signs for copying. Accepted: a misled agent can put a command into the clipboard |
| Empty stand-ins and version control inside | ctxloom excludes them from version control in that container | Left to the agent | `git add -A` would commit them. Accepted: a real new file of that name has to come by an ask |
| What "less contained" compares | Only the host with a container. **For now**; it may be reworked | Also the directories, ports and projects that are reached | Simple, and work across projects goes on at night. Accepted: a spawning worker can reach, through a child, every project that the user trusts |
| Companions' programs in a container | Every registered one is mounted, read-only, but for those that the user has left out for the role | Installed in the image; only certain ones | The same version inside and outside, and none is special. Accepted: a companion has to be built so that it runs in any image |
| A login for a person's own worker in a container | As for a child: a token, or the start is refused | Starting, and logging in there | One rule, and the full login never lies inside. Accepted: one step before the first worker |
| Git's name and keys | The name and e-mail address, no keys | The keys as well; neither | A misled agent could push wherever the user can. Accepted: nothing is pushed at night unless a role has a token for it |
| Which container runtime | Podman and docker, with the same wall; podman alone in the first layer. Podman before docker, both without administrator's rights; docker with them is tried first and then allowed; never the weaker one in place of the stronger | Podman alone for good; a setting only | Many people have docker. Rootless is the stronger wall |
| How strong the wall around an agent is | A container, which shares the machine's kernel | A virtual machine for each agent, as Docker's sandboxes have it | The owner, 31 December: "we are going to want to avoid a full vm. the shared kernel is acceptable". Accepted: a fault in the kernel can let an agent out |
| Which system calls a container may make | Those on Docker's list, in every container of ctxloom's, podman's too. The owner, 31 December: "All four, half the memory" | Each runtime's own list; one that ctxloom writes | Podman's own list is wider and lets two faults through that Docker's stops; a list of ctxloom's would have to be kept up. Accepted: a browser's own sandbox and containers do not run inside, and about half of the kernel's faults are stopped by no such list, so the kernel must be kept up to date |
| How much memory a container has | Half of the machine's, or what the user's own settings say; at the limit a program inside is ended. Processes as the runtime has them | No limit, as the runtimes have it; a fixed size | One build could bring down the whole machine, the daemon with it; a fixed size fits no two machines. Accepted: a large build can fail inside that would pass outside |
| What lies in a temporary directory at the start | Nothing | What the image has there, as podman does by itself | A runtime's fault uses that copying to write outside. Accepted: what an image puts there is not found |
| A password in the project's version control settings | The start warns, naming the remote and never the value | Nothing said; the settings hidden; the start refused | The agent can read them, and the person can move the password elsewhere. Hidden, version control inside would lack what it needs. Accepted: who does not act on the warning leaves it readable |
| How an added directory is mounted | Read-only, unless its entry says otherwise | Writable | The safe one is what one gets by saying nothing |
| What of the network an agent in a container reaches | The internet, or a list of sites for a project or a role from the user's own settings; never the machine or a private network | The local network as well; closed, with a list for everybody | The programs need the internet, and hardly ever the local network, where other machines trust their neighbours. Accepted: it can send out what it can read, its token included; a server in the local network is not reached |
| How an agent in a container reaches the internet | Through a proxy in a container of its own, on a closed network made for the run | No network, and a socket file to a proxy on the machine; the runtime's own network with rules; a filter that ctxloom writes | It holds on docker and podman alike, with what they bring, and if the proxy fails nothing is reached. Accepted: programs that know no proxy have no network; a start takes about a second more |
| What follows for a run when its proxy dies, or the machine gets another public address | Only the proxy is started again, with the list as it is now; after 3 failed starts in a row ctxloom gives up and says so, and the run is not ended for it. What the agent's program does when the network beneath it changes is not ctxloom's concern | The run ends and goes on | Nothing has to be known of any program. Accepted: open connections break, and the agent adapts or fails |
| Which proxy | smokescreen, with strict settings and nothing of ctxloom's around it. It is a setting of the user's own; an adapter for each | iron-proxy, the likely second one: it keeps the login outside the agent's container and logs each request, but it opens the encrypted traffic and so holds the login itself; one written by ctxloom | It is enough for the wall, and leaves encrypted traffic closed. Accepted: the gaps named under "The proxy", and that the token is inside |
| Which file of smokescreen | The makers' released version 1.0.1, fixed by checksum, its origin verified, and compared once with a build of the source that was read, for each kind of processor | A build of ctxloom's own, in a repository of its own | The two are equal byte for byte on amd64, and nothing has to be kept up. Accepted: a mended version is waited for |
| Where the daemon and the runner are | On the machine, always, also for an orchestrator in a container; the runner is reached by a socket file mounted into the agent's container | In the container; through the proxy, with an exception for the machine | Nothing on the agent's network leads to them, and the proxy needs no exception |
| Services of the machine that listen on every address | Closed off too | Left open | They could be reached at the machine's address in the local network |
| What stays of where an agent connected | Only the proxy's own log, as the proxy writes it, beside the run's record and gone with it; no command for it | A record in ctxloom's own words for every proxy, with a command, whose failure ends the run; events of the daemon's; measures that the proxy sends | Nothing has to be translated or watched. What follows: another proxy writes another log, and it shows where, not what was sent |
| Where it is shown that the wall holds | In ctxloom's own tests; a start checks only that what it needs is there | A command `container check` that makes every attack; a few attacks at each start | Attacks belong in testing and not in the program that people use. What follows: a start does not notice a runtime whose wall has a hole |
| Where a one-off request in a container works | In a worktree of its own from the last commit. It goes with its branch if nothing changed in it and nothing was committed; else both stay, and the command names them | The person's own directory; a worktree that always stays | As for every agent in a container. What follows: what is not committed is not in it, which the start says |
| What of a home stays from run to run | A worker's conversation and memory; the adapter of the agent's program names the places. A one-off request keeps neither | Nothing; the whole home | A session has to be resumed, and each program keeps these in places of its own |
| Rights inside a container | None of an administrator's, and never the container runtime. The runtime may call the agent the administrator inside, if that name has no right | A setting for more; only runtimes that make it an ordinary user | There is no use that is worth the machine. With docker the name is what gives the files to the user, and nothing of ctxloom's is needed for it. Accepted: a few programs refuse to run under that name |
| What an agent in a container may read of other workers | Its own record and its children's | All workers, as on the host | What other projects talk about is not its business |

## Open Questions & Future Decisions
- **When does the setting go that allows prompts off outside a container (ISO-PROMPTS)?** That it goes is decided. After the person's own workers run in containers is recommended; the owner is
  asked before it is taken out.
- **What if the person commits on an agent's branch meanwhile?** Then it no longer stands where it was last brought in. Recommended `[inferred]`: her commits stay, and the agent's work comes in beside them, as another branch, which ctxloom names.
- **Commits in a submodule** lie in a repository of their own, which is not brought in. Recommended `[inferred]`: ctxloom says so, and the agent's repository stays.
- **A child that shares its spawning worker's worktree** ("same directory"): recommended `[inferred]`: it shares that one's repository too, and the one branch is brought in.
- **How does the person get rid of a repository that can never be brought in?** Each start tries again and says so. No command is planned for it yet.
- **What counts as a password in version control's settings?** Recommended `[inferred]`: a password in an address, and a header that logs in; then the setting is named. A name alone in an address could be a token too: it is said as "may be one".
- **A machine whose runtime cannot hold a limit on memory**, as an older system without administrator's rights. Recommended `[inferred]`: the start goes on and says so.
- **Where do each program's conversation and memory lie**, so that they can stay while the rest of the home goes? Agents has the question.

To be tried before it is built: cargo, node, git and each agent's program with Docker's list of system calls, and that podman takes it as it is; what the throwaway repository costs with a big project; switching, merging, rebasing and submodules in the agent's own repository, docker and other versions of git; whether a planted bundle is refused by the
git that is there; whether each agent's program starts with all protected files and stand-ins read-only, opencode at a terminal too, and works for hours
through the proxy with a real login. For the first layer: that Claude Code without ctxloom's tool for permissions declines by itself and does not hang; which variables the
images set beyond those that ctxloom allows; and that taskloom's store can be written from inside and outside at once.

Later: a proxy of ctxloom's family, a program of its own, with rules like a firewall's and a part for each agent's program that keeps the login outside (planned only, nothing decided); iron-proxy as a second proxy, which would keep the login outside and give the login a second way; the daemon in a dev container, starting agents' containers beside its own; docker with
administrator's rights and other runtimes; macOS and Windows, where containers run in a virtual machine, a socket file may not cross into it, and an agent may reach more of the
machine's services.

**Agents on another computer**, later too: the runner goes there with its agent, and there it is a full checkout in place of a worktree. The owner, 31 December: "we're not making this change now". Nothing of it is built.
