---
parent: high-level-design
prefix: DAEMON
---
# Daemon

The one process for each user that keeps the record and starts the children. The design is still to be written; this page holds what is decided for it.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| When the daemon exits | When it is stopped, or the computer shuts down | When it is idle | Nothing that is due can be forgotten by a wrong guess. Accepted: it stays in memory all day |
| What happens after a reboot | Nothing, until the first ctxloom command starts the daemon | Starting with the computer | The person decides when work goes on. Accepted: a reboot ends the night's work |
| Whether NATS is optional | No: started with the daemon and never given up | Off unless switched on | Daemon and runners talk over nothing else |
| What stopping the daemon does to agents | Nothing; `daemon stop --with-agents` stops them all first, and says how many ended | Ending them, or handing them over | An upgrade must not cost anyone a turn |
| How it goes on after a restart | From its own events | From memory or files | It is event sourced |
| What the daemon's lists are built from | The workers' own events, which carry what each runner reported | The runs' events | Those are in the runners' stores. Accepted: five of today's projectors must be rebuilt on other events |
| Where a child's login comes from | The environment the daemon was started with; never on record, on the bus or in a log. A child without one says so in its state | Its orchestrator's, handed over at each launch | A child is started again at night, when its orchestrator may be gone. Accepted: after a new login the daemon has to be restarted, which stops no agent |
