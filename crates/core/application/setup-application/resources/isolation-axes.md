## Isolation: specify both axes

Creating, configuring, or delegating to a ctxloom agent (`ctxloom agent
create`, `ctxloom agent edit`, `run --agent`, `child_launch`)? Set both axes
explicitly — never rely on the default:

- **runtime** (`host` | `container-rootless` | `container-rootful`,
  the agent binding's `runtime:`) isolates the PROCESS. There is
  deliberately no "any container" value: rootless and rootful differ
  in UID mapping, so a workload can genuinely require one.
- **workspace** (`none`|`worktree`, per-invocation `--workspace`
  on `run`) isolates the FILES.

Container runtimes are not enforced yet: an agent declaring
`container-rootless` or `container-rootful` runs on the host,
unsandboxed.

They're independent: `container-rootless` can still mount the
workspace at the SAME absolute path as the live project (process
isolated, edits still land where the editor already looks); `worktree`
still runs the engine on the host (the editor goes blind to that tree
by design — results return via the delegated-agent merge flow, not
live edits). Picking one says nothing about the other.

Unspecified means `host`+`none` — isolated on NEITHER axis. That's a
default, not a decision. Host runtime is not a security boundary
between agents: the coordinator credential is readable in the process
environment of any same-uid process, and that token IS identity, so a
host-runtime agent can read another host-runtime agent's credential and
speak as that agent. Containers are the actual boundary: they make
isolation a property of the runtime, not a request to the engine —
some vendor CLIs ignore env-var isolation hints and write
credentials/state to a global path regardless.

An agent name that resolves to no defined agent is refused
(`library-application-launch-no-agent`). Only `--degraded` lets a run whose
undefined name is the configured default agent go ahead, with no agent: none
of the runtime and permissions you requested.
