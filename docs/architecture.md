# How the parts talk: architecture as built

This page is for a contributor or an agent about to change one of these paths:
how aggregates, projectors, policies and reactors exchange work, how an agent's LLM is
guarded from replays, the client's outbox, the daemon's lifecycle, client
admission, and typed errors. It describes the code as it stands and names
symbols, not lines. Numbers (timeouts, caps) live in the README's "The daemon"
section; this page links to them instead of restating them. For a client of
the daemon's API, read `docs/clients.md`.

Where a rule has a mechanical check, the check is named. A rule with no check
says so.

## 1. The message-flow rules

ctxloom is hexagonal around CQRS and event sourcing on angzarr. A crate's
directory is its role (`crates/<ring>/<role>/<crate>`): `core/domain` holds
the aggregates (the write side), `core/read-model` the projectors (the query
side), `core/application` the handlers, policies and reactors, `adapters/*` the ports'
implementations and the servers, `root/*` the compositions.

Six rules govern how they communicate (the numbers are the owner rulings'; code
comments cite "rule 2" and "rule 6"):

1. **Aggregates and projectors communicate only through angzarr messages.** An
   aggregate emits events; commands and facts enter an aggregate through the
   coordinator. No lock around a shared collection, condition variable,
   channel sender carrying a value or boxed closure field hands work from one
   component to another in memory.
2. **Projectors never communicate with each other.** A projector never holds
   another projector's handle or read model, and waits on none. Reusing
   another read model's pure fold functions or value types is code reuse and
   is allowed.
3. **Policies and reactors feed back through the coordinator.** A policy or
   reactor (an event-woken component that may do I/O; see the architecture
   fragment's "four kinds of component") that drives work sends commands and records facts through the
   coordinator, keyed (a fact by its external id, a command by a minted id),
   so a resend is a DUPLICATE. It never mutates an aggregate's state.
4. **The daemon is the one writer.** Only the daemon opens the store or the
   kernel. Every other process is its client: a write is sent, a read asks a
   projection the daemon serves.
5. **The write side never reads a projection.** An aggregate decides on its own
   state and the evidence in the command; a domain depends on no read model.
   Application handlers, reactors and policies around it may read projections
   and put what a decision needs into the command.
6. **Replay never feeds an agent's LLM.** Section 2.

```mermaid
flowchart LR
    CLI["frontend / hook / MCP server"] -->|"keyed command or fact"| Edge["daemon API + coordinator"]
    Edge --> Agg["aggregate (core/domain)"]
    Agg -->|"events"| Proj["projector (core/read-model)"]
    Proj -->|"read answered by the daemon"| CLI
    Runner["policy / reactor (core/application)"] -->|"keyed command or fact"| Edge
    Proj -.->|"a reactor reads a projection"| Runner
```

A projector has no edge to another projector; that absence is the diagram.

### How each rule is gate-checked

| Rule | Check | What it holds |
|---|---|---|
| dependency direction, 5 | `just lint-arch` over `arch-rules.toml` | A role lists what it may depend on and a role not listed is refused. `core/domain` may depend on `core/domain` and `core/wire` only, so an aggregate cannot link a read model. A `core/read-model` crate never depends on the application layer. |
| 4 | `just lint-one-writer` (`scripts/one-writer-check.sh`), clippy `disallowed-methods`, `arch-rules.toml` | Clippy refuses a kernel started or the store opened outside the daemon; the script confirms every allowed site lives in `crates/root/daemon/ctxloom-daemon` or the store adapter, or is one test's own. In `arch-rules.toml` only `root/daemon` (and the binary, `root/bin`) may depend on `adapters/store` and `adapters/kernel`; the CLI's composition, `root/lib`, may not. |
| 1 | `just lint-handoffs` (`scripts/handoff-check.sh`) | ast-grep over `crates/core/application` and `crates/root` refuses the in-memory hand-offs listed above unless `scripts/handoff-allow.txt` names the declaration with why. An entry that covers nothing fails, so the list only shrinks. |
| 2 | `just lint-projectors` (`scripts/projector-check.sh`) | ast-grep finds each `impl Model` and `impl ProjectorHandler` type and refuses, in the file that defines it, a name owned by another projector's crate. `scripts/projector-allow.txt` lists exceptions with why. |
| client boundary | `just lint-client-boundary` (`scripts/client-boundary-check.sh`), `client-boundary-transitive.toml` | A frontend (`adapters/driving`) may see only the daemon API's client crates (the `client` class), the wire types and the presentation crates. Every other edge is a ledger entry in `arch-rules.toml`, each ending `retires: <unit>`; the check refuses an entry the merge-base lacks, so the ledger only shrinks. The transitive file does the same for a client-class crate that reaches a non-client crate. |

Rule 3 (keyed resends) and rule 6's gating are held by types and tests, not a
script; section 2 says how. `just lint` runs all of the above after
`lint-arch`.

## 2. Rule 6 and the `AgentFeed` port

An agent's LLM context is lossy and cannot be rebuilt, and every input costs
tokens. So an input to it (a message, a wake, hook context, a clear) is an
at-most-once side effect: the daemon records a keyed fact for it first, through
the coordinator, and only a first recording lets the input happen. A restart,
a refold or a resend rebuilds state and never re-feeds. The one input that is
at-least-once is a turn's messages, whose gate fact (`TurnQueued`) is recorded a
step before the feed: those are fed, then recorded fed (`TurnFed`), so rule 6
for a turn reads "at most once more after a crash between the feed and its
record".

The structure that holds this is one crate, `agent-feed-port` (`crates/core/feed/agent-feed-port`), a crate of its own so that the rule is a gate: `arch-rules.toml` has no role that may depend on it, only the `RULE 6` `[[exception]]` entries, and `just lint-arch` refuses any other crate (proved by `scripts/feed-port-rule.selftest.sh`). It holds the token (`Recorded`, `Gate`), the port that takes it (`AgentFeed`, `NoFeed`), the types its methods carry (`ChildMessage`, `MessageDelivery`, `Queued`, `Unsent`) and the errors it refuses with (`FeedError`: `agent-feed-port-closed`, `-io`, `-delivery-unsupported`):

- `AgentFeed` is the one trait whose methods reach an LLM (`send`, `clear`,
  `post_wake`, `hand_context`). Each takes a `Recorded`. A medium implements
  the inputs it takes and the rest refuse; `NoFeed` refuses all. A `send` that
  fails returns `Unsent { error, recorded }`: the unspent token goes back to
  the caller, which records what it did feed and retries the rest.
- `Recorded` is the right to feed once. Its field is private, it has no
  `Default` and no `Clone`, and it is `#[must_use]`. Two `compile_fail`
  doctests on the type prove a caller cannot build one by struct literal or
  by `Recorded::default()`.
- `Recorded::answered(gate, outcome)` returns a token only for
  `DeliveryOutcome::Applied`; a DUPLICATE gives `None`, and the caller does
  nothing. `Recorded::applied(gate, applied)` is the same for a client's
  answer (a bool: applied or not).
- `Gate` names the fact an input is gated by: `ContextRedelivered`,
  `WakeIssued`, `TurnQueued`, `ClearHanded`, `OneShotHanded`. `Recorded::gate()`
  says which a token is for.
- `Recorded::pending()` is the one token not minted from an answer: the token of
  a buffered entry (a `TurnQueued` or `MessagesJoined` the pending-messages
  buffer holds and no `TurnFed` has dropped), which exists only because the
  turn was recorded. Only `daemon-application`'s `feed.rs` may call it:
  `just lint-feed-pending` (`scripts/feed-pending-check.sh`, selftest
  `scripts/feed-pending-check.selftest.sh`) refuses any other path ending
  `Recorded::pending`, tests included. A test mints with
  `Recorded::applied(gate, true).expect(..)`.
- `Recorded::cited(gate, cause)` is the token a session runner holds (design
  D12 (i)): a driven child hosted by a `ctxloom runner` process is told to
  feed or clear citing the page the daemon recorded for it (a `TurnQueued`, a
  `ClearHanded`), and the runner acts on each cause once. It is none for any
  other gate and for a cause that names no page. Only the runner's engine
  feed (`ctxloom-compose`'s `runner/engine.rs`) and the constructor's own
  tests may call it: `just lint-feed-cited` (`scripts/feed-cited-check.sh`,
  selftest `scripts/feed-cited-check.selftest.sh`). A runner tells its engine
  first and records `TurnFed` after (owner ruling 2026-12-09): a runner that
  dies between the two leaves no record, the daemon sends the message again,
  and the agent may see it twice. That window is the owner's amendment to
  "at most once" for a runner-hosted turn, as the daemon's own feed has the
  same window between its feed and its record.

How each gate's token is made:

| Gate | Where the answer is taken |
|---|---|
| `WakeIssued` | the MCP server's wake poster (`act_on` in `mcp-server`'s `wake.rs`) records the wake through `Caller::issue_wake`, and builds a token with `Recorded::applied`; a DUPLICATE is forgotten, not posted |
| `ContextRedelivered` | `daemon-api`'s reactions record `RecordContextRedelivered` keyed by the positions it covers, and build the token from the coordinator's `delivery` |
| `ClearHanded` | the daemon's run loop records `RecordClearHanded` (external id `clear-handed:<session>:<clear_id>`) before it hands the clear to the child, and builds the token with `Recorded::answered`; a DUPLICATE answer returns `Taken::Done` without a clear |
| `TurnQueued` | the turn feed, below: the daemon's `deliver` takes the token from the answer to `QueueTurn` (`Recorded::answered`); its `feed` takes `Recorded::pending()` for an entry the buffer holds |

**ClearHanded.** The fact is recorded before the hand. A daemon that dies
between the record and the hand loses the clear and never hands it twice
(`RecordClearHanded` in `sessions/v1/daemon.proto`); the board retires the
clear on the fact. A record that COMMITTED is handed: `Daemon::clear` treats a
`Projection` or `Downstream` failure after the commit as the first recording,
because its retry is answered DUPLICATE and would hand nothing; only a failure
that committed nothing is retried.

**The woken set.** `WakeIssued` carries `woken`, the ids of the pending messages
the wake is for. `SessionState.woken` folds it (kept in the order woken, deduplicated) and
drops an id once `MessagesDelivered` covers it. A restarted poster starts from
that folded set, so it does not wake for the same messages again.

**The turn feed.** A turn is two records and a feed: `QueueTurn` records it
(`TurnQueued`, or `MessagesJoined` for a steer taken into the turn in flight, on
the run's stream), the daemon puts its messages into the child's conversation,
and `RecordTurnFed` records that it did (`TurnFed { turn, message_ids }`, keyed
`fed:<run>:<turn>:<first message id>:<count>`, recorded while the run is live;
the run aggregate folds nothing from it). FEED, THEN RECORD FED, so a turn is
at-least-once: a crash between the two feeds it once more, usually to a new
incarnation that never saw it, and a turn nothing fed is never lost.

`pending-messages` is the buffer. It folds each `TurnQueued` and `MessagesJoined`
as an unfed entry of its run (the turn is the page's sequence) and drops
messages on a `TurnFed`, or on the engine's own `TurnStartedRecorded` or turn
end naming them (a turn failed by the loss of its host, class `RunnerLost`, is
no feed); a partial feed's record drops the prefix and the rest is fed as
steers. A run that ends with entries unfed gives its messages back as pending,
and the session's next run is given them; a closed session or a tombstone drops
them. `unfed(run)` and `unfed_runs()` list the entries in stream order and
withhold an entry whose `MessageSent` is not folded yet, with those behind it.

Each plan round, per hosted live run: the clears first, then `Step::Feed` (the
run's buffered entries), then `Step::Deliver` (the `QueueTurn` the delivery
policy gives the session's pending messages, and the messages it carries). The
daemon's `feed` (`daemon-application`'s `feed.rs`) sends each entry's messages
in order, the first with its turn's delivery and the rest as steers, and records
the prefix the child took as `TurnFed`; a send the child refuses (`Unsent`)
stops that run for the round and the rest stays buffered, and a run behind on its
buffer is given no new turn that round. `deliver` records the `QueueTurn` and
feeds from its answer, a DUPLICATE answer feeding nothing now (an earlier attempt
recorded the turn, and the buffer feeds it). A conversation that already took a
message id answers `Queued::Already`, which counts as fed. A draining daemon
still feeds what is recorded and holds every delivery but its drain guidance.

**A fed record states the past.** `RecordTurnFed` is accepted on an enqueued run
whether or not it is still live. A run that ends between the feed and its record
has its unfed entries given back (pending again, for the next run); the record
that follows the end drops them and consumes the messages again, so the next run
is not handed what the child already took.

## 3. The outbox

A hook or command that cannot reach a daemon does not drop what it observed or
wanted. It holds it on disk, in one place, and a later process delivers it.

- **Two sinks, one spool.** `run_ports::FactSink` delivers a fact book;
  `run_ports::CommandSink` delivers a held keyed command. Both answer a
  `Delivery`. A session's hold is one file,
  `<ctxloom home>/.ctxloom/held/<session root>.held` (`fact-spool`'s `Spool`),
  whose records are `HeldEntry::Fact`, `HeldEntry::Command` or `HeldEntry::Gap`
  in the order held. A command and a fact held for one session therefore reach
  the daemon in the order they were held.
- **FIFO flush.** `runs_application::Flush` takes a hold (`HeldFacts::take`
  under a flush lock taken at once or skipped, never waited for), delivers each
  record in held order, and settles the batch with a `Fate` per record. A command
  on its way in flushes every session's hold under its home, within a bound,
  when its version is not older than the daemon's (`command_flushes`).
- **What a `Delivery` does to a record.** `Applied` and `Duplicate` settle it
  (`Fate::Cut`; a DUPLICATE means the daemon had it by its key, so a flush
  that crashed before settling is safe to redo). `Refused`, `Parked` and
  `NoSuchSession` are final answers that are no record: the record is set
  aside (`Fate::SetAside`) into the hold's set-aside part and said once on
  stderr, never retried and never dropped silently. `Unavailable` and
  `TimedOut` are unsettled: the flush stops there, and that record and every
  one after it stay held.
- **What the client sees.** `OutboxPhase` (and `SessionOutbox.Phase` on the
  API) has three values. QUEUED is never a fact, because it begins while no
  daemon is reachable: the client that holds the record says it. DRAINING is
  sent live by the flusher (`RecordOutboxDraining`) before it delivers a batch
  and is never itself held. CLEAR (or QUEUED again, when records were passed
  over) is recorded after the batch settles (`RecordOutboxFlushed`). These are
  facts on the session's own stream, so every surface reads one folded
  `OutboxState`. The hook's one-time notice that an outbox cleared is itself
  gated (`RecordOutboxNoticeSaid`, rule 6).

## 4. The daemon's lifecycle

```mermaid
stateDiagram-v2
    [*] --> PHASE_STARTING: bound and advertised
    PHASE_STARTING --> PHASE_SERVING: probes passed, readiness SERVING
    PHASE_SERVING --> PHASE_DRAINING: drain asked
    PHASE_SERVING --> PHASE_STOPPING: plain stop or loop ended
    PHASE_DRAINING --> PHASE_STOPPING: a plain stop is taken or the loop ends
```

`ctxloom.v1.Daemon.Phase` (`proto/ctxloom/v1/daemon.proto`) says where the
daemon is, told from its own transitions, because `grpc.health.v1` alone cannot
say whether NOT_SERVING means starting or leaving. `daemon status` shows it.

- **Liveness and readiness are two health services.** Liveness (`""`) is
  SERVING while the daemon's loop beats (`heartbeat.rs`); a loop that stops
  beating turns it NOT_SERVING. Readiness (`ctxloom.v1.Ctxloom`) is NOT_SERVING
  from bind until start-up is done (`Readiness` in `serve.rs`). A client reads
  NOT_SERVING as "wait and try again".
- **The store probe.** `probes::Probes::computed()` lists the services the
  daemon probes before it is ready; today that is `Probe::EventStore`, run
  through the store port's own `health`. `become_ready` runs them once. All
  passing gives phase SERVING and readiness SERVING; one failing leaves it
  STARTING and NOT_SERVING, the failed probe named in `Daemon.readiness` and
  the log.
- **NOT_SERVING on a drain.** From the round that takes a plain stop or a
  drain, `begin_leaving` flips readiness to NOT_SERVING, so a client waits for
  the successor. The phase is DRAINING for a drain and STOPPING for a plain stop
  or the loop's end; STOPPING wins when both hold. A draining daemon refuses new calls
  (`ctxloom.v1.DaemonDraining`); see `docs/clients.md`.
- **`daemon supervise`.** A client that finds no daemon starts one under this
  hidden verb (`ctxloom-wiring`'s `daemon/supervise.rs` and `supervise_run.rs`).
  The supervisor holds its own lock (`SUPERVISOR_LOCK_FILE`, so one runs per
  daemon directory and `supervisor()` finds it) and runs `daemon serve` as its
  child; the SERVER takes the single-instance lock before it opens the store and
  holds it for its life (a supervisor killed outright leaves a server serving
  under it, and a newer build's server waits in `instance` for the older to
  let go), classifying how it ended (`Exited`: `Clean`, `Held`, `Crashed`). A
  crash is restarted on a doubling backoff (`BACKOFF_FIRST` to `BACKOFF_MAX`);
  `CRASH_CAP` crashes within `CRASH_WINDOW` end supervision as `Ended::CrashLoop`.
  It fails fast in two cases. Before every start it asks `Means::configured`
  (`ctxloom_compose::daemon::home_config`, the one reader of the home config);
  one that does not read ends supervision as `Ended::Misconfigured` with no
  server started, after the supervisor lock is taken (a lost lock still means "wait for the
  holder"). And a FIRST server that exits, or is killed as wedged, before it was
  seen serving ends it as `Ended::NeverServed`; a server that served keeps the
  backoff and the cap. Both end as `LibError::DaemonConfigUnreadable` or a
  `NoRuntime` failure, exit 32, never the 48 that `spawn_waits_on` reads as "lost
  the lock, wait". The waiting client learns why by the existing path:
  `wait_for_daemon` returns `Waited::Died`, `Unreached::Exited` renders the log
  tail, whose last line names the config. `daemon serve` checks `home_config` as
  it starts too (`Unserved::Misconfigured`).
  It reads the child's health and phase every `HEALTH_EVERY`; a server that does not answer, or says
  NOT_SERVING while it should serve, is killed by pid after `GRACE` and restarted
  as a crash, and one still `STARTING` gets `START_BOUND` before that counts. A
  draining or stopping server is never killed for it (`Phase::Leaving`).
  Its pids are `supervisor.pid` and `server.pid` (`SUPERVISOR_PID_FILE` in
  `ctxloom-compose`'s `files.rs`); `daemon.log` takes its stderr, and every line of it is one envelope (the daemon's and the supervisor's words are `ctxloom.cli.v1.DaemonLog` answers, a verb's note one with the diagnostic in `notes`, its failure the envelope carrying `error`), all written by `ctxloom-presentation`'s one writer. The clock, child,
  health reader, signals and kill are handed in (`Means`), so a test forces each
  race without waiting.
- **The broker (`daemon.broker`).** With `daemon.broker: on` in the home config
  (the home's alone; `off` is the default) the supervisor runs a pinned,
  sha256-verified nats-server as the server's sibling: started first, ready
  before the server is spawned, stopped last (`broker.rs`, `broker_run.rs`;
  one set of docs for both builds, as it destroys no event-store history). The
  program is `nats-server` BESIDE the ctxloom executable, never found on PATH,
  and its version must be the one `nats-server.pin` names, or the watch gives
  up with `ctxloom-wiring-broker-missing` or `-version`. It listens on
  127.0.0.1 on a port it picks, takes a token minted at every start (in
  `broker.conf`, 0600, never on the command line), and is READY when JetStream
  answers an account-info request (`async-nats`), not when the process exists
  (`ctxloom-wiring-broker-unready` past `READY_BOUND`). A client reads where it
  is from the broker record `daemon/broker` (0600: pid, url, token, version),
  written once it answers and removed when it is gone. Its store
  (`daemon/broker-store/`) is a cache, wiped at EVERY broker start after any
  broker an earlier supervisor left (`broker.pid`) is killed; its log is
  `daemon/broker.log`. A broker crash or wedge is restarted under the
  server's own policy (`backoff`, `crashes_after`, `CRASH_CAP`); a server
  crash never touches it. Past the cap the supervisor gives up on the broker
  (`broker.gaveup`, `ctxloom-wiring-broker-gave-up`) and KEEPS supervising the
  server, which serves without a live broker until the next supervisor. At a
  stop the server ends first, then the broker. `daemon status` says it
  (`broker.rs`'s state read from `broker.pid`, the record and `broker.gaveup`:
  starting, ready, restarting, gave-up with its code; json under `broker`
  beside `daemons`, never the token), and `ctxloom doctor`'s `broker` row
  checks the sibling exists, is the pinned version and is the pinned file
  (SHA-256 of the file, the pin's `binary-sha256-*` rows; `-missing`,
  `-version` and `-altered` codes in its detail). The DAEMON initialises its
  own link (`ctxloom-daemon`'s `broker_link.rs`): at its start, with the
  switch on and a record, it reads the record once, connects an async-nats
  client with the token (the client reconnects by itself to the same address
  and token when the broker restarts, as the supervisor keeps both for its
  life), and builds angzarr's `NatsTransport` over it with ctxloom's own
  stream `CTXLOOM` and subject prefix `ctxloom`; `daemon status` says the
  connection (url, connected, since, the names) from `Daemon.broker`. It makes
  no stream and publishes and subscribes nothing until angzarr's catch-up from
  the store lands, and is not yet handed to angzarr's App. With the switch off
  or no record the daemon is as it was.
- **The scopes (`daemon.scope`, `daemon.engine_memory_max`, `daemon.engine_swap_max`).**
  A process shares its launcher's cgroup, so when memory runs out and one
  runaway is killed, systemd's default `OOMPolicy=stop` stops the WHOLE scope
  the launcher lives in (a terminal's, with the daemon and every session in
  it). The `scope-systemd` crate is the only one that knows `systemd-run`: it
  starts the daemon in a transient user scope of its own (`OOMPolicy=continue`)
  and places each engine process in one of its own capped at `MemoryMax` and
  `MemorySwapMax` with `OOMPolicy=continue`, so a runaway engine meets its own
  cap and dies alone. `systemd-run --scope` execs, so the pid, stdio and
  signals are the command's. The home config's alone: `daemon.scope: on|off`
  (default `on`), `daemon.engine_memory_max` (default `8G`; a systemd size, or
  `none` for no cap and no engine scope) and `daemon.engine_swap_max` (default
  `1G`; `none` lifts the limit); the variables `CTXLOOM_DAEMON_SCOPE`,
  `CTXLOOM_ENGINE_MEMORY_MAX` and `CTXLOOM_ENGINE_SWAP_MAX` override them, and
  a word that is no setting is named (`scope-systemd-bad-setting`) and the
  defaults hold. They are read when the daemon is started, and handed to it
  and to each runner in their environment. Where no systemd user manager is
  reachable (no `systemd-run`, no user bus: a container, macOS) the command
  runs as it is, and the daemon's log or the command's stderr says so once
  (`scope-systemd-no-systemd-run`, `scope-systemd-no-user-bus`); a launch
  never fails for want of a cap. A cap-killed engine ends as any killed
  process does (signal 9). Not covered: engines inside a container, which sit
  in the container runtime's own cgroup. Outside the product, `scripts/engine-cap.sh`
  and `just guard-user-oom` do the same for engines ctxloom does not start and
  for the user manager's default.
- **The stalled-stop kill.** A plain `daemon stop` of a daemon that holds the
  store but does not answer its health check waits `stalled::GRACE`, then kills
  its pid without verifying what the process is (`stalled::Ended`: `Recovered`,
  `Killed`, `Survived`). A supervisor over it is first asked to end
  supervision, so the kill is not read as a crash.

### After an abnormal daemon exit

A daemon that dies abnormally (SIGKILL, a crash, a lifeline's `process::exit`)
reaps nothing: no one is left to ask an engine to stop. What happens to the
runs it held then depends on who holds the run's lease, and the next daemon's
start-up sweep (`Daemon::start_up`, `sweep`) judges each run on that alone.

- **A terminal session is adopted.** Its engine runs under the user's
  `ctxloom run` frontend, not the daemon, and the frontend holds the lease. The
  sweep leaves the run and records nothing: the daemon's liveness (in memory) gives
  the lease its time from the daemon's first sight of it, and the frontend's
  next `RenewLease` keeps it. A frontend that stays silent past its lease's
  time has its lapse recorded (`RecordLeaseLapsed`), which ends the run. The
  frontend renews to the new daemon,
  the engine's hooks reach it (a hook that finds no daemon starts one), the
  MCP server's watch reopens, and messages sent after are delivered by the next
  hook, once. The run is never ended `RunnerLost` while its frontend lives
  (`adopt.rs`).
- **A hosted child is re-hosted, never adopted.** Its engine runs on pipes the
  daemon owns, so it ends with them (its input ends with the daemon; claude
  exits on it) and no later daemon can reattach. A lease the daemon held is
  not adopted: the sweep ends the run `RunnerLost`, fails its turn in flight
  with class `RunnerLost`, and re-hosts the child as the session's next
  incarnation (cause `rehost`, `rehost.rs`), within the re-host budget (past
  it the child stays ended and its owner is told). The turn the lost run owed is
  fed again from the pending-messages buffer, at least once (section 2).

The values (backoff, cap, window, grace, start bound) are stated in README's
["The daemon"](../README.md#the-daemon) and are the constants named above.

## 5. Admission

As built: the daemon agrees to a call by the proto packages the call OFFERS in
its `ctxloom-api` request header, not by build and not by the body. It is HTTP
proactive content negotiation (RFC 9110, section 12) with ALPN's shape: the
client's offer goes in the request, the answer echoes the packages agreed, and
no match is a refusal that says what would have been accepted.

- **Grammar.** `daemon-proto`'s `Packages` reads and writes the header's list
  (`ctxloom.v1,ctxloom.sessions.v1`: one package per family, order
  meaningless, absent or blank means no offer).
- **The judge.** `daemon-api-contract`'s `negotiate(accepts, offered)`
  (`revision.rs`) is pure and reads headers alone. Each offered package must
  lie in its family's `[floor, current]` range, and the `ctxloom` family must
  be offered. It answers `Agreed { packages, lifted }` or a refusal.
- **The wrapper.** `daemon-api-grpc`'s `Negotiated` is a tower service that
  judges EVERY request, callerless RPCs and the coordinator's `Handle` and
  `HandleSync` included, and echoes `Agreed.packages` in the answer's own
  `ctxloom-api` header. A tonic interceptor cannot write a response header,
  which is why it is a wrapper (`Gated` and `Warned` are the others). The
  stack is `Gated<Warned<Negotiated<CtxloomServer>>>`: the bearer first, so a
  caller that is not the user learns nothing of the API. A run's service is
  `RunGated<Warned<Negotiated<..>>>`, and the coordinator is served through
  `gated(negotiated(..))` by the `front` `ctxloom-daemon` hands the hook
  listener. `grpc.health.v1` stays outside and unjudged. `Calls::agreed` is
  the use cases' no-op hook; the daemon says each lift in its log.
- **Refusals.** FAILED_PRECONDITION, each carrying `accepts` (the ranges):
  `ClientRevisionNewer` (a package above the family's current, or a family the
  daemon does not know), `ClientRevisionUnliftable` (below the floor, or no
  `ctxloom.v1`) and `ClientRevisionUnoffered` (no header, or one that does not
  read). The wire rule is in `docs/clients.md`, "The packages a client offers".
- **Who offers what.** The offer is injected: `daemon-client` and
  `hook-sink-grpc` (driven adapters) cannot see the family table, so
  `ctxloom-compose` supplies it (`own_offer`) and the clients attach it to
  every request. The lifecycle calls, `GetDaemon` and `StopDaemon`, offer the
  `ctxloom` family alone, a client-side rule that lets a newer client still
  ask an older daemon to stop when it is idle.
- **Held work.** A hold records the offer each fact and command was written
  under (`HeldFact.offer`, `HeldCommand.offer`), and a flush sends it per
  entry, so a later flush by another process offers what the writer did. A
  hold written before that is read as the flusher's own offer (the held
  format's `CTXHELD\x03` upcaster). A flush that meets a daemon older than the
  offer (`ClientRevisionNewer`) leaves the entry held; one the daemon can never
  take (`ClientRevisionUnliftable`, `ClientRevisionUnoffered`) is set aside
  with the daemon's words.

A command separately reconciles builds before it calls, and admission is by
compatibility, not by build (the Captain, 2026-12-15; it supersedes
OD-61/OD-62 for admission). A daemon that hosts nothing is replaced by a
command of another build, so the installed build takes over; a daemon that
hosts live runs is never stopped for its build, and is used when it accepts the
command's offer. It refuses the command, `daemon-api-client-version-skew`
naming the package, only when it does not. A frontend and a runner offer their
packages on every reconnect and attach likewise; a frontend that is refused
says so loudly and retries, and a runner is not redialled to a daemon of
another build (its run is re-hosted as a new incarnation). The stamp decides
nothing but replacing an idle daemon, so an older client replaces an idle newer
daemon. The hook hold's `newer` order is separate again (section 3).

## 6. Typed errors

An error is a code plus args, end to end, and is turned into words only at the
edge.

- **The type.** Every error type implements `coded_diagnostic::Diagnostic`:
  a stable crate-prefixed `code()` (written `code!("...")`) and `args()`, a
  list of named `Arg` values (text, integer, or `Arg::Nested` for a wrapped
  cause). `coded_diagnostic::display` is the `Display` of each; it does not
  carry the English.
- **Nested causes.** A wrapped cause stays a diagnostic. On the wire
  it is flattened to the cause's code plus its args under `<name>.<arg>`
  (`run_control::client::flat_args`; `ctxloom.v1.Cause` in `library.proto`:
  `code` plus `args`), and rebuilt on the other side
  (`daemon_ports::report_of_pairs`, `refusal.rs`'s `cause_report`), so the
  cause renders from its own catalog.
- **Across the daemon API.** A refusal is a typed message in the status details;
  a failure the daemon can explain is an `ErrorInfo` whose `reason` is the code
  and whose `metadata` is the args (`ApiError::Diagnosed`, and
  `docs/clients.md`, "Refusals and failures"). The client rebuilds the
  `Report` and renders it.
- **At the edge.** Each crate that has messages carries a
  `locales/en-US/messages.ftl` and an `EN_US` source, and the binary composes
  them (`Catalog::en_us` over `ctxloom_wiring::catalog_sources()`, the daemon's
  and its own, in `crates/root/bin/ctxloom/src/main.rs`). A message is looked up by code,
  with the args as Fluent variables (`{ $daemon }`), and a `-fix` message may follow the
  code's own. No code string is compared to decide behavior; branch on the
  typed value.
- **Test.** The binary's catalog test (`catalog.test.rs`) holds that every
  diagnostic code is prefixed with its crate's name, has an en-US message in
  that crate's `locales/en-US/*.ftl`, and that the message uses exactly the
  diagnostic's args.
