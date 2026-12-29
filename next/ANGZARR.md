# angzarr in next/: the recipe

Pin: angzarr `2649d59c` (workspace dependencies of `Cargo.toml`). next/ stays on rust-support `044a56b1`: the old crates by path
cannot move, and `Fs` crosses between `worker-bus` and `broker-pin`. angzarr's own `Fs`, `Os`, `coded_diagnostic` are `b0581c82`: never
hand one to the other (`angzarr_embedded_host::run`, `angzarr_build` file calls); an error crosses as its code and args.
Code below is cut from the spike, which runs: `crates/core/domain/{pin-proof,pin-proof-alarm}`, `crates/root/bin/pin-node/{src,tests}`.

**Protos** (`proto/pinproof/v1/pinproof.proto`): a marker message for each component; commands and facts carry their own `Emits`.
```proto
message Run { option (io.angzarr.v1.component) = { component_name: "run" aggregate: {aggregate: "run"} };
              message Takes { Post post = 1; RecordHandedOver record_handed_over = 2; } }
message Post { option (io.angzarr.v1.command) = {}; message Emits { Posted posted = 1; } string text = 1; }
message RecordHandedOver { option (io.angzarr.v1.fact) = {}; message Emits { HandedOver handed_over = 1; } string text = 1; }
message ToRun   { option (io.angzarr.v1.component) = { component_name: "policy-to-run" policy: {} };
                  message Follows { Opened opened = 1; }  message Sends { Post post = 1; } }
message Feeder  { ... reactor: {} ...  Follows { Posted posted = 1; }  Sends { RecordHandedOver record_handed_over = 1; } }
message RunList { ... projector: {} ... Follows { Posted posted = 1; HandedOver handed_over = 2; } }
```
**build.rs**: `wire_with`, `markup_domain_with`, `adapters_with`, `register_with` (it writes the descriptors; `descriptors` is not called). The scheduler's
proto comes from `DEP_ANGZARR_SCHEDULER_PROTO_DIR` (set because the crate depends on `angzarr-scheduler`; the read needs an `#[expect]` of the core clippy rule).
A policy that Sends another package's message (`ArmAlarm`) is left out of that crate with only a `cargo:warning`: it is generated in a crate of its own by
`angzarr_build::policies(PROTOS, includes, DOMAIN)` (`pin-proof-alarm`). `lib.rs` includes `<pkg>.rs`, `<pkg>.domain.rs`, `angzarr-adapters.rs`, `angzarr-register.rs`.

**Aggregate**: implement the generated trait; handlers are pure, `apply_*` only assigns.
```rust
impl Run for DefaultRun {
    fn post(&self, cmd: &Post, _: &Context) -> Result<PostEmits<Self>, Failed<Unrefusable>> { Ok(Posted { text: cmd.text.clone() }.into()) }
    fn record_handed_over(&self, f: &RecordHandedOver, _: &Context) -> Result<RecordHandedOverEmits, Bug> { Ok(HandedOver { text: f.text.clone() }.into()) }
    fn apply_posted(_: &mut Self, _: &Posted, _: &PageContext<'_>) {}  fn apply_handed_over(_: &mut Self, _: &HandedOver, _: &PageContext<'_>) {}
}
```
**Registering** (`pin-node/src/lib.rs`): `register_<name>` for what needs the host's handles; the generated `register()` also compiles, so EVERY implementation is `Default`
(`DefaultRunList { pool: Option<SqlitePool> }`). An aggregate of another process is `registry.remote`:
```rust
pin_proof::register_worker(&mut registry, DefaultWorker::default)?;   pin_proof::register_to_run(&mut registry, DefaultToRun)?;
registry.remote("run", Remote::new(CommandSender::new(nats.clone(), Arc::new(real_time))).limit(Duration::from_secs(30)))?;
let alarms = angzarr_scheduler::register(&mut registry, pool.clone()).await?;          // its list is a table of the host's pool
let store = Arc::new(SqliteStore::over(connect::to_write(&file, &connect::Settings::default()).await?));
let app = Arc::new(App::builder(store, registry, real_time).spawn_on(Arc::new(TokioSpawn::current())).start().await?);
```
**Client call** (typed, one command id decides once; the limit is the caller's): `WorkerClient::new(app.clone()).open(WorkerRoot::of(uuid)).name("s").stop_by(ts).send(Uuid::from_bytes(id), Duration::from_secs(10)).await`.
A fact's `send` takes its sender's name for it as `&str`, not a uuid.

**Policy across processes**: `Ok(Outputs::new().send_to(RunRoot::of(ctx.source_root().clone()), Post { text }))`. Facts go the same way (`RunToWorker` sends `RecordHeard` to `worker` in another process; the
worker lists it in `Takes`). The receiving process: `CommandReceiver::new(nats, app.clone()).aggregate("run").await?` (`.stream(&cover)` for one stream), `tokio::spawn(commands.serve(stop))`.
**Reactor**: `posted_verdict` is asked before every act, a second try included: `Verdict::Skip(outputs)` when the act was done (here: the agent already has the text), else `Deliver`; then `posted` acts and
returns `Outputs` (`RecordHandedOver` to the same run). Default `stream_deleted`/`stream_ended` fail as unwritten: implement both (and their `_verdict`).
**Projector**: `async fn posted(&mut self, e: &Posted, ctx: &ProjectionContext)`; write `INSERT OR REPLACE ... (root, sequence, ...)` with `ctx.stream().root` and `ctx.sequence()`: told again, it changes nothing.
**Alarm**: policy `Outputs::new().alarm(&worker_cover, "stop", at)` (`use angzarr_scheduler::AlarmOutputs as _`); the worker lists `RecordAlarm` in `Takes` and compares name and instant with its state.
The clock: `alarms.clock(SchedulerAggregateClient::new(app.clone()), time).run(stopped, report)` on a task of the host's; it looks at once, so what came due while nothing ran fires now.

**Start-up**: store (`connect::to_write`, `SqliteStore::over`) -> pool of the same file -> registry -> `App::start` -> clock task -> `CommandReceiver` and its task -> one request and its answer on the
connection (`ping`; a flush proves nothing) -> `ready`. **Shutdown**: `stop.fire()`, await the clock and the receiver, then `app.shutdown(within)`, then drop the App and the pool.
**Reconnect** (all proved, `pin-node/tests/proof.rs`): what a crash cut off is given at the next start (since `2649d59c`).
- The SENDER owns what it sent while the receiver was dead. A direct call fails at once, `ANGZARR_REASON_HANDLER_UNAVAILABLE cause=transport` ("no responders"): its caller sends again under the same id; nothing is held.
  A policy's or reactor's send to a target that is away (not reachable, stopping, overloaded, its store or upcaster unreachable) is NO failure of its event since angzarr `d6363c09`:
  the event is held, tried again with growing pauses (1 s, each 1.6 times the one before, at most 120 s: angzarr's own; ours at most 3 s, `runner::store::held_retry()`, given to `retry_on` through the daemon's `Settings::held_retry` and the runner's `Parts::held_retry`, so a target that is back waits about 3 s, not up to 120 s),
  raises its alert once the few quick tries are spent, and leaves no dead letter, in a quiet stream too (nothing is "quiet" while it waits). When the target is back it is sent by itself: nothing is put back, and nothing of ours wakes it.
  A target that was given the message and failed is a failure as before: a dead letter. Since `2649d59c` the next start of the process that owns the handler gives the dead letter's event again, first, and then what waited behind it
  (proved: `pin-node`, the test of the dead letter): a corrected release mends it with no call. `app.put_back` (`None` is refused) and `put_back_after(age)` stay angzarr's, for an operator; ctxloom calls neither.
- The RECEIVER owns what it recorded and had not handled when killed, and since `2649d59c` it is given at the next start, with no call: every save writes one entry in the outbox for each handler that has to hear of the event, in the
  same write (proved for a reactor, a projector and a policy killed in the middle of their act: `pin-node`, `stall`). The exceptions, each proved: events with NO entries (a store from before `2649d59c`, an import, a write beside the kernel, a process
  that had not the handler registered) wake nobody, and take `app.catch_up(&(), "feeder", Scope::Behind(CatchUpBehind { aggregate: None }))` of the handler, polled to the end; ctxloom asks it of every component at every start (see below why it stays).
- Alarms: a row in the list fires from the clock's first look, with no call. Only the window between the worker's event and its alarm policy needs `catch_up` of that policy.
**Clocks**: `Alarms::clock(client, time)` takes its own `Time`: give it the test clock (`TestClockTime` over `SharedClock`: `now`, `steady` and `sleep` all the test clock's). The App and the `CommandSender` get the REAL
`TokioTime`: on the test clock a call's limit is over the moment the clock moves (`ANGZARR_REASON_DEADLINE_PASSED`); on the real one it holds through ten days of the test clock. 
**Test setup**: `just nats-server` fetches the pinned server to `target/nats-server/<v>/`; `Bus::prepare` writes its config with the one key, `answers(url, &key)` says when it serves; each process
is `CARGO_BIN_EXE_pin-node` with `env_clear`, HOME and `--dir` in a `TestDir`, `kill_on_drop`; a kill is SIGKILL; a node says `ready`, takes a command a line and `quit`.

**Where the texts were wrong**
- for-ctxloom 2: `descriptors` need not be called beside `register_with`; the generated `register()` forces `Default` on every policy, reactor and projector, host-built ones too.
- for-ctxloom 3 and plan 4 (daemon back): `catch_up` is not needed for an alarm whose list row exists; the list and Delivery catch-ups were not exercised.
- for-ctxloom 6: `put_back(key, None)` is refused (`ANGZARR_REASON_DEAD_LETTER_QUERY_INVALID field=which`), though the type is an `Option`.
- for-ctxloom 8: a process that has many streams of an aggregate listens with `.aggregate(name)`, not `.stream`.
- Plan 3d/3e: facts need `Takes` on the taking aggregate, a string id from the sender (not a uuid), and a command id for commands; a fact crossing to another process is a policy's `send_to`, as a command is (proved, `RunToWorker`).
- Plan 8 risk 3: the second clock is angzarr's, the REAL one; ctxloom's test clock goes to the alarm clock only. Risk 4: two rust-supports build in one lock; they meet only at `Fs` (worker-bus/broker-pin), so next/ stays old.

**The runner uses it so** (code that runs, tested on the real `nats-server`; the spike above still proves what this code does not):
- *One store for each run*, a SQLite file at `Places::run_store(worker, run)` (`worker-host`), one `App` for each, opened by `ctxloom-next/src/runner/store.rs`:
  the run aggregate, the policy `policy-to-worker` with `registry.remote("worker", ..)`, and for the run this process began the reactors.
  At a start `catch_up` is asked of every component of its own (`runner/life.rs`); a run before this one that has reports to send is opened the same way,
  its agent ended, its end recorded as `LOST`, caught up until nothing is held, and then marked (`Places::run_reported`).
- *Reactors that only start* (`core/application/runner-app`): their verdict is `Skip` whenever this process did not begin the run (`Handling::began`, set BEFORE `BeginRun`
  is sent, since the reactors run as soon as the event is recorded) or already tried the id; the work is `spawn_blocking`; what came of it is a fact from the body's report
  (`RunFacts`, one id for each report, kept when the record refused it, so that it is sent again as the same fact).
- *The policy generated with the reactors*: `angzarr_build::policies` generates reactors as it does policies, in one crate that depends on `run` and `worker`; a reactor's `Sends` may be a fact of its own aggregate.
  The event's `recorded_at` is the clock of the fact `RecordRunEnded` (`PolicyContext::recorded_at`), so the policy reads no clock.
- *Roots*: `worker_rules::worker_root` and `run_root`; the id of a run is the worker's (`NAME.N`) and the runner never makes one.
- *Away and back*: a policy's send to an away daemon is held by angzarr (growing pauses, an alert in the runner's log) and sent by itself, with no call of ours. The end of the process waits until nothing is held and no dead letter
  is left (a person's terminal and a one-off request give up after a bound).
- *Alerts*: neither App's `on_serve_report` was heard before; both now hand a report to a log line (`core/application/alerts`: `Alert::of`, `listener`): the daemon's `Log` port,
  the runner's standard error. Only what angzarr marks as an alert is a line: `Held { alert: true }` (an event waits, its quick tries spent), `DeadLettered`, `Suspended`.
  A line names the handler, the stream (domain and root) and the code of the cause; never the cause's args (they may hold another party's text), never a message.
- *The two ways between runner and daemon*: angzarr's facts and commands as above; ctxloom's own request and answer in `core/wire/runner-wire`, over the runners' door of the daemon (gRPC): `adapters/serving/runner-door` serves it, `adapters/driven/runner-wire-grpc` asks it. (Over NATS until 29 December 2026; NATS carries events only, later.)
