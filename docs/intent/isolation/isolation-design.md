---
parent: high-level-design
prefix: ISO
---
# Isolation

What a container lets through, and where an agent may run. The design is still to be written; this page holds what is decided for it.
Its rules and scenarios come with the design.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| A child that would be less contained than the agent that starts it | Starts only when the person agrees to that one start | Refused always; left to the role | Some work needs the machine, and the person can judge it. Accepted: declined at night, when nobody answers, and a hurried yes opens the wall |
| Whom an agent in a container may write to | Its orchestrator, its own children, and whoever wrote to it first | Any agent | A misled agent should not be able to talk to every agent on the machine. Accepted: it cannot begin a talk with another project's agent; its orchestrator passes that on |
| How ctxloom's tools get out of a container | Through its runner, by the same opening as its hooks | A second opening, to the daemon | One opening and one key, and the daemon never listens to a container |
