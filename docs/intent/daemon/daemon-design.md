---
parent: high-level-design
prefix: DAEMON
---
# Daemon

The one process for each user that keeps the record of everything but the runs, and starts the runners of children. The design is still to be written; this page holds what is decided for it.

## Decisions & Alternatives
| Decision | Chosen | Alternatives Considered | Rationale |
|---|---|---|---|
| When the daemon exits | When it is stopped, or the computer shuts down | When it is idle | Nothing that is due can be forgotten by a wrong guess. Accepted: it stays in memory all day |
| What happens after a reboot | Nothing, until the first ctxloom command starts the daemon | Starting with the computer | The person decides when work goes on. Accepted: a reboot ends the night's work |
| Whether the daemon starts a message bus | No | NATS, started with it and never given up, the design until 29 December 2026 | Policies carry what daemon and runners tell each other, over the runner's connection (Runs) |
| How angzarr runs in ctxloom | Always embedded, in the daemon and in each runner | angzarr's distributed form | One person on one machine. Between its two kinds of process policies send commands and facts over gRPC |
| Who may call the daemon, and where | Two doors on this machine only, one for the person's commands and one for runners; a key of one does not open the other | One door for all | A runner needs less than a person, and an agent gets neither key |
| What stopping the daemon does to agents | Nothing; `daemon stop --with-agents` stops them all first, and says how many ended | Ending them, or handing them over | An upgrade must not cost anyone a turn |
| `daemon stop` while a daemon is still starting | It waits for that daemon, for at most the time that is set (15 seconds unless changed), then says that it could not ask it | Not waiting | The daemon that was meant is there a moment later |
| `daemon stop --with-agents` when no daemon runs | It fails | It succeeds, as if there were nothing to stop | Agents may be at work without a daemon, and nothing has stopped them |
| Going back to an older build of ctxloom | Not supported. An older build refuses a record that a newer one wrote, as a whole, naming the reason | Failing at single workers whose events it does not know; building a way back | Said clearly, once, in place of failures that nobody can explain. Accepted: after an upgrade there is no way back with the same record |
| With what record the new version starts | An empty one. From the first build that is installed on, a newer build reads what an older one recorded | Converting what trial builds recorded under other names | There is no record worth keeping yet. Accepted: what trial builds recorded is not read |
| How it goes on after a restart | From its own events | From memory or files | It is event sourced |
| What the daemon's lists are built from | The events of the domain where a thing happened: workers, sessions, and runs, whose events the runner delivers to the daemon's projectors `[inferred]` | Only the daemon's own events, with everything about a run sent over as facts | Then a session records what it decides nothing on, only to show it. Accepted: to build such a list anew, each run store needs a runner that delivers |
| Where a child's login comes from | The environment the daemon was started with; never on record, in a message or in a log. A child without one says so in its state | Its spawning worker's, handed over at each launch | A child is started again at night, when its spawning worker may be gone. Accepted: after a new login the daemon has to be restarted, which stops no agent |

## Open Questions & Future Decisions
1. When does an older build refuse: whenever any newer build wrote the record, or only when that build records something that the older one does not know?
   `[inferred]`: the second. Each build knows a level of the record, which rises only when something new is recorded, so two builds that record the same can
   take turns.
