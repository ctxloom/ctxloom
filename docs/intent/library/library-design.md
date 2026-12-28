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
| **Item** | a fragment (a text), a command, a skill, an MCP server or a hook | a file in its bundle; a skill is a folder |
| **Bundle** | a package of items | a folder with a `bundle.yaml` |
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
  all -->|less what is left out,<br/>in the order of the chosen strategy| loadout[Loadout: recorded, then given]
  all -->|text with a premise| index[Index: named, and given when the agent asks]
  index --> loadout
```
| Step | What happens |
|---|---|
| **Collect** | A profile gives everything its bundles hold, the single items that it names, the fragments with a tag that it names, and what its parents give. If it names single commands or skills, only those are given from its bundles, and that limits only the profile that names them: the commands of another profile's bundles in the role come as before. An item reached twice is given once. |
| **Leave out** | A profile leaves out only what it and its parents bring, a fragment or a server, without changing the bundle; what another profile of the role brings still arrives. A role leaves out for all its profiles, anything, hooks too, once today's program is gone; see below. |
| **Order** | One part says in which order the chosen fragments go: see "The order". |
| **Shorten** | A fragment or command can have a distilled form, a shorter text made by a model. It is given as long as it was made from the present text; otherwise the original is given, and that is said. |
| **Hold back** | A fragment with a **premise**, such as "when cutting a release", is not given at the start. The agent sees its name and premise and asks for it when it applies. A setting gives them all at once. |
| **Fill in** | `{{name}}` in a fragment is replaced by the profile's variable. A name without a value stays as it is written, and that is said `[inferred]`. |
| **Check** | A profile that names a fragment, a bundle or a parent that is not there, or that brings two servers of the same name, refuses the first start of a worker and says which. A worker that goes on starts without what is missing, says so, and the person's inbox has it. A single command or skill that is not there, a tag that nothing carries, and a companion that fails are said and refuse no start. |

`ctxloom role show NAME` `[inferred: the command's name]` lists all this before anything is started: each item, where it comes from, what is left
out and why, and which order was used. Hooks and servers are listed by name with what they run, since they are what acts on the machine.

## The order
The order of the chosen fragments is **a part that can be replaced**, so that others can be tried and compared. It is one interface: given the chosen
fragments, each with where it comes from and its priority, it says the order. A setting names which one is used. The role's listing and the run's record
say which one was used.

The first, and the default, is today's order without its accident: fragments reached by tag, then single ones, then those of bundles, each group by name.
Where a priority is set, the fragment with the highest goes first and the one with the second-highest last, which is where an agent heeds most. Only
then: with no priority set, none goes to the end. No second strategy is built now.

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

- Its bundle is called `bin-companion-` and the program's name. No other bundle may have such a name.
- Every run is given the bundles of the registered companions that the user's settings do not leave out for its role. That setting stands in ctxloom-next's
  own settings, which today's program never reads, so it can be built at once. Where companions are registered stays the file that both programs use.
- If the program is missing, fails, or takes longer than 3 seconds, the run starts without its bundle and says so with a warning. It is never refused for it.
- A program that is only installed, and not registered, is never run. A companion that the user has turned off brings nothing. A project's settings can
  register more companions, once it is trusted, and cannot take the user's away.

## Reading and writing
- **The files are the truth.** What is edited by hand counts at the next use. It does not matter whether the directory is under version control.
- **A command changes what it was told to, whole or not at all.** If the file has changed since the command read it, for example while an
  editor was open, nothing is written, and the command says so.
- **Removing says first what would go and who uses it**, and removes when told to with `--yes`. Importing over something that exists is refused unless
  told to. A bundle that is exported, moved or pushed arrives whole, and a move leaves the old place only once it has arrived.
- **ctxloom commits only in the home library that it created itself.** In a project the user commits.
- **Each change is on record once**, whoever made it: which file, its old and new content id, and whether a command of ctxloom or somebody else
  changed it; never the text. A change by hand is noticed at the next read.

## While both programs exist
Both take the same lock (`state/locks/write.lock`) before they write and compare the file's content id under it, as today's program does; otherwise one could
overwrite the other's change. The new one never raises the files' format version, which today's would refuse. Each keeps its own record of changes, so a
change by one is a change by somebody else to the other.

The new program and today's use the same files, and both write them. So the new one writes nothing that today's cannot read. Today's program refuses a
key that it does not know, so a new kind of entry has to wait. That holds for
leaving something out in a role: until then it is left out in the profile, and the role only shows what is given. `deny_tools` also stays in the profile
until then, and moves to the role afterwards. The user's setting of which roles get a companion does not wait: it stands in ctxloom-next's own
settings, which today's program never reads.

## Relies on
- **Runs** for recording what a run was given, for giving a changed item again and for giving a held-back fragment when it is asked for. **Agents**
  for each program's form, and for naming what it cannot carry.
- **Dependencies** for pulled bundles. **Settings and trust** for reading the configuration and holding back what an untrusted project would run.
- **Isolation** where the agent is in a container: `.ctxloom` is read-only there, and a companion's program and data have to be inside.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| Which roles get a companion | Said in the user's own settings of this machine, by role, in ctxloom-next's own settings; none is left out by default. Shared files may register a companion, once the project is trusted, and never say which roles get it. `init` runs the companions to register them | Profiles name them, which was decided in the belief that profiles are local; into every run, past the roles | Profiles and a project's roles are shared, and whom a companion is for differs from machine to machine. Accepted: a profile does not show all that a run is given, and the role's listing does |
| The name of a companion's bundle | Computed: `bin-companion-{binary-name}` | The companion names it; one reserved bundle for all | Nothing to agree on, and unlikely to meet another bundle's name |
| Where that bundle is kept | Nowhere: it is asked of the program each time it is needed | A copy, renewed at a launch | It always fits the installed program. Accepted: an update that adds a hook brings it unseen; without the program there is no bundle |
| What it brings | Everything it holds, hooks and servers too, each shown in the role, which can leave any out | Guidance only | Registering a companion is the consent |
| A written or pulled bundle whose name begins with `bin-companion-` | Refused | Allowed | It could pass for a companion's and bring hooks. Accepted: whoever uses such a name must change it |
| The bundle of a program named `ctxloom-companion-<name>` | `bin-companion-<name>` | The full program name | The word stands there once |
| Which files the new program uses while both exist | Those of today's `ctxloom`, for reading, editing and pulling | Reading only; a library of its own | Moving over costs nothing and nothing exists twice. Accepted: until then no file may change in a way that today's program cannot read, and two programs write the same files |
| Where roles are kept | Under `agents:` in the configuration, where they are | Files of their own in the library | One place for both programs. Accepted: the old word stays until today's program goes |
| Where companions are registered | In the file that both programs use; a trusted project's shared settings may register one too. A registered companion whose program is missing is said with a warning, and the start goes on | A file of ctxloom-next's own | Today's program reads that file, and moving over costs nothing. Accepted: two programs read the registration |
| How companions enter the library | As input like any other bundle: one more source behind the same interface as the project's, pulled and built-in ones, so that collecting, leaving out, single items, order, showing and recording do not know it | A path of their own, as in today's program, which adds them after the leaving out | One mechanism for everything. Accepted: today's second path goes when today's program does |
| Leaving out a single item of a companion | By the same mechanism as for any bundle: at the level of the user's own settings, by role; an entry in a profile or a role works on a companion's item too, and an entry that finds nothing is no error `[inferred]` | Whole companions only | The mechanism is one. Accepted: an entry that names nothing is not noticed |
| An MCP server that an ordinary bundle brings | Comes with it, is shown in the role, can be left out there, and is held back in a project that is not trusted | Only when the role names it | The same rule as for a companion's. Accepted: a new version of a bundle can add one, which is shown before the pin moves |
| A profile that names something missing, when a worker goes on | Starts without it, says so, and tells the person's inbox; only a first start is refused | Always refused | One wrong edit in the evening must not stop every child that crashes that night. Accepted: an agent may work on without a rule that it had before |
| A companion that fails, a single command or skill that does not exist, a tag that nothing carries | Said, and no start is refused; a missing fragment, bundle or parent still refuses a first start | Refused like a missing fragment | An agent that lacks a rule does not know it, and these three are not worth a refused night. Accepted: a start may go on with less guidance than the profile intends, and it says so |
| Two profiles in one role | A profile leaves out only what it and its parents bring; a role leaves out for all | What any profile leaves out is out | Adding a profile must not take something away. Accepted: a server that one profile leaves out comes back if another gives it |
| Naming single commands or skills in a profile | It limits only the profile that names them | It limits the role | A pick should not change what other profiles bring. Accepted: some roles get more commands than before |
| The order of the chosen fragments | A part that can be replaced: one interface, named in a setting; the role's listing and the run's record say which was used. First and default: by tag, single, bundle, each by name, the highest priority first and the second-highest last only when a priority is set | The order fixed in the code; the profile's order | Others can be tried and compared. Accepted: agents read the same guidance in another order than today, where no priority is set; no second strategy is built now |
| Leaving out a hook or server while today's program is in use | In the profile, as now; the role's own entry comes when today's program has gone | Teaching today's program the entry | No work on a program that will be deleted. Accepted: until then a single hook can only be left out with its bundle |
| Where forbidden tools (`deny_tools`) are written | In the role, once today's program has gone; until then in the profile, as now | In the profile for good | A profile is what an agent is told, a role what it may do. Accepted: each role that relies on it is edited once |
| The user's own bundles in a project | Not seen there; whoever wants a bundle everywhere pulls it from a repository | A project's profiles can name them | A project stays complete in itself, for a colleague too |

## Open Questions & Future Decisions
None at present.
