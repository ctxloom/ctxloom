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
| What stopping the daemon does to agents | Nothing; one option stops them all | Ending them, or handing them over | An upgrade must not cost anyone a turn |
| How it goes on after a restart | From its own events | From memory or files | It is event sourced |

## Open Questions & Future Decisions
1. What do the daemon's lists read once the run's events are kept by its runner? `[inferred]`: the seat's own events, which carry what the run reported. Five of today's projectors follow the run's events directly.
