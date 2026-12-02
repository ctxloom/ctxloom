## Isolation: specify both axes

Creating, configuring, or delegating to a ctxloom agent (`ctxloom agent
create`, `ctxloom agent edit`, `run --agent`, `child_launch`)? Set both axes
explicitly; never rely on the default.

- **runtime** (`host` | `container-rootless` | `container-rootful`, the
  binding's `runtime:`) isolates the PROCESS. There is no "any container"
  value: rootless and rootful differ in UID mapping, so a workload can
  genuinely require one.
- **workspace** (`none` | `worktree`, per-invocation `--workspace`
  on `run`) isolates the FILES.

Container runtimes are not enforced yet: an agent declaring
`container-rootless` or `container-rootful` runs on the host, unsandboxed.

The axes are independent. `container-rootless` can mount the workspace at the
live project's absolute path (process isolated, edits land where the editor
looks); `worktree` still runs the engine on the host (the editor is blind to
that tree by design; results return via the delegated-agent merge flow).

Unspecified is `host`+`none`: isolated on NEITHER axis — a default, not a
decision. Host runtime is no boundary between agents: the coordinator
credential is readable in the environment of any same-uid process, and that
token IS identity, so one host-runtime agent can speak as another. Containers
are the boundary: isolation becomes a property of the runtime, not a request
to the engine — some vendor CLIs ignore env-var isolation hints and write
credentials/state to a global path regardless.

An agent name that resolves to no defined agent is refused
(`library-application-launch-no-agent`). Only `--degraded` lets a run whose
undefined name is the configured default agent go ahead, with no agent: none
of the runtime and permissions you requested.
