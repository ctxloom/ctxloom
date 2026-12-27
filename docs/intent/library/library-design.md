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
`ctxloom`. A project sees its own bundles and those it pulled; the bundles in the user's home count only outside of projects. ctxloom's own bundle cannot be changed; a bundle of the same name in the project takes its place `[inferred]`. Fragments, commands, skills and servers
can be listed, shown as they stand in their files, and found by name; fragments and skills also by tag `[inferred]`.

## From files to what a run is given
```mermaid
flowchart LR
  role[Role] --> profiles[Its profiles,<br/>and their parents]
  profiles --> bundles[(Bundles: the project's, pulled, ctxloom's own)]
  companions[Registered companions,<br/>asked at each launch] --> all
  bundles --> all[All items, each once]
  all -->|less what is left out| loadout[Loadout: recorded, then given]
  all -->|text with a premise| index[Index: named, and given when the agent asks]
  index --> loadout
```
| Step | What happens |
|---|---|
| **Collect** | A profile gives everything its bundles hold, the single items that it names, the fragments with a tag that it names, and what its parents give. If it names single commands or skills, only those are given and not all of its bundles' `[inferred]`. An item reached twice is given once `[inferred]`. |
| **Leave out** | A profile can leave out a fragment or a server that it would get, without changing the bundle `[inferred]`. A role can leave out anything, hooks too, once today's program is gone; see below. |
| **Order** | A fragment to which the profile gives a priority goes to the beginning or the end, which an agent heeds most; the others follow the order in the profile `[inferred]`. |
| **Shorten** | A fragment or command can have a distilled form, a shorter text made by a model. It is given as long as it was made from the present text; otherwise the original is given, and that is said `[inferred]`. |
| **Hold back** | A fragment with a **premise**, such as "when cutting a release", is not given at the start. The agent sees its name and premise and asks for it when it applies. A setting gives them all at once `[inferred]`. |
| **Fill in** | `{{name}}` in a fragment is replaced by the profile's variable. A name without a value stays as it is written, and that is said `[inferred]`. |
| **Check** | A profile that names something which is not there, or that brings two servers of the same name, refuses the first start of a seat and says which. A seat that goes on starts without what is missing, says so, and the person's inbox has it. |

`ctxloom role show NAME` `[inferred: the command's name]` lists all this before anything is started: each item, where it comes from, and what is left
out and why. Hooks and servers are listed by name with what they run, since they are what acts on the machine.

## Companions
A companion is a program that the user has registered by name. `ctxloom-companion-acme` is registered as `acme`; `ltk`, `taskloom` and `reprise` are
called as they are `[inferred]`. When its bundle is needed, ctxloom runs `<program> loadout` and reads what it prints. Nothing is kept of it, except
in the record of the run that was given it.

- Its bundle is called `bin-companion-` and the program's name. No other bundle may have such a name.
- Until today's program goes, every run is given the bundles of all registered companions. After that, profiles name them, and `init` runs the
  companions to learn which there are.
- If the program is missing, fails, or takes longer than 3 seconds, the run starts without its bundle and says so `[inferred]`.
- A program that is only installed, and not registered, is never run `[inferred]`. A companion that the user has turned off brings nothing
  `[inferred]`. A project can register more companions, once it is trusted, and cannot take the user's away `[inferred]`.

## Reading and writing
- **The files are the truth.** What is edited by hand counts at the next use. It does not matter whether the directory is under version control.
- **A command changes what it was told to, whole or not at all** `[inferred]`. If the file has changed since the command read it, for example while an
  editor was open, nothing is written, and the command says so `[inferred]`.
- **Removing says first what would go and who uses it**, and removes when told to with `--yes`. Importing over something that exists is refused unless
  told to `[inferred]`. A bundle that is exported, moved or pushed arrives whole, and a move leaves the old place only once it has arrived
  `[inferred]`.
- **ctxloom commits only in the home library that it created itself.** In a project the user commits.
- **Each change is on record once**, whoever made it: which file, its old and new content id, and whether a command of ctxloom or somebody else
  changed it; never the text. A change by hand is noticed at the next read `[inferred]`.

## While both programs exist
Both take the same lock (`state/locks/write.lock`) before they write and compare the file's content id under it, as today's program does; otherwise one could
overwrite the other's change. The new one never raises the files' format version, which today's would refuse. Each keeps its own record of changes, so a
change by one is a change by somebody else to the other.

The new program and today's use the same files, and both write them. So the new one writes nothing that today's cannot read. Today's program refuses a
key that it does not know, so a new kind of entry has to wait. That holds for
leaving something out in a role: until then it is left out in the profile, and the role only shows what is given. `deny_tools` also stays in the profile
until then, and moves to the role afterwards.

## Relies on
- **Runs** for recording what a run was given, for giving a changed item again and for giving a held-back fragment when it is asked for. **Agents**
  for each program's form, and for naming what it cannot carry.
- **Dependencies** for pulled bundles. **Settings and trust** for reading the configuration and holding back what an untrusted project would run.
- **Isolation** where the agent is in a container: `.ctxloom` is read-only there, and a companion's program and data have to be inside.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| How a companion's guidance gets into a profile | Its bundle is assigned to profiles like any other; `init` runs the companions to learn which bundles they offer | Into every run, past the profiles | A profile then shows everything that a run is given |
| The name of a companion's bundle | Computed: `bin-companion-{binary-name}` | The companion names it; one reserved bundle for all | Nothing to agree on, and unlikely to meet another bundle's name |
| Where that bundle is kept | Nowhere: it is asked of the program each time it is needed | A copy, renewed at a launch | It always fits the installed program. Accepted: an update that adds a hook brings it unseen; without the program there is no bundle |
| What it brings | Everything it holds, hooks and servers too, each shown in the role, which can leave any out | Guidance only | Registering a companion is the consent |
| A written or pulled bundle whose name begins with `bin-companion-` | Refused | Allowed | It could pass for a companion's and bring hooks. Accepted: whoever uses such a name must change it |
| The bundle of a program named `ctxloom-companion-<name>` | `bin-companion-<name>` | The full program name | The word stands there once |
| Which files the new program uses while both exist | Those of today's `ctxloom`, for reading, editing and pulling | Reading only; a library of its own | Moving over costs nothing and nothing exists twice. Accepted: until then no file may change in a way that today's program cannot read, and two programs write the same files |
| Where roles are kept | Under `agents:` in the configuration, where they are | Files of their own in the library | One place for both programs. Accepted: the old word stays until today's program goes |
| How existing profiles get the companions' bundles | Until today's program goes, every run is given the bundles of all registered companions, and the role's listing shows them. Then profiles name them | Written into the profiles now; only what a profile names | No agent loses guidance silently, and today's program does not know the names. Accepted: the assignment to profiles comes later |
| An MCP server that an ordinary bundle brings | Comes with it, is shown in the role, can be left out there, and is held back in a project that is not trusted | Only when the role names it | The same rule as for a companion's. Accepted: a new version of a bundle can add one, which is shown before the pin moves |
| A profile that names something missing, when a seat goes on | Starts without it, says so, and tells the person's inbox; only a first start is refused | Always refused | One wrong edit in the evening must not stop every child that crashes that night. Accepted: an agent may work on without a rule that it had before |
| Leaving out a hook or server while today's program is in use | In the profile, as now; the role's own entry comes when today's program has gone | Teaching today's program the entry | No work on a program that will be deleted. Accepted: until then a single hook can only be left out with its bundle |
| Where forbidden tools (`deny_tools`) are written | In the role, once today's program has gone; until then in the profile, as now | In the profile for good | A profile is what an agent is told, a role what it may do. Accepted: each role that relies on it is edited once |
| The user's own bundles in a project | Not seen there; whoever wants a bundle everywhere pulls it from a repository | A project's profiles can name them | A project stays complete in itself, for a colleague too |

## Open Questions & Future Decisions
From the adversarial review of 2026-12-26, which compared this page with today's source. The page says how it should be; today it is otherwise:

1. **Silence.** A companion that ends with an error, a single command or skill that does not exist, and a tag that nothing carries are today passed over
   without a word. Recommended: all three are said, as the page has it, and a missing command or skill counts like a missing fragment. Cost: some
   profiles that start today will be refused until they are corrected.
2. **Two profiles in one role.** If one leaves out what the other gives, today a fragment still arrives and a server does not. Recommended: a profile leaves
   out only what it and its parents bring; a role leaves out for all. Cost: a server that one profile leaves out today comes back if another gives it.
   Alternative: what any profile leaves out is out; then adding a profile can take something away.
3. **Single commands.** Naming one command in a profile today drops the commands of all other profiles' bundles in the role too. Recommended: it limits only
   that profile. Cost: some roles get more commands than now.
4. **Leaving out a companion's fragment.** Today no profile can do that, since companions are added afterwards. Recommended: it can. Cost: none known.
5. **Order.** Today: by tag, then single fragments, then bundles, each by name; and with three or more the second one goes to the end, even when no
   priority is set. Recommended: the profile's order, as the page has it. Cost: agents read the same guidance in another order than now.
