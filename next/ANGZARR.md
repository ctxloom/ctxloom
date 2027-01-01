# angzarr in next/: the recipe

Pin: angzarr `6666e464` (workspace dependencies of `Cargo.toml`). next/ stays on rust-support `044a56b1`: the old crates by path
cannot move, and their `Fs` is that one. angzarr's own `Fs`, `Os`, `coded_diagnostic` are `b0581c82`: never
hand one to the other (`angzarr_build` file calls); an error crosses as its code and args.
What is said below was proved by a spike (a domain of its own, a node and its tests) that is no longer in the tree.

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
`angzarr_build::policies(PROTOS, includes, DOMAIN)` (the spike). `lib.rs` includes `<pkg>.rs`, `<pkg>.domain.rs`, `angzarr-adapters.rs`, `angzarr-register.rs`.

**Aggregate**: implement the generated trait; handlers are pure, `apply_*` only assigns.
```rust
impl Run for DefaultRun {
    fn post(&self, cmd: &Post, _: &Context) -> Result<PostEmits<Self>, Failed<Unrefusable>> { Ok(Posted { text: cmd.text.clone() }.into()) }
    fn record_handed_over(&self, f: &RecordHandedOver, _: &Context) -> Result<RecordHandedOverEmits, Bug> { Ok(HandedOver { text: f.text.clone() }.into()) }
    fn apply_posted(_: &mut Self, _: &Posted, _: &PageContext<'_>) {}  fn apply_handed_over(_: &mut Self, _: &HandedOver, _: &PageContext<'_>) {}
}
```
**Registering** (the spike's node): `register_<name>` for what needs the host's handles; the generated `register()` also compiles, so EVERY implementation is `Default`
(`DefaultRunList { pool: Option<SqlitePool> }`). A component is given as its adapter (`registry.with(adapters::Run(value))`; the aggregate's value is cloned for each stream), and an aggregate of another process is `registry.remote`, over our own gRPC (`runner-door`, `runner-wire-grpc`):
```rust
registry.with(pin_proof::adapters::Worker(DefaultWorker::default()))?;   registry.with(pin_proof::adapters::ToRun(DefaultToRun))?;
registry.remote("run", Remote::new(ToRuns::new(attached, over)).limit(Duration::from_secs(30)))?;
let alarms = angzarr_scheduler::register(&mut registry, SqliteTables::on(pool.clone())).await?;   // its list is a table of the host's pool
let store = Arc::new(SqliteStore::over(connect::to_write(&file, &connect::Settings::default()).await?));
let app = Arc::new(App::builder(store, registry, real_time).spawn_on(Arc::new(TokioSpawn::current())).start().await?);
```
**Client call** (typed, one command id decides once; the limit is the caller's): `WorkerClient::new(app.clone()).open(WorkerRoot::of(uuid)).name("s").stop_by(ts).send(Uuid::from_bytes(id)).await` (the limit is 30 s; `send_with(SendOptions::new(id).within(limit))` says another).
A fact's `send` takes its sender's name for it as `&str`, not a uuid.

**Policy across processes**: `Ok(Outputs::new().send_to(RunRoot::of(ctx.source_root().clone()), Post { text }))`. Facts go the same way (`RunToWorker` sends `RecordHeard` to `worker` in another process; the
worker lists it in `Takes`). The command reaches the other process over its own door (gRPC), not a bus.
**Reactor**: `posted_verdict` is asked before every act, a second try included: `Verdict::Skip(outputs)` when the act was done (here: the agent already has the text), else `Deliver`; then `posted` acts and
returns `Outputs` (`RecordHandedOver` to the same run). Default `stream_deleted`/`stream_ended` fail as unwritten: implement both (and their `_verdict`).
**Projector**: `async fn posted(&mut self, e: &Posted, ctx: &ProjectionContext)`; write `INSERT OR REPLACE ... (root, sequence, ...)` with `ctx.stream().root` and `ctx.sequence()`: told again, it changes nothing.
**Alarm**: policy `Outputs::new().alarm(&worker_cover, "stop", at)` (`use angzarr_scheduler::AlarmOutputs as _`); the worker lists `RecordAlarm` in `Takes` and compares name and instant with its state.
The clock: `alarms.clock(SchedulerAggregateClient::new(app.clone()), time).run(stopped, report)` on a task of the host's; it looks at once, so what came due while nothing ran fires now.

**Start-up**: store (`connect::to_write`, `SqliteStore::over`) -> pool of the same file -> registry -> `App::start` -> clock task -> one request and its answer on the
connection (`ping`; a flush proves nothing) -> `ready`. **Shutdown**: `stop.fire()`, await the clock, then `app.shutdown(within)`, then drop the App and the pool.
**Reconnect** (all proved by the spike): what a crash cut off is given at the next start (since `2649d59c`: crash recovery, dead letters and the outbox, migration 0027).
- The SENDER owns what it sent while the receiver was dead. A direct call fails at once, `ANGZARR_REASON_HANDLER_UNAVAILABLE cause=transport` ("no responders"): its caller sends again under the same id; nothing is held.
  A policy's or reactor's send to a target that is away (not reachable, stopping, overloaded, its store or upcaster unreachable) is NO failure of its event since angzarr `d6363c09`:
  the event is held, tried again with growing pauses (1 s, each 1.6 times the one before, at most 120 s: angzarr's own; ours at most 3 s, `runner::store::held_retry()`, given to `retry_on` through the daemon's `Settings::held_retry` and the runner's `Parts::held_retry`, so a target that is back waits about 3 s, not up to 120 s),
  raises its alert once the few quick tries are spent, and leaves no dead letter, in a quiet stream too (nothing is "quiet" while it waits). When the target is back it is sent by itself: nothing is put back, and nothing of ours wakes it.
  A target that was given the message and failed is a failure as before: a dead letter. Since `2649d59c` the next start of the process that owns the handler gives the dead letter's event again, first, and then what waited behind it
  (proved by the spike: the test of the dead letter): a corrected release mends it with no call. `app.put_back` (`None` is refused) and `put_back_after(age)` stay angzarr's, for an operator; ctxloom calls neither.
- The RECEIVER owns what it recorded and had not handled when killed, and since `2649d59c` it is given at the next start, with no call: every save writes one entry in the outbox for each handler that has to hear of the event, in the
  same write (proved for a reactor, a projector and a policy killed in the middle of their act: the spike's `stall`). The exceptions, each proved: events with NO entries (a store from before `2649d59c`'s migration 0027, an import, a write beside the kernel, a process
  that had not the handler registered) wake nobody, and take `app.catch_up("feeder", Scope::Behind(CatchUpBehind { aggregate: None }))` of the handler (`catch_up_in(&(), ..)` for another store), polled to the end; ctxloom asks it of every handler at every start with `app.catch_up_all()`, and a `NotCaughtUp` it returns is told by `alerts::not_caught_up`, one line for each handler and stream left behind (see below why it stays).
- Alarms: a row in the list fires from the clock's first look, with no call. Only the window between the worker's event and its alarm policy needs `catch_up` of that policy.
**Clocks**: `Alarms::clock(client, time)` takes its own `Time`: give it the test clock (`TestClockTime` over `SharedClock`: `now`, `steady` and `sleep` all the test clock's). The App gets the REAL
`TokioTime`: on the test clock a call's limit is over the moment the clock moves (`ANGZARR_REASON_DEADLINE_PASSED`); on the real one it holds through ten days of the test clock. 
**Where the texts were wrong**
- for-ctxloom 2: `descriptors` need not be called beside `register_with`; the generated `register()` forces `Default` on every policy, reactor and projector, host-built ones too.
- for-ctxloom 3 and plan 4 (daemon back): `catch_up` is not needed for an alarm whose list row exists; the list and Delivery catch-ups were not exercised.
- for-ctxloom 6: `put_back(key, None)` is refused (`ANGZARR_REASON_DEAD_LETTER_QUERY_INVALID field=which`), though the type is an `Option`.
- for-ctxloom 8: a process that has many streams of an aggregate listens with `.aggregate(name)`, not `.stream`.
- Plan 3d/3e: facts need `Takes` on the taking aggregate, a string id from the sender (not a uuid), and a command id for commands; a fact crossing to another process is a policy's `send_to`, as a command is (proved, `RunToWorker`).
- Plan 8 risk 3: the second clock is angzarr's, the REAL one; ctxloom's test clock goes to the alarm clock only. Risk 4: two rust-supports build in one lock; they meet only at `Fs`, so next/ stays old.

**The runner uses it so** (code that runs; the spike above proves what this code does not):
- *The policy generated with the reactors*: `angzarr_build::policies` generates reactors as it does policies, in one crate that depends on `run` and `worker`; a reactor's `Sends` may be a fact of its own aggregate.
  The event's `recorded_at` is the clock of the fact `RecordRunEnded` (`PolicyContext::recorded_at`), so the policy reads no clock.
- *Roots*: `worker_rules::worker_root` and `run_root`; the id of a run is the worker's (`NAME.N`) and the runner never makes one.
- *Away and back*: a policy's send to an away daemon is held by angzarr (growing pauses, an alert in the runner's log) and sent by itself, with no call of ours. The end of the process waits until nothing is held and no dead letter
  is left (a person's terminal and a one-off request give up after a bound).
- *Alerts*: neither App's `on_serve_report` was heard before; both now hand a report to a log line (`core/application/alerts`: `Alert::of`, `listener`): the daemon's `Log` port,
  the runner's standard error. Only what angzarr marks as an alert is a line: `Held { alert: true }` (an event had to wait, its quick tries are spent, it is tried again: the line claims no lasting state), `DeadLettered`, `Suspended`.
  `Disconnected` is no line of ours, and nobody sees angzarr's own line of it either: ctxloom-next installs no `tracing` subscriber, so what angzarr logs itself goes nowhere. `Released` (a held event was handled at last) is gone from angzarr since `5f4d4140`: the end of a waiting that raised an alert is not told, and ours never waited for it.
  A line names the handler, the stream (domain and root) and the code of the cause; never the cause's args (they may hold another party's text), never a message.
- *The two ways between runner and daemon*: angzarr's facts and commands as above; ctxloom's own request and answer in `core/wire/runner-wire`, over the runners' door of the daemon (gRPC): `adapters/serving/runner-door` serves it, `adapters/driven/runner-wire-grpc` asks it.

**Since `6666e464`** (what changed for this embedder, each checked against angzarr's code): `App::builder` still comes from `angzarr_embedded_host` (the daemon and runner name their store themselves); a policy and a projector are called for each event (`EventCall`, not a book of pages), and over gRPC a stream of them; a client's `send` takes the id alone (30 s; `send_with` for another limit), a fact's id is a `&str`;
`Logic::Aggregate`/`Component` names whose logic an `unavailable` error is about; a scheduler fact that an aggregate takes needs its `message RecordAlarm { message Emits { ... } }` nested in the component; `app.catch_up_all()` replaces our loop over the handlers; `Outcome::DeadLettered { behind }` and the report `Disconnected`
(ours is no line for it, and as ctxloom-next installs no `tracing` subscriber, nobody sees angzarr's own); `rules_version` is `program_version`. A store of `2649d59c` opens with the new build and is migrated to 0031 with what it held (`daemon-node/tests/old_store.rs`); the daemon gives no backer, so no backup is taken before it.

**Since `5f4d4140`** (checked against angzarr's code and our own): `Report::Released` is gone (`alerts` no longer names it); a handler works on eight streams at once by default (`streams_at_once`), and we set no number: the handlers of the daemon hold their shared state behind a mutex or in the store, and two tests force it (`daemon-node/tests/start_maker.rs`, `session-views`); a runner's application has one run, so one stream. We read and write no `angzarr.yaml` (the applications are embedded and built in code), take no `.observed(...)` and link no `angzarr-otel` and no OpenTelemetry exporter, so nothing is sent anywhere; our daemon and runner install their own signal handlers and do not use `App::terminated`.
