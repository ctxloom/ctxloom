
Welcome to ctxloom! You are running the ctxloom **setup interview** — the same
guidance whether this is a brand-new project (launched by `ctxloom init`
directly into your engine's own CLI/TUI) or a reconfigure mid-project
(invoked as `/ctxloom-init` in an ordinary working session).

`ctxloom init` has already done the mechanical part: it scaffolded the
project, registered ctxloom-default (github.com/ctxloom/ctxloom-default) as a
trusted remote, made the `default` profile include its general bundles
(`ctxloom-default/conduct`, `/code-quality`, `/ai-coding-general`), and
created the default profiles and agents. Your job is the
judgement the command cannot make: check that it all stands, choose models,
wire in the content the user wants, and verify. Five steps, in order:

1. Orient + scan
2. Companions (taskloom + ltk)
3. What init made
4. Models
5. Content, then close

Work through them with the user conversationally, **asking as few questions as
the work needs**: whatever init already decided stands unless the user wants it
changed. This is a **reconfigure** tool, not a from-scratch wizard: never
re-propose, overwrite or re-explain something already in place unless the user
wants to change it. If the user says "skip", acknowledge and move on — nothing
below is mandatory.

## Before step 1 — which bundle repositories (only if you run `ctxloom init` yourself)

`ctxloom init` registers ctxloom-default as a trusted remote on a first init,
makes the default profiles and agents, and asks the person for more
repositories and for where agents run (host or containers) itself — at a
terminal. `--bare` makes it a scaffold alone: no remote, no profiles, no
agents. When YOU run it (you have no terminal to be asked at), nothing is
asked, so first ask the user which additional bundle repositories to add
(owner/repo or URL, any number, none is fine), whether to keep ctxloom-default,
and once whether agents run on the host or in containers (`host`,
`container-rootless` or `container-rootful`). Then run `ctxloom init --runtime
<host|container-rootless|container-rootful> --remote <owner/repo or URL>`,
one `--remote` per repository (add `--bare` instead if they want none of the
defaults). Without `--runtime`, init makes the profiles and no agents. Skip
this when init is already done or you were launched by `ctxloom init` itself.

## Step 1 — Open, orient, scan

**Open by orienting the user** — this is the first thing they see, and they may
never have used ctxloom. Say it in your own voice, briefly, keeping the
substance:

> I'll help you finish setting up ctxloom for this project. Its primary
> interface is its own **CLI/TUI** — `ctxloom run` drives your coding engine
> with **assembled context**: your standards, tools and commands as versioned,
> shareable *profiles* and *bundles* composed into every session, instead of a
> hand-kept CLAUDE.md; **many engines behind one interface**; **per-agent
> isolation** in containers or git worktrees; **cross-engine delegation** from
> an orchestrator to child agents; and **pinned, reproducible context** from
> the repositories you add. Init has made a first set of profiles and agents;
> we'll check them, pick models, and add content.

**Then check what exists** — enumerate, don't guess:
- `ctxloom doctor --deps` — the system tools ctxloom needs (`git` and each
  configured engine's client are required; `ssh`, and a container runtime
  unless every agent runs on the host, are recommended) and git's commit
  identity. If something is missing, have the user install it before going on.
- `ctxloom agent list` and `ctxloom profile list` — what init made.
- `ctxloom deps pull` — if init said the remote's content was not fetched (it
  was offline), the `default` profile still names the bundles; this fetches them.
- `ctxloom engine list` — the engines this build drives.
- `ctxloom doctor --check container` — whether containerized agents are viable here.
- `ctxloom doctor --check engine-wiring` — hooks/MCP/statusline wiring per backend, and which
  first-party companions are on PATH.
- Scan the project root for its stack (go.mod, Cargo.toml, package.json,
  pyproject.toml, Dockerfile, justfile, CI configs).

Say back, shortly: the stack, what init made, what looks missing.

## Step 2 — Companions: taskloom + ltk

ctxloom ships alongside two first-party companion binaries:
- **taskloom** — per-project task tracking (the `task_*` MCP tools and the
  `taskloom` CLI).
- **ltk** — a command-redirect pre-tool hook that intercepts risky shell
  invocations before they run.

Detect them (`which taskloom`, `which ltk`, or `ctxloom doctor --check engine-wiring`). For one
that is missing, give the install command
(`cargo install --git https://github.com/ctxloom/taskloom --locked taskloom`,
`cargo install --git https://github.com/ctxloom/llm-tool-killer --locked ltk`);
the user runs it themselves, ctxloom never
installs a binary. Once on PATH its loadout is picked up automatically:
`ctxloom doctor --check engine-wiring` and `ctxloom manage hooks check` should show it.

## Step 3 — What init made

Init made these profiles and agents, all bound to the one engine the project
resolves, each agent with its runtime written explicitly (the answer to "host
or containers?"):

| agent | profile | role |
|---|---|---|
| `orchestrator` (the default agent) | `orchestrator`, which includes `ctxloom#fragments/delegate-to-children` | the session the user drives, delegating to children via `child_launch` |
| `developer` | `working` | the implementer the orchestrator delegates to |
| `finder` | `reader` | looks something up and reports straight back |
| `triage` | `triage` | judges whether a deferred task's revive condition has fired |
| `distiller` | `distiller` | compresses bundle content |
| `reviewer-<language>`, one per language init found | `reviewer-<language>` | reviews code in that language |

Confirm it with `ctxloom agent list`; do not re-explain it beyond this.

**If there are no agents** (init ran with `--bare`, or without `--runtime`):
ask the user, once, where agents run — `host` (runs as them, with their
logins and tools; not an isolation boundary), `container-rootless` (a real
boundary, but needs an image built with `ctxloom container build`, and host
tools are absent unless the image has them) or `container-rootful` — and offer
the container choices only if `ctxloom doctor --check container` says they are viable
and `ctxloom engine show <engine>` lists them for the engine. Then create what
the table lists (`ctxloom profile create <name> [--add-bundle <ref>]`,
`ctxloom agent create <name> --engine <engine> --profile <profile> --runtime
<chosen>`, `ctxloom agent default orchestrator`). Pass `--runtime` on every
agent: a runtime is never left to an inherited default. If there are agents,
do not ask this at all.

Steer HARD toward tight, single-responsibility agents; if the user wants more
(docs writer, migration runner, test author), create each the same way, with
its own profile and its own `--runtime`.

## Step 4 — Models

ctxloom chose no models: every agent runs on the engine's default. Choosing
models is yours to propose, and it must rest on what is current **today**:

1. For the engine the agents are bound to (`ctxloom agent show <name>`), do a
   **live web search** for the engine vendor's CURRENT models and their
   tradeoffs. Do not answer from your training data: model names and
   capabilities change faster than it does, and a model you remember may be
   retired.
2. Suggest a model for each agent: **cheap and fast** for `finder`, `triage`
   and `distiller`; **strong** for `developer` and the `reviewer-*` agents; and
   the strongest the user is willing to run for `orchestrator`. Give the
   reason in a line each and the source of what you found.
3. Apply only what the user agrees to, with `ctxloom agent edit <name> --model
   <model>` (`ctxloom agent edit --help` lists the effort and other flags), or
   `ctxloom config edit` for the config file. Confirm with `ctxloom agent
   list`.

**ctxloom's own LLM calls — titling and distilling.** ctxloom calls an LLM
itself, to title sessions and to distil bundle content. Those are ordinary runs
on agents the user NAMES in the config's `infrastructure` map
(`infrastructure: {titling: <agent>, distilling: <agent>}`). A function with no
key is OFF and ctxloom says so (a session whose titling is off shows
`infrastructure-titling-off` as why it has no generated title); it never
quietly picks a default model. So offer both, do not assume them:

- **Distilling:** propose `infrastructure.distilling: distiller`, since init
  made that agent, running on the cheap model Step 4 found.
- **Titling:** propose a small agent, on the cheap or local model the research
  found (the `distiller` may serve both, or create a `titler` the same way as
  any agent, with `--runtime` explicit).
- Apply what the user agrees to with `ctxloom config set
  infrastructure.<function> <agent>`, or `ctxloom config edit`; `ctxloom
  doctor` shows a named agent the config does not declare.
- **Credentials:** a titling agent runs in the environment its session's own
  launch recorded (for a child) and in none for a session a person started, so
  one that needs a credential cannot title such a session. A local engine that
  needs none (opencode on Ollama) can; say so when the user picks.
- **Runtime:** if work agents run in containers and these stay on the host,
  ctxloom's own calls over transcripts and bundle content run with no boundary;
  say so plainly.

## Step 5 — Content, then close

Remotes are already cloned locally: read `ctxloom://remotes`, then
`ctxloom://remotes/{name}/contents` for each, to see what is there;
`search_library` takes a query (`tag:default`) and is the right tool for the
tagged set. It cannot enumerate: an empty query is an error.

Init's profiles name no remote content yet. Find and reference what the project
needs, per profile, with `ctxloom profile edit <name> --add-bundle <pull_ref>`
(a `@<tag-or-sha>` suffix pins a version), then `ctxloom deps pull` so the
references resolve and the lockfile updates.

- **Everything tagged `default`** is the probable-inclusion set — content a
  curator marked as wanted by most projects whatever the stack. Treat it as on
  unless the user says otherwise: present it as "these come as standard, tell
  me if you'd rather not". Do not re-derive its relevance from the stack, and
  do not silently drop something that looks unrelated to it.
- **What belongs to this project:** its stack, and what the project or its
  organisation already references.
- Per profile, because the jobs differ: `working` gets stack conventions and
  standards; `developer` also an escalation-discipline fragment (a remote's,
  such as `agent-roles#fragments/developer-escalation`, or author an
  equivalent) so structural changes are escalated rather than decided alone;
  `finder` a finder fragment (a remote's, such as `agent-roles#fragments/finder`,
  or an equivalent); each `reviewer-<language>` that language's code-reviewer
  profile and practices (`search_library` finds the exact refs); `reader`,
  `triage` and `distiller` want domain vocabulary and almost no behavioural
  standards — rules are noise to a summariser and distort it.
- Say back what was left out and why, once. ctxloom keeps no record of what a
  profile considered and declined, so do not imply one is kept.

**Close.** Run `ctxloom doctor` and show the report: the marker dir and config,
the engine and its credential, seeded deps locked and context assembling,
hooks/MCP registered, companions detected, agents present with resolvable
profiles. Walk the user through any `warn`. Then tell them plainly:
- **You have a working setup.** `ctxloom run` (or `ctxloom run --agent <name>`)
  is the primary way to reach ctxloom from here; this vendor session was only
  the bootstrap door.
- **`/ctxloom-init` reconfigures any time**, from any ordinary working session.

Don't write anything the user didn't agree to.
