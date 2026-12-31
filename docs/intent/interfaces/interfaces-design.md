---
parent: high-level-design
prefix: UI
---
# User interfaces

`[inferred]` marks what the owner has not confirmed. The command line's own words are not designed here yet; this page says what an interface may do, what
the program gives to one that reads JSON, and how the VS Code extension uses it.

## Purpose
How a person or an agent sees ctxloom's work and asks for something. An interface shows and passes on. It owns **no rule and no record**: no name that it made
up, no state that it worked out, no copy of what the program said. If two interfaces disagree, one of them has broken this.

| Interface | Speaks to | For |
|---|---|---|
| Command line, watch screen | the daemon; the files of the library by itself | a person, a script |
| VS Code extension | the command line, whose JSON it reads | a person in their editor |
| opencode plugin | its own runner | opencode's hooks and events (Agents); whether the inbox too is open (Asks) |
| The tools that an agent calls | its own runner | an agent |

What an interface may keep for itself is how it looks: which rows are open, which role was picked last. That lies in the editor's own storage, and losing it loses nothing.

## The JSON
Every command that lists or shows has two outputs: text for people, JSON for programs. One reader or ten, it is the same JSON. The form below is
`[inferred]` as a whole; what the commands on workers and the inbox give is as it is built.

- **A list is an array, a show is one object.** Each entry of the list is an object, and "show" of it has at least the same fields. A list that is empty is `[]`.
- **A name is taken back as it was given.** Whatever a list calls something, every command that takes such a name takes that. Nobody has to cut a name into
  parts; what a reader would want from the parts (the bundle, the short name) has fields of its own.
- **A state is a word of a fixed list**, beside the sentence for people. A time is in UTC with its offset, and there is one form of it.
- **A refusal is a sentence on the error output that ends in a code in brackets**, with an exit code. An interface shows the sentence, and may look at the
  code. It makes up no reason of its own.
- **The program says which form it speaks.** `version` gives a number for the JSON's form. New fields do not change it; a field that goes or changes its
  meaning does. An interface that needs another number says so, once, and names the version to install.

### Items of a library
One shape stands wherever an item stands: in the lists, in `role show`, in `profile show`, in the record of a run and in what the terminal says at a start.

| Field | |
|---|---|
| `kind` | `fragment`, `command`, `skill`, `server`, `hook` |
| `name`, `bundle`, `reference` | the short name, its bundle, and what commands take |
| `source` | `project`, `pulled`, `builtin`, `companion` |
| `file` | where it stands, if it stands in a file |
| `id` | the id of its content |
| `tags` | |
| `runs` | for a server and a hook: what is run on the machine, without the value of any secret |
| `state`, `why` | in a role, a profile or a run: `given`, `left_out`, `held_back` (the project is not trusted), `not_carried` (the program cannot take it), `missing` |

### What each command gives
| Command | Gives |
|---|---|
| `version` | `version`, `form` |
| `role list` | `name`, `from` (the project's or the user's file), `file`, `program`, `model`, `effort`, `place`, `profiles`, `refused` (why it could not be started now, or nothing) |
| `role show NAME` | the same, `prompts_off`, `items`, `tokens` (an estimate) |
| `profile list` | `name`, `bundle`, `reference`, `file`, `description` |
| `profile show NAME` | the same; as written: `parents`, `takes`, `tags`, `leaves_out`, `variables`; as it works out: `items`, `tokens` |
| `fragment`, `command`, `skill`, `server`, each with `list`, `search`, `show` | items; `show --format text` is the file, byte for byte |
| `program list` | `name`, whether it was found on this machine |
| each command that changes something | `changed`: each `file` with its `before` and `after` id; `would_go` and `used_by` where something would be lost; `done`; `result`, what this one command has to say besides |
| `bundle export`, `bundle import` | the same; in `result` also `secrets_missing`: for each server the names of the secrets that are still to be given; for an import `would_run`: what the bundle would bring to run |
| `worker list` | what it gives today; in the state also that a child thinks it has finished, and at its end whether it has finished or was closed (Workers); and `project`, the directory of the project that the worker was started for, by which an editor finds the workers of its project. The directory that it works in is no help: a child's is a worktree somewhere else |
| `worker show`, `worker transcript show`, `inbox list`, `inbox show`, `config show` | what they give today |

## The VS Code extension
It runs `ctxloom-next` in the project's directory, reads the JSON, and opens a terminal for what a person types into. It speaks to nothing else of ctxloom's: not to
the daemon, not to its files, and not to today's program. What it shows of taskloom, ltk and reprise comes from those programs, as before.

### Views
| Today | Fed by | Then |
|---|---|---|
| **Sessions**, with the row of the picked agent | `worker list`: the workers of this project, those in worktrees too | It is called **Workers**. A row has the title, else the name, and the state |
| **Work**: plans and tasks | taskloom | stays |
| **Tasks & Plans** pane | taskloom | stays |
| **Configure**, compose: agents, profiles, fragments, with the count of tokens | `role list`, `role show`, `profile list`, `profile show`, `program list`; the commands that change roles and profiles | stays; an agent is called a role |
| **Configure**, library: fragments, commands, servers | the lists of items | stays, with skills |
| **Configuration** page: versions, companions, launchers, remotes | `version`, and the companions' own versions | stays without the remotes: ctxloom-next has no command for them until the part Dependencies is built |
| **ltk** rules and configuration, **reprise** findings | those programs | stay |
| Status bar: the picked agent | the editor's own storage | stays, a role |
| none | `inbox list`, `show`, `answer`, `dismiss` | **Inbox**, a new view: what needs the person (Asks) |

### Commands
| Today | Then |
|---|---|
| Run in a terminal; with a profile, a workspace, a session, a prompt | `run ROLE`. A run by profile goes, a role names its profiles. A workspace goes, the role and Isolation say where it works |
| Select the active agent | picks a role from `role list` |
| Open a transcript | `worker transcript show NAME --format text` |
| Resume in a terminal, a session's or a plan's | `worker resume NAME` |
| Set a title | `worker retitle NAME TEXT` |
| Delete a session | goes: ctxloom-next removes no history yet. In its place **Stop** and **Close**, `worker stop` and `worker close`; a refusal is shown as it is |
| Start a task in a terminal | `run ROLE` has no first message for a worker that a person types into; see the open questions |
| Refresh fragments, commands, servers | the lists of items |
| Open a fragment or a command | opens its `file` in the editor; one without a file, such as a companion's, is shown read-only |
| Make, edit, remove an agent; make, edit a profile; leave a fragment out | the commands of the library that change roles and profiles |
| Refresh, add, pull remotes | go, until the part Dependencies has commands |
| Open Configure, settings, the configuration page; check companions; tasks, plans, ltk, reprise | stay |

| Setting today | Then |
|---|---|
| `binaryPath` | stays, `ctxloom-next` unless changed |
| `runProfile` | goes; the picked role takes its place |
| `runWorkspace` | goes |
| `showTerminalLauncher`, `taskloomPath`, `ltkPath` | stay |

The rules for the extension stand in its own repository, next to what they are about; their text is in [vscode.feature](vscode.feature) until it is taken over there.

## Relies on
- **Library** for `role`, `profile` and the items, **Workers** and **Sessions** for `worker`, **Asks** for `inbox`. Each decides; the interface shows.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| Which ctxloom the VS Code extension speaks to | Only ctxloom-next | Both, by a setting | Nothing is built that goes again. Accepted: who has only today's program keeps the older extension |
| A view or command that ctxloom-next has nothing for | Goes | Shown as empty; fed by today's program | An empty view looks like a fault. Accepted: remotes are managed on the command line of today's program for a while |
| When the extension is moved over | Last: after the Library, containers and opencode, at the terminal too | Right after opencode, before the containers | Containers protect the person; an editor's view does not hold up the rest. Accepted: until then the extension shows today's program |
| How the extension reaches ctxloom | It calls the program and reads its JSON, as before | gRPC to the daemon | One output serves scripts and the editor alike, and the extension needs no key. Accepted: a list is asked for again, and nothing is pushed |
| Where the extension's rules stand | In its repository | Here | They are built, run and changed there |
| One shape for an item | The same fields in every list, show, record and message `[inferred]` | A shape for each command | A reader learns it once, and what a run was given can be compared with what a role shows |

## Open Questions & Future Decisions
1. Does `run ROLE` take a first message, so that a task or a plan can be started from the editor? Proposed: yes, an option `--message TEXT`, which goes to the worker as a wake
   does. Without it the extension's "Start Task in Terminal" goes.
2. Does the extension get a view for the inbox in this move? Proposed: yes, a small one: list, show, answer, dismiss. Asks says that the extension shows the
   same inbox, but not when. UI-VSCODE-003 waits for this answer.
3. The workers' JSON gives times in two forms, as text and as seconds. Which one stays? Proposed: text in UTC, everywhere, before the extension reads it.
4. Is the form of the JSON as described above right? UI-JSON-001, UI-JSON-002 and UI-VERSION-001 rest on it. Proposed: yes; the one shape for an item is needed first, because the record of a run is
   built with it.
