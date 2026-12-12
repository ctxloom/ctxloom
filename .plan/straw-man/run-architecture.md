# How a ctxloom "run" works today (origin/main 495e59a93 snapshot)

Source read: scratchpad/src (snapshot). Citations are crate + symbol. Tags: VERIFIED = read in code/doc
comments at the cited symbol; INFERRED = deduced from several reads, not traced end to end.

## 0. Headline

There is no "run client" process for production sessions today. The daemon-side design the owner
describes (a per-session RUNNER process dialling the daemon's `RunnerService`) exists, but is
switched OFF outside test builds. In production:

- a PRIMARY (human terminal) session's client is `ctxloom run` acting as a thin FRONTEND: it gets a
  fully prepared `Launch` from the daemon, execs the engine's TUI on the terminal with inherited
  stdio, and reports start/exit/lease. It hosts no MCP server and speaks no JSONL to the engine.
- a HOSTED CHILD has no client process at all: the daemon itself spawns the engine process and
  drives it over stdio (claude stream-json JSONL / opencode ACP).
- ctxloom's MCP server is a separate process (`ctxloom mcp serve`) that the ENGINE spawns over stdio,
  from an MCP config file the launch wrote; it talks to the daemon.
- hooks (`ctxloom hook <engine> execute <Event>`) are separate processes spawned by the engine; they
  talk to the DAEMON (never to a run process).

## 1. Processes

| Process | Started as | Spawned by | Notes |
|---|---|---|---|
| Daemon (one per user/account) | `ctxloom daemon serve` | any client/hook that finds none serving (started if none, within the hook bound) | single-instance lock; one store (sqlite) for all projects. `ctxloom_daemon::serve` module doc. VERIFIED |
| Primary frontend | `ctxloom run` (no `--one-shot`) | the human | `ctxloom_compose::frontend::client_terminal`, `run_control::frontend::Frontend`. VERIFIED |
| Primary engine TUI (`claude` / `opencode`) | the launch's program+args+env+cwd exactly | the frontend (`Tty` over `host_launcher::HostLauncher`, `RunnerLauncher::start`) | stdio = the user's terminal. VERIFIED |
| Hosted child engine | claude: one long-lived `claude -p --input-format stream-json --output-format stream-json --verbose --replay-user-messages`; opencode: `opencode acp` | the DAEMON (`daemon_application::Daemon` spawn path: `starts.start(&spec, &made.launch, launcher)` -> `ChildEngine::start`) | `engine_claude::child` module doc; `engine_opencode::child` module doc. VERIFIED |
| One-shot engine (`ctxloom run --one-shot`, titler, distiller) | one `claude -p` per turn (turn-as-command), prompt on stdin, stream-json on stdout | the DAEMON (`ctxloom_daemon::hosted_oneshots`, `daemon_application::OneShots`, `run_application::one_shot`, `run_launcher::Launcher`) | `engine_claude::drive` module doc. VERIFIED |
| One-shot client | `ctxloom run --one-shot` | the human/script | `run_control::client` (CreateRun{ONE_SHOT} + WatchRun); starts no engine. VERIFIED |
| ctxloom MCP server | `ctxloom mcp serve` (primary) / `ctxloom mcp serve --no-wake` (hosted child) | the ENGINE, over stdio, from `--mcp-config <home>/ctxloom-mcp.json` (claude) or `opencode.json` `mcp.ctxloom` (opencode) | `engine_claude::drive::mcp_config`, `surface_ports::{ctxloom_server_args,hosted_server_args}`, `engine_opencode::carried::with_ctxloom`, `mcp_server` crate doc. Stateless; no store. VERIFIED |
| Hook process (per hook firing) | `ctxloom hook <engine> execute <NativeEvent>` | the ENGINE (claude: `--settings <home>/ctxloom-hooks.json`; opencode: plugin `plugins/ctxloom.js` spawns it) | `hook_cli` crate doc, `engine_claude::hooks::route`, `engine_opencode` lib doc + `plugin.js`. VERIFIED |
| Statusline | `ctxloom hook <engine> execute statusline` | claude | renders HUD; asks daemon `ListApprovals` only if one is already serving (`ctxloom_compose::hook_asks`). VERIFIED |
| Runner (TEST BUILDS ONLY) | hidden `ctxloom runner --endpoint --cert --bootstrap --run --session --engine [--transcripts]` | the daemon (`ctxloom_compose::daemon::runner_hosts::ProcessHosts`, detached) | dispatched in `ctxloom` `main` before the CLI; daemon only uses it when `ctxloom_daemon::runner_hosting::hosting_runners` is true, which is `false` under `#[cfg(not(feature = "test-support"))]` and otherwise needs `CTXLOOM_TEST_HOSTING=runner`. VERIFIED |

"Runner mode is off outside test builds": CONFIRMED. `hosting_runners` returns false without
`test-support`; `Runners::switched` is then None, the `RunnerService` is not mounted
(`ctxloom_daemon::serve::listening`, `runners.map(Runners::served)`), and `Daemon.runners` is None so
the spawn path takes `starts.start(..)` (`daemon_application::Daemon` field `runners: Option<RunnerHosting>`, doc "none, it hosts them itself"). VERIFIED

Who spawns whom:

- Primary: human -> `ctxloom run` (frontend) -> engine TUI -> {`ctxloom mcp serve`, `ctxloom hook ...` per event}. Daemon is separate (found via discovery file, or started).
- Hosted child: daemon -> engine (piped stdio) -> {`ctxloom mcp serve --no-wake`, `ctxloom hook ...`}.
- One-shot / titler / distiller: daemon -> `claude -p` per turn -> {mcp serve, hooks}. (`ctxloom run --one-shot` is only a client.)
- Test-only runner mode: daemon -> `ctxloom runner` -> engine (piped stdio) -> {mcp serve, hooks}.

## 2. Channels

The daemon has ONE listener: loopback TCP, TLS with a self-signed cert pinned by clients, a USER
bearer from the 0600 discovery file (`ctxloom_daemon::serve::listening`,
`hook_listener::HookListener::serve_tcp_beside`, `hook_listener` crate doc). Mounted on it:

1. angzarr `CommandHandlerCoordinatorService.Handle` (writes: command/fact books), behind
   `runs_application::UserGate` (and `DaemonBearers`). Only `Handle` is served. VERIFIED
2. Daemon API: `ctxloom.v1.Ctxloom` and `ctxloom.v2.CtxloomService` (`proto/ctxloom/v1/daemon.proto`,
   `v2/daemon.proto`; `daemon_api_grpc::services`). VERIFIED
3. `ctxloom.runner.v1.RunnerService` (Attach, Turn, Record, Send) - only in runner mode (test). VERIFIED

Links:

| From -> To | Channel | Server | What |
|---|---|---|---|
| `ctxloom run` frontend -> daemon | Daemon API gRPC | daemon | `CreateRun{mode=TERMINAL, holder="frontend:<pid>"}` -> answered with the prepared `Launch`; `WatchRun` (stop requests, notices, end); `WatchApprovals` (bell for asks); `RenewLease` (in-memory liveness only). VERIFIED (`frontend::terminal`, `renew`, `tell_of_asks`, `follow`) |
| frontend -> daemon | coordinator `Handle` | daemon | its reports as runs facts: `RecordRunnerStarted`, `RecordRunExited`, `RecordLaunchFailed`, `RecordLeaseTaken`, keyed `started:<run>`, `exit:<run>`, `launch-failed:<run>`; held in the session's on-disk hold if no up-to-date daemon. VERIFIED (`run_control::frontend` doc, `DaemonReports`, `ReportAt`) |
| frontend -> engine TUI | process spawn, inherited terminal stdio | - | no protocol. VERIFIED |
| `ctxloom run --one-shot` -> daemon | Daemon API `CreateRun{ONE_SHOT}` + `WatchRun`; stop via `runs.RequestStop` keyed `stop:<run>` | daemon | VERIFIED (`run_control::client` doc) |
| daemon -> hosted child engine | piped stdio: claude stream-json JSONL (stdin messages, stdout events); opencode ACP JSON-RPC lines | - (daemon is the client) | VERIFIED (`engine_claude::child`, `engine_opencode::child`) |
| daemon -> one-shot engine | prompt on stdin, stream-json on stdout, one process per turn | - | VERIFIED (`engine_claude::drive`) |
| engine -> `ctxloom mcp serve` | MCP over stdio | the mcp serve process (spawned BY the engine) | VERIFIED |
| `mcp serve` -> daemon | Daemon API gRPC as the session's caller (`daemon_api_client::Caller`, identity from `CTXLOOM_SESSION`) | daemon | tools -> e.g. `CreateHandOff` (child_launch), `CreateApproval`/`WaitApproval` (approval_prompt), `SendMessage`, `CloseSession`, `GetTranscript`, `AssembleContext` ... VERIFIED (`mcp_server` crate doc) |
| `mcp serve` (primary only) -> engine TUI | claude's messaging socket (`CLAUDE_CODE_MESSAGING_SOCKET`, NDJSON post) | claude | terminal WAKE: watches `WatchSession`, records `WakeIssued`, posts a user line that starts a turn. VERIFIED (`mcp_server::wake`, `engine_claude::messaging`) |
| engine -> hook process | exec, payload JSON on stdin, answer on stdout | - | VERIFIED |
| hook -> daemon | (a) coordinator `Handle` with the USER bearer: the observations as session facts (`runs_application::capture::Capture`, `ctxloom_compose::capture::{daemon_sink,HoldingRecording}`); (b) Daemon API `DeliverHookContext` (prompt/tool hooks: pending messages + owed context, recorded delivered by the daemon BEFORE it returns them) (`ctxloom_compose::hook_messages::DaemonHookContexts`); (c) Daemon API reads `ListAgents`/`ListProfiles`/`ListSkills` (`ctxloom_compose::hook_library`) | daemon | VERIFIED |
| `ctxloom runner` <-> daemon (TEST ONLY) | `RunnerService.Attach` (bidi control), `Turn` (bidi per turn), `Record` (unary facts); `Send` unused by the runner | daemon | VERIFIED (`ctxloom_compose::runner::link`) |

### The hook path, concretely (VERIFIED)

1. Engine fires `ctxloom hook claude-code execute UserPromptSubmit` (etc.).
2. In the HOOK process, `hook_cli::execute` -> `setup_application::Setup::execute_hook`: the engine's
   codec decodes the payload into a unified `HookEvent` and computes the answer IN-PROCESS
   (session_start: harp marker + nudge; turn_start: one `DeliverHookContext` call; post_tool: skill
   mates via library reads). So decision logic runs in the hook process; only data comes from the
   daemon. The hook never opens the store.
3. The observations (`runs_application::capture::observe`, keyed by `Observation::external_id`,
   derived from the event) are delivered to the DAEMON's coordinator `Handle`
   (`hook_relay::Recording`, `ctxloom_compose::capture::HoldingRecording`), user bearer, within
   `HOOK_BOUND`; fail-open; when the daemon is unreachable/older/unsettled they are HELD in the
   session's on-disk hold (`runs_application::hold::Holding`, fact-spool) and flushed FIFO by the next
   hook/frontend/command.
4. The daemon's kernel applies them to the session aggregate stream; read models fold them; the
   daemon loop (`Daemon::tick`) reacts.
5. Stdout answer goes back to the engine; no ack call (`hook_cli::execute::deliver`).

There is no run-process server for hooks: `run_ports::hook` doc: "no host run serves a listener of
its own, mints a credential of its own or tells its engine an endpoint, a bearer or a certificate"
(slice 4 U7). `CTXLOOM_ENDPOINT`/`CTXLOOM_BEARER`/`CTXLOOM_TLS_CERT` are kept only for the planned
container arrival (M10b); a hook that sees them delivers only there (`ctxloom_compose::capture`
`HookSink`). The engine is told only `CTXLOOM_SESSION` (resource name) and `CTXLOOM_RUN`. VERIFIED

## 3. Host side (daemon)

Per run, durable (angzarr event store, one sqlite store, `ctxloom_daemon::serve`):
- the RUN aggregate stream (`proto/ctxloom/runs/v1/runs.proto`: EnqueueRun, LaunchSpec (sealed env),
  QueueTurn/TurnQueued, MessagesJoined, RecordTurnFed/TurnFed, RecordRunnerStarted,
  RecordTurnStarted/Completed/Failed/Cut, RecordRunExited, RecordLaunchFailed, RecordRunnerLost,
  RecordLaunchOrphaned, Lease{Taken,Renewed,Released,Graced,Lapsed}, RequestStop, Title/Distill
  written, RunnerAttached/RunCredential ...). VERIFIED (message list)
- the SESSION aggregate stream (sessions domain: hook observations, LaunchChild, DeliverMessages,
  MessagesDelivered, WakeIssued, ClearHanded, OneShotHanded, names). VERIFIED (via gate/feed docs)
- distill-run streams for distills (`Gate::OneShotHanded` doc). VERIFIED

Read models it folds (crates/core/read-model): `pending_launches` (runs owed a runner, leases),
`pending_messages` (buffer of recorded-but-unfed turns), `daemon_board`, `session_index`,
`session_timeline`, `pending_approvals`, `held_projection`, `trust_index`, `library_checkout`,
`scheduler_due`, owed contexts (`daemon_application::owed`). VERIFIED (fields of `Daemon`)

In memory (lost on restart, rebuilt from the store):
- `Daemon.hosted: BTreeMap<run, Hosted>` - each hosted child's `ChildControl` (the stdio handle,
  which is also its `AgentFeed`), identity, session lock, checkout, ids the engine only HELD.
  VERIFIED (`daemon_application::daemon::Hosted`)
- `Liveness` - when each frontend lease was last renewed; `RenewLease` records nothing; only a lapse
  is recorded (`RecordLeaseLapsed`). VERIFIED (`daemon_application::liveness`, `lease`)
- runner mode only: `daemon_api_grpc::Registry` (one control sender per run, offered
  `LaunchContext`s) and its `Turns` table (`daemon_api_grpc::runner_turn::Turns`: per (run,turn)
  waiting feeds, unanswered ids, open stream epoch, given-back ids). VERIFIED

What it serves "to the run client": for the primary frontend - the prepared `Launch` (program, args,
whole env, cwd, session lock path; session home already written with hooks/MCP config) in the
`CreateRun` answer, then `WatchRun` events and `WatchApprovals`. The daemon "decided everything
about the session" (`run_control::frontend` doc). Planning (library dry run, context assembly,
enqueue judgement, name claim, session mint, home setup) runs in the daemon
(`ctxloom_daemon::hosted_terminals::HostedTerminals`, `daemon_application::Terminals`). VERIFIED

Leases: a child's run is the daemon's lease from enqueue; a primary's is taken by the frontend
(`Report::LeaseTaken`) and renewed by `RenewLease`; daemon start judges every run by its lease and
reaps lost ones (`RecordRunnerLost`, `run_launcher::Reaper`). VERIFIED

## 4. The "run client"

### Primary frontend (`ctxloom run`) - production
State: run lock + session lock (held for TUI life), lease holder id + renew timer, the `Running`
handle of the TUI, follow/asks watches, the session's on-disk hold (shared with hooks). Decides:
nothing about the session; only start TUI, report, stop the TUI on a `WatchRun` stop or
SIGHUP/SIGTERM (grace then kill). Feeds the engine: nothing - the human types; agent messages reach
a primary via hooks (`DeliverHookContext` on UserPromptSubmit/PostToolUse) and the MCP server's
wake post. Reports: four keyed runs facts via `Handle`. VERIFIED

### Hosted child - production: the daemon IS the run client
`Daemon::tick` plans/claims/starts the child, then `daemon_application::feed`: `QueueTurn` records
`TurnQueued` (key `send:<trigger>`), the message is written to the child's stdin via
`AgentFeed::send(Recorded, ..)`, then `RecordTurnFed` records `TurnFed`. The child's stdout
observations are recorded as run/session facts by `daemon_application::recorder::Recorder` (via
`Ears`), using `runner_core::fact_of` + `runner_core::written` - the same records/keys a runner
would write. VERIFIED

### The LLM-input gate (`agent_feed_port`)
- `Recorded` is a non-Clone token, mintable only by `Recorded::answered(gate, outcome)` (only
  `DeliveryOutcome::Applied`, never DUPLICATE), `Recorded::applied`, `Recorded::pending()` (only in
  the daemon feed module; `just lint-feed-pending`), and `Recorded::cited(gate, cause)` (only the
  runner's engine feed; `just lint-feed-cited`). `arch-rules.toml` restricts which crates depend on
  the crate. VERIFIED
- Gates and their keyed facts (`agent_feed_port::Gate`): `TurnQueued` (`send:<trigger>`),
  `MessagesDelivered` (`handed:<session>:<epoch>:<nonce>:<ids>`), `WakeIssued`
  (`wake:<session>:<nonce>`), `ClearHanded` (`clear-handed:<session>:<clear_id>`),
  `ContextRedelivered` (positions), `OneShotHanded` (`title-run:...` / `distill-run:<id>`). VERIFIED
- Caveat: for turns the guarantee is NOT strictly at-most-once. The crate doc and
  `daemon_application::feed` doc say: feed first, then record fed, so "at-least-once (at most once
  more after a crash between the two)"; duplicates are absorbed by the engine conversation answering
  `Queued::Already` for an id it already took. VERIFIED

### Runner (`ctxloom runner`) - test builds only
`ctxloom_compose::runner::process::run`: reads+deletes bootstrap token file, dials pinned TLS,
`Attach` with `Hello{session,pid}` (no runner_id, version, mcp_url or state filled), gets `Welcome`
(attach key, memory only) + `LaunchContext` (incl. `ChildSpec`), starts the engine itself
(`engine::ChildHalf` over `ChildEngine`), runs `runner_core::Runner` on a thread. Orders down
`Attach`: `TurnReady` (dial `Turn`), `Close`, `Stop{Interrupt|Kill}`, `Clear`, `Dismiss`; each
answered `Applied`. `Turn` stream: `Feed{message_id,text,delivery,cause}` down, `Took`/`Refused` up;
the runner mints `Recorded::cited(TurnQueued, cause)` and writes the message to the engine.
Facts go up by unary `Record` (keyed `fact_id`). Local decisions in this build are minimal:
`context_of` forces Face::Driven, default Grant, RestartMode::Never, zero outage timers; the
outbox is not kept across an outage ("Nothing is held across an outage in this process yet",
`runner::machine::ChannelLink`). The daemon never sends `Start`, `Restart`, `Policy` or `Leaving`
(only `Welcome`, `Dismiss`, `LaunchContext`, `TurnReady`, `Close`, `Stop`, `Clear`) and the runner
never calls `Send`. `ControlEvents` for alive/applied/flushed is `Unheeded`; `ChildPlans` is
`NoChildPlans` (a runner's `LaunchChild` is refused). VERIFIED. The runner does NOT host the MCP
server (`Hello.mcp_url` never set; the engine still spawns `mcp serve`). VERIFIED (grep: no
writer of `mcp_url`)

## 5. Gap from today to the target (the owner's description is the TARGET, per coordinator 2026-12-11)

These are differences between today's code and the target, not defects in today's code.

1. "Run client launches and directly controls the agent binary" - for production hosted children
   there is no separate run client; the daemon spawns and drives the engine over stdio in its own
   process (`Daemon.hosted`). The separate runner process exists only behind the test-only switch.
2. "Even primary sessions are launched via `ctxloom run`" - TRUE, but that process is a frontend,
   not a controller: it starts the TUI with inherited terminal stdio, has no JSONL/stdin channel to
   the engine, and does not feed messages. Messages reach a primary via hooks + the MCP wake.
3. "Hosts an MCP server BEFORE launching the LLM" - no. The MCP server is `ctxloom mcp serve`, a
   stdio child the ENGINE spawns from a config file the daemon's launch wrote (`ctxloom-mcp.json`,
   `--mcp-config`). Even the runner design's `mcp_url` (runner-bound endpoint) is unimplemented.
4. "Hooks gRPC to the run" - no. Hooks gRPC to the DAEMON (coordinator `Handle` for facts,
   `DeliverHookContext` and library reads on the Daemon API), with the user bearer from the
   discovery file, and may START the daemon. The per-run listener was removed (slice 4 U7). Stale
   doc remnants say otherwise: `hook_sink_grpc` crate doc ("client of the run process's ...
   Handle"), `runs_application::capture` doc ("the hook is launched by the runner and holds its
   credential").
5. "Each hook is light" - partly. No store, bounded by `HOOK_BOUND`, fail-open; but the hook
   process runs application logic in-process (codec decode, `Setup::execute_hook` answer
   composition, capture/observation keying, the hold/flush policy, possibly spawning a daemon), not
   just a forwarder.
6. "Host side acts as a server for the run client" - the daemon serves one undifferentiated
   principal (the user) over the Daemon API + coordinator; frontends, hooks, MCP servers and CLI
   commands are all the same principal (`UserGate` doc). The run-scoped server role
   (`RunnerService`, `RunGate` with per-run attach keys) exists only in runner mode.
7. Persistence of "data about the run": it lives in the event store (run + session streams and read
   models), not in a per-run in-memory object; the daemon's per-run in-memory state is just the
   hosted-child control table, frontend liveness, and (test) runner registry/turn table.
8. One-shots (titler, distiller, `run --one-shot`) are daemon-hosted turn-as-command processes
   (one `claude -p` per turn), with no long-lived engine and no client controlling them.
9. At-most-once: the gate is at-most-once per recorded gate fact, but turn feeding is documented as
   at-least-once (one possible re-feed after a crash), deduped by the engine conversation's
   `Queued::Already`.

## Diagram (production)

```
                         discovery file (endpoint, cert, USER bearer, 0600)
                                         |
  PRIMARY                                v
  human --> [ctxloom run  (frontend)] ==gRPC==> +------------------------------------------+
               | CreateRun{TERMINAL}  <- Launch |  DAEMON  `ctxloom daemon serve` (1/user)  |
               | WatchRun/WatchApprovals/Renew  |  one loopback TLS listener:              |
               | Handle(started/exit/lease)     |   - Ctxloom v1 / CtxloomService v2 (API) |
               | spawn, terminal stdio          |   - angzarr Coordinator.Handle (writes)  |
               v                                |   - [RunnerService: test builds only]    |
        [engine TUI: claude/opencode]           |  store: run & session streams, read      |
          |  stdio MCP        | exec hooks      |   models; mem: hosted{}, Liveness        |
          v                   v                 +------------------------------------------+
   [ctxloom mcp serve] [ctxloom hook .. execute X] ==gRPC==^  (Handle facts, DeliverHookContext,
          |  ==gRPC API==> daemon                                library reads; HOLD on failure)
          +--NDJSON wake post--> claude messaging socket

  HOSTED CHILD                       DAEMON
                                       | spawn, piped stdio (stream-json JSONL / ACP)
                                       |  stdin: Feed (AgentFeed::send with Recorded token)
                                       |  stdout: observations -> Recorder -> facts
                                       v
                             [engine child process]
                               | stdio MCP          | exec hooks
                               v                    v
               [ctxloom mcp serve --no-wake]  [ctxloom hook ...]  --gRPC--> DAEMON (as above)
                     --gRPC API--> DAEMON

  ONE-SHOT (run --one-shot / titler / distiller)
  [ctxloom run --one-shot] --CreateRun{ONE_SHOT}, WatchRun--> DAEMON --spawn per turn--> [claude -p]
                                                                        (+ mcp serve, hooks as above)

  TEST-ONLY runner mode (CTXLOOM_TEST_HOSTING=runner, test-support build)
  DAEMON --spawn--> [ctxloom runner] ==RunnerService: Attach(bidi) / Turn(bidi) / Record==> DAEMON
                         | piped stdio
                         v
                   [engine child]  (+ mcp serve, hooks -> DAEMON, unchanged)
```

## 6. What the local plan docs say the runner becomes (local .plan/, NOT the snapshot; brief)

Read in /home/babbitt/workspace/ctxloom/ctxloom/main/.plan/:
- session-runner.design.md (2026-12-08, owner rulings notes 8-33 and sections 10-14): the target is
  one `ctxloom-runner` per LLM session, for EVERY LLM ctxloom starts (terminal, driven, one-shot,
  host or container; note 21: the `ctxloom run` frontend becomes the runner with a TTY face). It owns
  the engine process (stdio for driven; hooks + MCP + messaging-socket wake for user-facing TUIs, no
  PTY passthrough, notes 22/24), hosts a NETWORK (loopback HTTP) MCP endpoint instead of a stdio
  `mcp serve` per session (notes 14/15), RECEIVES the hooks locally and forwards them, buffering and
  answering locally when the daemon is down so "the LLM gets no daemon reach at all" (note 19),
  survives the daemon with the grace/resume-note/kill flow (notes 12, 16), and writes facts through
  angzarr's coordinator as a remote writer. Topology (note 26): per-session control stream + per-turn
  bidi stream, both runner-dialled gRPC. Section 13: goal is that daemon, runners and UI restart
  independently, so `just install` becomes one step; runner replacement restarts the engine with
  `--resume`. Section 12: owner amended rule 6 to "tell, THEN record" (one possible re-feed).
  Section 14: runner reaches the daemon on the existing listener with its own `<run>.<token>` bearer.
  The snapshot's runner (R4) is the first cut of this; R5-R11 (adoption, outbox, policy, terminal
  as runner) are not built.
- run-service-split.review.md (2026-12-10): recommends a distinct `ctxloom.runner.v1` service for a
  session's own processes (session-only verbs, "as myself" message/close/launch, shared reads) and
  that every session process present the SESSION's bearer, not the user's; today all present the
  user bearer.
- angzarr-stability-2026-12-09.md: angzarr's core wire, kernel/coordinator (Handle vs Record split,
  Deliver removed), codegen (R9: hand-written macros deleted, proto-declared generated traits) and
  projector interface are all changing; "R4 holds: runners must write facts with Record, not
  Handle. R5-R8 not started". Owner direction 2026-12-10: port onto angzarr's merge using the
  generator, no ctxloom-side workarounds.
- angzarr-port-e7123a6.plan.md (now for angzarr da4a13c): the port plan; owner ruling 2026-12-11 puts
  the process-manager redesign IN the port: daemon process managers "masquerading as a policy or
  projector" (starting with `session_policies::plan`) become stateless policies or event-sourced
  PMs, and "the daemon keeps only runner side effects".
- angzarr-shapes-2026-12-11.md section 7/8: in angzarr's model, effects (spawning agents, LLM calls)
  are "runners": projector-shaped consumers that record facts keyed by an external id derived from
  the cause event (store dedup replaces in-memory done-sets), driven by CatchUp/bus, not inline.

Why the earlier design failed: none of these files states it in one place. The closest evidence
(INFERRED): the runner design leaned on angzarr pieces that were missing or then rewritten - the
remote-writer client half (`session-runner.design.md` 1.11, 3.1 table: "the CoordinatorPort client is
missing in angzarr"), the Handle/Record split and Deliver removal, and the macro-to-codegen rewrite
(angzarr-stability) - and the daemon's reconcilers are polling process managers that angzarr's model
says must become policies/PMs with runners for effects (angzarr-port ruling, angzarr-shapes 8). Ask
the owner for the actual failure if it matters to the straw man.

## Deferred / not covered
- Containerised runs (M10b container arrival: `CTXLOOM_ENDPOINT` path, `container_launcher`,
  `ctxloom_daemon::containers`) not traced.
- Exact per-hook-event mapping of which Daemon API calls each event makes beyond turn_start /
  session_start / post_tool not enumerated.
- `RunGate`'s run-scoped RPC table (`daemon_api::RunScoped`) not read.
