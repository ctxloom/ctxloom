---
parent: high-level-design
prefix: LIB
---
# Library

`[inferred]` marks what the owner has not confirmed. Today's library behaves mostly as wanted. What is marked here is therefore how it behaves today,
read from the code and tried by today's scenarios; it waits for the owner's word. Only the decisions below differ from today.

## Purpose
What guidance there is, how a profile puts it together, and how it is edited. The library is files, and this part decides how they are read and
written. It does **not** decide where a bundle came from and which version is pinned (Dependencies), what is held back in a project that is not
trusted, where a setting or a secret lives (Settings and trust), how the text gets into one program's form (Agents), or when a running agent is told
of a change (Runs).

## What is in it
| Thing | What it is | Where |
|---|---|---|
| **Item** | a fragment (a text), a command, a skill, an MCP server or a hook | a file in its bundle; a skill is a directory |
| **Bundle** | a package of items | a directory with a `bundle.yaml` |
| **Profile** | a choice of bundles, single items and other profiles | a file in a bundle, mostly the project's own |
| **Role** | an agent with its settings and its profiles | under `agents:` in the configuration, in the project's file or the user's |

A bundle comes from one of four places: the project itself, a pull from elsewhere, a companion, or ctxloom, which brings one of its own called
`ctxloom`. A project sees its own bundles and those it pulled; the bundles in the user's home count only outside of projects. ctxloom's own bundle cannot be changed; a bundle of the same name in the project takes its place. Fragments, commands, skills and servers
can be listed, shown as they stand in their files, and found by name; fragments and skills also by tag.

## From files to what a run is given
```mermaid
flowchart LR
  role[Role] --> profiles[Its profiles,<br/>and their parents]
  profiles --> bundles[(Bundles: the project's, pulled,<br/>ctxloom's own, a companion's)]
  companions[Registered companions,<br/>asked at each launch,<br/>less those that the user's settings<br/>leave out for the role] --> bundles
  bundles --> all[All items, each once]
  all -->|less what is left out,<br/>in one order| loadout[Loadout: recorded, then given]
```
| Step | What happens |
|---|---|
| **Collect** | A profile gives everything its bundles hold, the single items that it names, the fragments with a tag that it names, and what its parents give. If it names single commands or skills, only those are given from its bundles, and that limits only the profile that names them: the commands of another profile's bundles in the role come as before. An item reached twice is given once. |
| **Leave out** | A profile leaves out only what it and its parents bring, a fragment or a server, without changing the bundle; what another profile of the role brings still arrives. A role leaves out for all its profiles, anything, hooks too, once today's program is gone; see below. |
| **Order** | One function sorts the chosen fragments: see "The order". |
| **Shorten** | A fragment or command can have a distilled form, a shorter text made by a model. It is given as long as it was made from the present text; otherwise the original is given, and that is said. |
| **Fill in** | `{{name}}` in a fragment is replaced by the profile's variable. A name without a value stays as it is written, and that is said `[inferred]`. |
| **Check** | A profile that names a fragment, a bundle or a parent that is not there, or that brings two servers of the same name, refuses the first start of a worker and says which. A worker that goes on starts without what is missing, says so, and the person's inbox has it. A single command or skill that is not there, a tag that nothing carries, and a companion that fails are said and refuse no start. A hook that says `on_failure: deny` and that the agent's program cannot carry refuses the start (AGENT-GUARD-001). |

In a project that is not trusted its servers, hooks, commands and skills are held back and named; a companion that the person registered herself is
given, since registering it is her consent. The tools that a profile denies (`deny_tools`) are written into the program's settings; if the program cannot take them, that is a
lost guard (Agents).

`ctxloom role show NAME` `[inferred: the command's name]` lists all this before anything is started: each item, where it comes from, what is left
out and why. Hooks and servers are listed by name with what they run, since they are what acts on the machine.

Every fragment is given at the start. A **premise** in a fragment's file, such as "when cutting a release", is for today's program; here it is ignored.

## The order
**One function sorts the chosen fragments.** It is handed in where the texts are put together, so that another can take its place. There is no setting for
it, and neither the role's listing nor the run's record names it `[inferred]`.

Fragments reached by tag come first, then single ones, then those of bundles, each group by name. There is no priority; one that a file sets is
ignored `[inferred]`.

## How a fragment is given
Each fragment stands in a block that carries its name: `<fragment name="testing">`, its text, `</fragment>`. The name is the short one where no other
fragment that is given has it, else the bundle's name stands before it: `house#testing` `[inferred: the form]`. An end mark `</fragment>` in the text
itself is escaped, so that it ends no block. In one conversation a name that a block has had goes to no other block. The name is there to be referred to: by a person, by another fragment, by an agent in a report.

## Companions
A companion is a program that the user has registered by name. `ctxloom-companion-acme` is registered as `acme`; `ltk`, `taskloom` and `reprise` are
called as they are `[inferred]`. When its bundle is needed, ctxloom runs `<program> loadout` and reads what it prints. Nothing is kept of it, except
in the record of the run that was given it.

**A companion is input like any other bundle.** It is one more source of bundles, behind the same interface as the project's, the pulled and the built-in
ones, in the same layers. Collecting, leaving out, single items, order, showing and recording do not know that a bundle came from a companion. There is
no second path for companions, as there is in today's program, which adds them after the leaving out.

**Which roles get a companion is said in the user's own settings of this machine**, by role. By default none is left out: every role gets every registered
companion. A single item of a companion is left out by the same mechanism as for any bundle, at the level of the user's own settings, by role; and since the
mechanism is one, a leave-out entry in a profile or a role works on a companion's item too, and an entry that finds nothing is no error `[inferred]`. A
project's shared settings may register a companion, once the project is trusted; they do not say which roles get it. `init` runs the companions to
register them, not to assign their bundles to profiles.

**What the document holds** that `<program> loadout` prints:

| Part | What it is | Used |
|---|---|---|
| **The bundle** | fragments, commands, servers and hooks, as in any bundle | at every start |
| **For the setup** | what `init` needs of it | once |
| **For containers** | the directories that the companion needs inside, each as a finished path and writable or not, and variables with their values | at every start in a container |

The companion works out the paths and values itself, for the project where it is asked; ctxloom fills in nothing. What is mounted of it, and what is refused, is told by Isolation
(ISO-WALL-005): directories are mounted only for a companion that the user registered in her own settings, and nothing for one that she has left out for the role.

- Its bundle is called `bin-companion-` and the program's name. No other bundle may have such a name.
- Every run is given the bundles of the registered companions that the user's settings do not leave out for its role. That setting stands in ctxloom-next's
  own settings, which today's program never reads, so it can be built at once. Where companions are registered stays the file that both programs use.
- If the program is missing, fails, or takes longer than 3 seconds, the run starts without its bundle and says so with a warning. It is never refused for it. In a container a start is refused
  when the program of a hook with `on_failure: deny` is not inside (ISO-GUARD-001).
- A program that is only installed, and not registered, is never run. A companion that the user has turned off brings nothing. A project's settings can
  register more companions, once it is trusted, and cannot take the user's away.

## Whose library a child reads
A child reads the library of the directory where its spawning worker was started, edits that are not committed included, and not the one in its own worktree. A
child of a child reads the same one `[inferred]`, and a child that is sent to another project reads that project's `[inferred]`. What a child changes
in the `.ctxloom` of its worktree counts only after the merge.

## Reading and writing
- **The files are the truth.** What is edited by hand counts at the next use. It does not matter whether the directory is under version control.
- **A command changes what it was told to, whole or not at all.** If the file has changed since the command read it, for example while an
  editor was open, nothing is written, and the command says so. What it means to do is kept beside the files, by ids and never as text, until it is done and on
  record; if the command is killed on the way, the next one that changes the library makes that good.
- **Removing says first what would go and who uses it**, and removes when told to with `--yes`. Importing over something that exists is refused unless
  told to. Without a terminal and without `--yes` it is refused, and the answer lists what would go. A bundle that is exported, moved or pushed arrives whole, and a
  move leaves the old place only once it has arrived; see "A bundle that travels".
- **ctxloom commits only in the home library that it created itself.** In a project the user commits. Such a commit holds the files that the command changed, and
  never a secrets file.
- **A secret is given on standard input only** `[inferred]`, never as an argument and never typed at a terminal, where it would be seen. It goes into the server's secrets file,
  which only the person can read and which is not committed; the server's own file names it.
- **A distilled form is made only when somebody asks for it by command** `[inferred]`, and written only if the text is still the one that the model was shown.
- **Each change is on record once**, whoever made it: which file, its old and new content id, and whether a command of ctxloom or somebody else
  changed it; never the text. A change by hand is noticed at the next read.

## The domain `library-changes`
What changed in a library, one stream for each library (its `.ctxloom` directory). Its aggregate lives in the daemon. This is as it is built, except where a row is marked.

**It decides:** whether a change is new, and who made it. **It holds in mind:** the content id of each file. It takes no command, since a file that has changed cannot be refused.

| Fact | From | Carries | Records |
|---|---|---|---|
| **BaselineLibrary** | the command that sees the library for the first time | all files with their content ids | LibraryBaselined, once |
| **RecordChange** | the command of ctxloom that made the change | the change's id; each file with its id before and after | ChangeRecorded, by ctxloom; first one by somebody else, if a file's id before is not the one on record `[inferred]`. The change's id is the id of the fact: sent again it records nothing |
| **ObserveLibrary** | a command that looks at the library | all files with their content ids; how far the record was when it looked `[inferred]` | ChangeRecorded, by somebody else, if anything differs |

| Event | Carries | What the fold does with it | Who acts on it |
|---|---|---|---|
| **LibraryBaselined** | all files with their ids, once | sets them | |
| **ChangeRecorded** | the change's id, by whom; only the files that changed, each with its id before and after; never a text | replaces the ids of those files | |

**Nothing goes out to another domain and nothing comes in from one.** It has no policy and no reactor.

## A bundle that travels
**Export** writes the bundle into one archive, a zip, never over a file that is there. The secrets file stays behind. The command names each secret that the bundle needs, and so does the
import, with the way to give it. What somebody wrote as an ordinary value into a server's file travels with it.

**Import** takes an archive for what it is: somebody else's data. It is checked whole before anything is written, and what is wrong with it is named. Refused are
`[inferred: the list and the bounds]`:

- a path that is absolute or leads out of the bundle, a link, a device, the same path twice, two names that differ only by upper and lower case;
- a file that can be run, unless its skill declares it so;
- a name that is kept for companions, more than one directory at the top, and what does not read as a bundle;
- what is damaged, encrypted, or no zip;
- more than 1,000 files, more than 30 MiB unpacked, counted while unpacking, an archive of more than 60 MiB, and a path of more than 255 bytes. These are fixed and no settings: a
  bundle is texts and small scripts, and whatever is larger is a mistake or an attack.

If the bundle brings a server, a hook, a command or a skill, the import shows them in the same words as `ctxloom project trust` and goes on only with the person's yes
`[inferred]`. A bundle of texts alone needs none. The project is not asked about again as a whole: its yes holds (Settings and trust).

**A move** goes to another project that has a library, and never over a bundle of that name. The bundle is written there, read back and compared, and only then taken away
here. If the move is killed on the way, the bundle is whole in one place or in both.

## While both programs exist
Both take the same lock (`state/locks/write.lock`) before they write and compare the file's content id under it, as today's program does; otherwise one could
overwrite the other's change. The new one never raises the files' format version, which today's would refuse; what the version of a
file cannot hold is refused, with the reason. Each keeps its own record of changes, so a
change by one is a change by somebody else to the other.

The new program and today's use the same files, and both write them. So the new one writes nothing that today's cannot read. Today's program refuses a
key that it does not know, so a new kind of entry has to wait. That holds for
leaving something out in a role: until then it is left out in the profile, and the role only shows what is given. `deny_tools` also stays in the profile
until then, and moves to the role afterwards. The user's setting of which roles get a companion does not wait: it stands in ctxloom-next's own
settings, which today's program never reads.

## Relies on
- **Sessions** for putting a start together by these rules (`start-maker`) and recording it. **Runs** for telling a running agent what changed. **Agents** for each program's form, and for naming what it cannot carry (AGENT-CARRY-001).
- **Dependencies** for pulled bundles. **Settings and trust** for reading the configuration and holding back what an untrusted project would run.
- **Isolation** where the agent is in a container: `.ctxloom` is read-only there, and a companion's program is mounted there, with the directories that it asks for if the user registered it herself.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| Which roles get a companion | Said in the user's own settings of this machine, by role, in ctxloom-next's own settings; none is left out by default. Shared files may register a companion, once the project is trusted, and never say which roles get it. `init` runs the companions to register them | Profiles name them, which was decided in the belief that profiles are local; into every run, past the roles | Profiles and a project's roles are shared, and whom a companion is for differs from machine to machine. Accepted: a profile does not show all that a run is given, and the role's listing does |
| The name of a companion's bundle | Computed: `bin-companion-{binary-name}` | The companion names it; one reserved bundle for all | Nothing to agree on, and unlikely to meet another bundle's name |
| Where that bundle is kept | Nowhere: it is asked of the program each time it is needed | A copy, renewed at a launch | It always fits the installed program. Accepted: an update that adds a hook brings it unseen; without the program there is no bundle |
| What it brings | Everything it holds, hooks and servers too, each shown in the role, which can leave any out | Guidance only | Registering a companion is the consent. For the directories that it asks for in a container only the user's own registering is (Isolation) |
| How a companion says what it needs in a container | In the document that it prints at each start: finished paths, writable or not, and variables, worked out by itself | Paths with places that ctxloom fills in; its documentation, by which the user adds a directory | ctxloom knows nothing special of any companion |
| A written or pulled bundle whose name begins with `bin-companion-` | Refused | Allowed | It could pass for a companion's and bring hooks. Accepted: whoever uses such a name must change it |
| The bundle of a program named `ctxloom-companion-<name>` | `bin-companion-<name>` | The full program name | The word stands there once |
| Which files the new program uses while both exist | Those of today's `ctxloom`, for reading, editing and pulling | Reading only; a library of its own | Moving over costs nothing and nothing exists twice. Accepted: until then no file may change in a way that today's program cannot read, and two programs write the same files |
| Where roles are kept | Under `agents:` in the configuration, where they are, and nowhere else. The JSON role files of ctxloom-next's own data directory are removed once companions reach the roles; nothing new rests on them | Files of their own in the library; both kinds for good | One place for both programs. Accepted: the old word stays until today's program goes |
| Where companions are registered | In the file that both programs use; a trusted project's shared settings may register one too. A registered companion whose program is missing is said with a warning, and the start goes on | A file of ctxloom-next's own | Today's program reads that file, and moving over costs nothing. Accepted: two programs read the registration |
| How companions enter the library | As input like any other bundle: one more source behind the same interface as the project's, pulled and built-in ones, so that collecting, leaving out, single items, order, showing and recording do not know it | A path of their own, as in today's program, which adds them after the leaving out | One mechanism for everything. Accepted: today's second path goes when today's program does |
| Leaving out a single item of a companion | By the same mechanism as for any bundle: at the level of the user's own settings, by role; an entry in a profile or a role works on a companion's item too, and an entry that finds nothing is no error `[inferred]` | Whole companions only | The mechanism is one. Accepted: an entry that names nothing is not noticed |
| An MCP server that an ordinary bundle brings | Comes with it, is shown in the role, can be left out there, and is held back in a project that is not trusted | Only when the role names it | The same rule as for a companion's. Accepted: a new version of a bundle can add one, which is shown before the pin moves |
| A profile that names something missing, when a worker goes on | Starts without it, says so, and tells the person's inbox; only a first start is refused | Always refused | One wrong edit in the evening must not stop every child that crashes that night. Accepted: an agent may work on without a rule that it had before |
| A companion that fails, a single command or skill that does not exist, a tag that nothing carries | Said, and no start is refused; a missing fragment, bundle or parent still refuses a first start | Refused like a missing fragment | An agent that lacks a rule does not know it, and these three are not worth a refused night. Accepted: a start may go on with less guidance than the profile intends, and it says so |
| Two profiles in one role | A profile leaves out only what it and its parents bring; a role leaves out for all | What any profile leaves out is out | Adding a profile must not take something away. Accepted: a server that one profile leaves out comes back if another gives it |
| Naming single commands or skills in a profile | It limits only the profile that names them | It limits the role | A pick should not change what other profiles bring. Accepted: some roles get more commands than before |
| The order of the chosen fragments | One sorting function, handed in where the texts are put together: by tag, single, bundle, each by name; no setting, no name in listing or record, no priority `[inferred]` | An interface named in a setting, with the name in the role's listing and the run's record; the highest priority first and the second-highest last; the profile's order | It is enough that another function can take its place. Accepted: agents read the same guidance in another order than today, and a priority that a file sets does nothing |
| A fragment whose file has a premise | Given at the start like any other; the premise is ignored | Held back, named in an index, and given when the agent asks; left out | One way for every fragment, without an index and without a tool to ask for one. Accepted: every session carries the guidance for rare occasions too |
| How a fragment is given | In a block that carries its name, `<fragment name="...">`: the short name where it is unique; an end mark in the text is escaped | The texts joined by a line, without names; a heading with the name | A name can be referred to, and it is plain where a text ends. In a trial Opus and Sonnet followed the rules in them as well as without blocks. Accepted: some more text for each fragment; how Haiku takes them is not settled |
| Whose library a child reads | That of the directory where its spawning worker was started, edits that are not committed included | That of its own worktree | The person's latest edits reach every child, and a project whose version control ignores `.ctxloom` has roles for children. Accepted: what a child changes there counts only after the merge |
| What becomes of a change that was cut short | Its intent is kept beside the files, by ids, and the next command that changes the library completes it or finds that nothing was done, and has it recorded once `[inferred]` | The person repairs it; the daemon does the file work | The files are there also when the daemon is not. Accepted: until that next command the change can be in the files and not on record |
| How a secret is given | On standard input, one line for each; at a terminal it is refused, with the way to do it `[inferred]` | An argument; a prompt that hides what is typed | An argument stands in the shell's history and in the list of processes. Accepted: less convenient than a prompt, which can be added |
| Secrets of a bundle that is exported | They stay behind, and both ends name what is missing | They travel with it; the export is refused | Files name a secret, and its value stays outside them (high-level design). Accepted: whoever takes the bundle in gives them again |
| An archive that is imported | Checked whole before anything is written, and refused with the reason; fixed bounds `[inferred]` | Leaving out what is wrong with it; bounds as settings | Half a bundle looks complete and does not work. Accepted: a larger bundle has to travel by other means |
| An import that brings something to run | Shown, and taken in only with the person's yes `[inferred]` | Taken in, and held back until the project is trusted | In a project that is trusted already it could otherwise run at the next start. Accepted: `--yes` is needed in a script |
| When a distilled form is made again | Only by command `[inferred]` | By itself, when the text has changed | It costs a call to a model. Accepted: until then the original is given, and that is said |
| Leaving out a hook or server while today's program is in use | In the profile, as now; the role's own entry comes when today's program has gone | Teaching today's program the entry | No work on a program that will be deleted. Accepted: until then a single hook can only be left out with its bundle |
| Where forbidden tools (`deny_tools`) are written | In the role, once today's program has gone; until then in the profile, as now | In the profile for good | A profile is what an agent is told, a role what it may do. Accepted: each role that relies on it is edited once |
| The user's own bundles in a project | Not seen there; whoever wants a bundle everywhere pulls it from a repository | A project's profiles can name them | A project stays complete in itself, for a colleague too |

## Open Questions & Future Decisions
1. Who reads the record of changes, and when does ctxloom look for a change that was made by hand? It is noticed when the library is compared with the record. Today
   only a command that changes the library compares, and what was changed before the first comparison is not known. Proposed: a small command that lists the changes, later, and
   no comparison at a worker's start for now.
