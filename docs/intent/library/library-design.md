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
`ctxloom`. That one cannot be changed; a bundle of the same name in the project takes its place `[inferred]`. Fragments, commands, skills and servers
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
| **Leave out** | A profile can leave out a fragment or a server that it would get, without changing the bundle `[inferred]`. A role can leave out anything, hooks too. |
| **Order** | A fragment to which the profile gives a priority goes to the beginning or the end, which an agent heeds most; the others follow the order in the profile `[inferred]`. |
| **Shorten** | A fragment or command can have a distilled form, a shorter text made by a model. It is given as long as it was made from the present text; otherwise the original is given, and that is said `[inferred]`. |
| **Hold back** | A fragment with a **premise**, such as "when cutting a release", is not given at the start. The agent sees its name and premise and asks for it when it applies. A setting gives them all at once `[inferred]`. |
| **Fill in** | `{{name}}` in a fragment is replaced by the profile's variable. A name without a value stays as it is written, and that is said `[inferred]`. |
| **Check** | A profile that names something which is not there, or that brings two servers of the same name, refuses the start and says which `[inferred]`; see question 2. |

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
The new program and today's use the same files, and both write them. So the new one writes nothing that today's cannot read. Today's program refuses a
key that it does not know, so a new kind of entry has to wait; question 1 is about one.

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

## Open Questions & Future Decisions
1. **Leaving something out in the role, while today's program still runs.** Two decisions meet here: a role can leave out any hook or server, and no
   file may change in a way that today's program cannot read. Today only a profile can leave out, and no hook; an unknown entry in a role makes
   today's program refuse the whole configuration. Recommended: until today's program goes, leave out in the profile as now, and show in the role what
   is given; the role's own entry comes afterwards. Cost: until then a hook can only be left out with its bundle. Alternative: teach today's program
   to read the entry and act on it; it works at once, and costs work on a program that will be deleted.
2. **A profile that names something missing.** Today the start is refused, and `--degraded` starts anyway without it. That is right when somebody is
   there. A child that is started again at night after a crash would be refused too, if somebody broke a profile meanwhile. Recommended: refuse the
   first start of a seat, and let a seat that goes on start without the item, saying so. Cost: an agent may work on without a rule that it had before.
   Alternative: always refuse; no agent works with less than its profile says, and one wrong edit in the evening stops every child that crashes.
3. **The user's own bundles in a project.** The high-level design counts them to the library that a directory can use. Today a project sees only its
   own bundles and those it pulled; the bundles in the user's home are used only outside of projects. Roles are read from both. Recommended: let a
   project's profiles name the user's bundles too; the project's own wins when names are the same, and the role shows which it is. Cost: a profile
   that names one does not work for a colleague, which the start then says. Alternative: as today; whoever wants a bundle everywhere puts it into a
   repository and pulls it.
4. **Forbidding tools in a profile.** A profile can hold `deny_tools`, tools that the agent may not use. The high-level design says that a profile is
   what an agent is told, and that permissions are the role's. Recommended: move it to the role when today's program goes. Cost: whoever uses it edits
   each role once. Alternative: keep it; a set of rules can then bring its own prohibition, and a role's permissions have to be read in two places.
