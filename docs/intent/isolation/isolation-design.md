---
parent: high-level-design
prefix: ISO
---
# Isolation

What a container lets through, and where an agent may run. The design is still to be written; this page holds what is decided for it.
Its rules and scenarios come with the design.

The direction: nearly every agent runs in a container, orchestrators too. Running directly on the machine becomes the rare exception.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| A child that would be less contained than the agent that starts it | Starts only when the person agrees to that one start | Refused always; left to the role | Some work needs the machine, and the person can judge it. Accepted: declined at night, when nobody answers, and a hurried yes opens the wall |
| Whom an agent in a container may write to | Its orchestrator, its own children, and whoever wrote to it first | Any agent | A misled agent should not be able to talk to every agent on the machine. Accepted: it cannot begin a talk with another project's agent; its orchestrator passes that on |
| How ctxloom's tools get out of a container | Through its runner, by the same opening as its hooks | A second opening, to the daemon | One opening and one key, and the daemon never listens to a container |
| What may add a directory to a container | Only the user's own settings, for each project | The project's files | A project could open its own wall |
| A child whose permission prompts are off, outside a container | Refused, unless a setting allows it; the setting is off by default, and each such start says so. **Only until containers are there** | Refused always; allowed always | Without containers a child could do little by itself at night. Accepted: an exception to the goal, which has to go again |
| A role that allows a whole tool, such as all of Bash, on the host | Left to the role, without a notice | Refused like prompts that are off; a notice at the start | It is the program's own setting, and the person writes the role. Accepted: the setting for prompts protects less than its name says |
| How much of the project an agent in a container may change | Nearly everything, its version control's history included; not `.ctxloom`, the assistants' settings, and version control's own configuration and hooks | A clone for each container, whose branch ctxloom fetches | The project is what the agent is there for. Accepted: a misled agent can destroy branches, and what was never pushed is then lost |
| What a child with a worktree sees of the project | Its worktree, and the project's version control | The folder the person works in as well, read-only | Uncommitted work and ignored files, such as secrets, stay outside. Accepted: something it needs that is not in version control has to be added in the settings |
| How the agent's program logs in inside a container | With a token made for it, from the daemon's environment; without one the start is refused, saying how to make it | The program's login file, read-only | The file holds more than a token, and a login that cannot be renewed ends a long run. Accepted: one step to set up |
| A role that does not say where its agent runs | Refused, naming both places | A container; the host, as today | Neither place is chosen by accident. Accepted: a role without the entry has to be edited once |
| How a companion that keeps data outside the project works in a container | Its directory is added in the user's settings, as any other; the companion's own documentation says which, so that an agent can write that setting | Knowledge of particular companions in ctxloom; no companions inside | It has to work and must not be special. Accepted: whatever is added can be changed from inside. For taskloom this is the way until it has a daemon of its own; then the container is given only an address |
| From what a child's worktree starts | A new branch from the commit its orchestrator is on; if uncommitted changes are left out, the orchestrator is told at once | With the uncommitted changes copied in | A change that exists twice clashes later. Accepted: the orchestrator commits first when the child needs them |
| What becomes of the worktree at a close | With everything committed the folder goes and the branch stays; otherwise the folder stays too, and the answer says where | Both always kept; the close refused | Nothing unsaved is lost, and the disk does not fill. Accepted: branches pile up |
| When a child has no worktree | When its role says "same folder", or the project has no version control; then its orchestrator is told | Always a worktree, else refused | A child that only reads needs none. Accepted: a role that says so and still writes can clash |
