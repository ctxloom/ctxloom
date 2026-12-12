# Straw man under stress: adversarial review (2026-12-11)

**Target:** the straw-man domain model (PROJECT, SESSION, LIBRARY and RUN aggregates; titler and distill as internal sessions; cross-aggregate flows as stateless policies; one daemon per account as the only writer).

**Evidence base:**
- the scratchpad notes (`domain-sessions-runs.md`, `domain-others-readmodels.md`, `traces-lifecycle.md`, `traces-side.md`, `run-architecture.md`, `library-in-session.md`), which describe ctxloom origin/main 495e59a93;
- the snapshot in `scratchpad/src`;
- the angzarr source at `/home/babbitt/workspace/angzarr/angzarr` (HEAD 2c1f8d9).

All reading was read-only. Nothing was built or run.

**Tags:**
- **VERIFIED:** read in code or doc at the cited symbol, either by me in this pass or as recorded VERIFIED in the notes.
- **INFERRED:** reasoned from the code's shape, not traced.

**Severity:**
- **BREAKS:** the design cannot work as stated.
- **RISK:** it works only with an addition.
- **GAP:** today's system does something the design has no home for.
- **NIT:** minor.

---

## 0. angzarr facts this review leans on (all VERIFIED in angzarr source)

| # | Fact | Where |
|---|---|---|
| A1 | A chain has **no step cap and no depth limit**. The `handle` call **waits until the chain settles**. Atomicity covers one step, never a chain. A failing step keeps every write before it, and its failure becomes the caller's answer (`Failure::Downstream`). | `angzarr-embedded::handle` module doc |
| A2 | Projectors run inline on what each step wrote. Their failure is the caller's `Failure::Projection`. | same |
| A3 | A policy's output goes to **the policy's one output aggregate**. Ids are `ids::reaction_id(trigger, name, index)`. The output carries the trigger's correlation and depth+1. A policy never crosses editions. | `angzarr-embedded::policy` module doc |
| A4 | A typed refusal of a policy's command goes to that policy's single `ReactToRefusal`. If the policy does not answer, that is a bug: **the refused command is dead-lettered**. | `handle` module doc |
| A5 | A policy position is per (policy name, source stream) and is **"0 until written"**. `Kernel::resume` runs every owed step "at start, after a crash, **or after adding a policy to an aggregate with history**". `settle_stream` reads from the lowest position. | `angzarr-ports::PositionStore` doc; `Kernel::resume` doc; `handle::settle_stream` |
| A6 | A process manager finds its instance only through the trigger's `correlation_id` (`cover_in(.., correlation)`). It is "handed events only". | `angzarr-embedded::process_manager` module doc |
| A7 | Two calls on one stream race optimistically. The race-retry cap `DEFAULT_RACE_RUNS` is 10, then `KernelError::RetryCapExhausted`. | `angzarr-coordination::caps`; `handle::rerun` |
| A8 | Upcasting is per payload, through the aggregate's one upcaster. It may split an event into parts, in place. It is **strict**: a type that is not decoded after upcasting is refused (`Unreadable`), never skipped. Command upcasting is "discouraged: it hides stale clients". | `angzarr-embedded::upcast` module doc |
| A9 | The cycle check is only a generator warning over `sends` and subscriptions. A chain may return to a stream it already touched (A → B → A). | `handle` module doc |
| A10 | A store crossing generations is an export and an import. "Every row must land where it was." | `angzarr-embedded` `crossing.test.rs` |

ctxloom facts that recur below (VERIFIED):

- The daemon's TLS certificate "is minted ... at each start" (`run_ports::tls` module doc).
- `CloseSession` has exactly three senders:
  - `daemon_api::actions` (the CLI);
  - `session_policies` (cascade and destroy);
  - the stamp in `runs_application::stamp`.

  So a primary is closed only when someone asks for it explicitly.
- `HOOK_BOUND` is 10 s (`ctxloom_compose::daemon`).
- `REHOST_BUDGET` is 60.
- `runs::decide_enqueue` refuses a second enqueue on the same run. `QueueTurn` and `RequestStop` refuse `no-run` before the enqueue.
- The run does not check that its session is open (`domain-sessions-runs.md` §2.5).

---

## 1. BREAKS

### B1. New policies replay the whole store at the first start: LLMs are fed from replay
- **Scenario.**
  1. The port adds the new policies to aggregates whose streams already hold years of history: `ChildAdmitted → mint`, `RunOwed → EnqueueRun`, `RunEnded → RecordRunEnded`, `OwnerNotified → SendMessage`, `ContextOwed → QueueContext`.
  2. Each new policy's position is 0 on every old stream (A5). The daemon's start-up `resume` (`core_link` `Resume::AtStart`) therefore runs each one over **every historical event**.
  3. Concrete cases:
     - An old `IncarnationOwed`, upcast to `RunOwed`, that was never enqueued gets enqueued now and launched. Examples are a child lost before binding (C1.3) and a launch that was refused.
     - An old `ChildAdmitted` whose mint failed (`ChildLaunchFailed`) mints the child now, and it runs its months-old task.
     - Every old `ChildAdmitted` whose child exists is refused `session-exists`. Unless `ReactToRefusal` answers each one, they dead-letter (A4): thousands of letters at the first start.
     - Any old event upcast with a usable addressee sends notices to owners about ancient runs.
- **Effect.** This breaks the house rule "replay never feeds an LLM", and the new ids (new policy names) do not collide with today's keys (`mint:<owner>:<child>` and so on), so dedupe does not save it.
- **Evidence.**
  - angzarr `PositionStore` ("0 until written"), `Kernel::resume` doc, `handle::settle_stream`. VERIFIED.
  - ctxloom `core_link::CoreStores::at_start` (`Resume::AtStart`). VERIFIED (notes).
  - The composite outcome is INFERRED.
- **Smallest fix.** Mark every pre-cutover event as legacy in the upcaster (a `legacy: true` field the rule sets), and make each new policy return nothing for a legacy trigger. Add a test that resumes a store crossed from 82f01b8 and asserts zero outputs. The alternative, seeding every new policy's position at head for every stream during the store crossing, is not available: the crossing "lands where it was" (A10) and has no position seeding.

### B2. "One run at a time" is a store invariant; the outliving client makes it false in the world
- **Scenario.**
  1. The client holds the lease and outlives the daemon. The lease is judged by the store, through a recorded expiry and a scheduler alarm in angzarr.
  2. Three ways the lease lapses while the client is still alive:
     - the daemon is down longer than the TTL (an upgrade, a crash loop);
     - a laptop sleeps;
     - an alarm due during downtime fires "once, late" at the next start (`traces-side.md` §6).
  3. In each case, at start-up and before the client has reconnected, the alarm records a lapse. Then `RunEnded{lease}` → `RecordRunEnded` → the session re-hosts n+1 → a new client resumes **the same native conversation**, while the old client and engine still run.
  4. Result: two engines write one transcript and both act on the same worktree.
  5. In addition, the old client's buffered capture and turn facts land on an **ended** run. Today's run facts are gated on `live`, so they are dropped silently: transcript loss.
- **Today.** This is masked today because `Liveness` is in memory and "a restarted daemon gives every TUI a full TTL" (`daemon_application::liveness`; `traces-lifecycle.md` §4d). Hosted children die with the daemon (C1.4 open).
- **Evidence.** `runs::lease_lapsed`, `RecordLeaseLapsed`, `run_ports` `live` gates (VERIFIED, notes). Late alarm firing (VERIFIED, `scheduler_loop`). Split brain INFERRED.
- **Smallest fix.**
  1. Add a **world fence**. The client holds an OS lock on the session for the engine's life; the frontend's session lock and `homes.hold_session` exist today. The re-host runner must take that lock before it spawns. A lease lapse alone never authorises a re-host.
  2. Measure a lapse from `max(expiry, daemon start + TTL)`. Put the daemon's start instant in the lapse fact as evidence, and have the run refuse an early lapse.
  3. Accept capture facts on an ended run: they are observations, so record them and do not gate them on liveness.

### B3. A client that outlives the daemon cannot authenticate to the next one (and in a container cannot even trust it)
- **Scenario.**
  1. The daemon restarts and mints a new self-signed certificate at start.
  2. A host client must re-read the 0600 discovery file to learn the new certificate and the user bearer.
  3. A **containerised** client has only `CTXLOOM_ENDPOINT`, `CTXLOOM_BEARER` and `CTXLOOM_TLS_CERT` from launch (`cert_from_environment`). It cannot verify the new daemon and cannot reconnect, so the "assumed to outlive a daemon restart and reconnect" premise fails.
- **Further problem.** The user bearer is one undifferentiated principal (`UserGate`), so a new daemon cannot tell *which run* a reconnecting client speaks for.
- **Evidence.** `run_ports::tls` doc ("minted there at each start"), `hook_listener` (one bearer digest), `run-architecture.md` §2 item 6. VERIFIED.
- **Smallest fix.**
  - Persist the daemon's TLS identity across restarts, or a local CA that signs each start's certificate, so the pinned root stays valid.
  - Authenticate the client by a **per-run credential** whose digest is on the run stream. This already exists: `RecordRunCredential`, `attach_digest`, `run_gate`. Any daemon generation can then verify it from the store.

### B4. Library views leak: they close only at session close, and primaries are almost never closed
- **Scenario.**
  1. A view opens when a run loads a tree and closes "when the session closes".
  2. A primary is closed only by an explicit `session close` or by destroy (see the `CloseSession` senders above). Crashed or abandoned sessions are never closed.
  3. So the **user-wide tree** accumulates a view for nearly every session the account ever ran.
  4. Every observed change to that tree emits one `ViewOwed` per open view, plus one session command per view. Each is a chain step that the *writer's* `App::handle` waits for, along with the inline projectors (A1, A2).
  5. A library write RPC, a distill write, or even a hook-driven re-scan (`RecordTreeListed`) costs O(sessions ever). It grows without bound, and almost all of the session commands conclude "not owed".
- **Evidence.**
  - `CloseSession` senders. VERIFIED.
  - Fan-out cost from angzarr A1/A2. VERIFIED.
  - "Children's covered takes **every** checkout tree of the project plus home" (`Daemon::positions_of`; `library-in-session.md` §4a). VERIFIED. If the straw man copies this, every child run also opens views on every *other* session's worktree tree: O(sessions²) view records.
- **Smallest fix.**
  - Make a view's lifetime **the run's**. `OpenView` comes from the run's load. `CloseView` comes from a `RunEnded → library` policy, with the tree list on `RunEnded`. A session with no run is owed nothing, because its next run loads fresh content.
  - Open views only on the trees actually drawn on (the session root's tree and the user tree).
  - Have the view carry its loaded path set, and have the library emit `ViewOwed` only where the change touches that set. The session still makes the owes decision.

### B5. `RunOwed → EnqueueRun` and `ChildAdmitted → mint child` cannot be stateless policies
- **Enqueue.** `EnqueueRun` must carry evidence that `runs::launchable` judges:
  - whether credentials are present (an environment variable is set; a credential is file-only);
  - which engines can be driven;
  - whether the project settings are untrusted;
  - library findings and fatal findings;
  - the sealed `LaunchSpec`.

  Today the daemon reads these from the environment, the filesystem and projections, in `Daemon::start` and `daemon_api::hand_off` (`runs::pre_launch_refusal`). A policy sees one event. It cannot read the environment or the filesystem deterministically, and its ids are fixed by (trigger, name, index) (A3).
- **Child mint.** Mint needs two writes on two aggregates: the name claim (on PROJECT, per the straw man) and the mint (on SESSION). It also needs the output folder from project config (`ChildPlans::output_root`). A policy has **one output aggregate** (A3).
- **Evidence.** `runs::decide_enqueue`, `launchable`, `credential` (VERIFIED, notes). `Daemon::take` `Step::Launch` (claim, then mint, then compensate; VERIFIED, notes). angzarr policy doc (VERIFIED).
- **Smallest fix.**
  - Turn `RunOwed` into a **launch runner**, a projector-shaped effect keyed by the run root. It gathers the evidence and sends `EnqueueRun`. A refusal comes back as a fact on the session, `RecordRunEnded{launch-refused}`.
  - Chain the mint as `ChildAdmitted → ClaimName` (project) → `NameClaimed → MintSession` (session), with the mint spec read from the child's own launch record (`AgentLaunched`, which is already on the child's stream before the mint). A `ReactToRefusal` on a refused claim records `ChildLaunchFailed` on the owner.
  - This then exposes R1, R5 and R11.

---

## 2. RISKS

### R1. Close racing an asynchronous enqueue starts an LLM on a closed session
- **Scenario.** Once enqueue is a runner (B5):
  1. `SessionClosed → RequestStop(run n)` can reach run n **before** `EnqueueRun`. It is refused `no-run` and dead-lettered (A4).
  2. The enqueue lands afterwards. The run never checks whether its session is closed.
  3. An engine starts for a closed session.
- **The same race elsewhere.** `ChildAdmitted → mint` against an owner close is ordered correctly within one source stream (`settle_stream` processes events in order, and concurrent callers dedupe). But the effect leg is not ordered.
- **Evidence.** `runs::decide_stop` refuses `no-run`; no session-closed check in `decide_enqueue` (VERIFIED, notes §2.5).
- **Smallest fix.** Let the run stream accept `RequestStop` before its enqueue, as a `StopRequested` on an un-enqueued stream. Make `EnqueueRun` refuse after it. The check is then atomic on one stream.

### R2. `MessageSent{run n} → QueueTurn` arrives before the run exists
- **Scenario.** A message to an idle session records `MessageSent` + `RunOwed{n+1}`. `QueueTurn(n+1)` reaches a stream that has not been enqueued yet, because the enqueue is a runner (B5) or is ordered later in the book.
- **Effect.** The command is refused `no-run` and dead-lettered: the message is lost. Today the `pending-messages` buffer holds it until `plan::runs` starts the run.
- **Evidence.** `runs::decide_turn` refuses `no-run` (VERIFIED, notes).
- **Smallest fix.** The run accepts `QueueTurn` before `RunEnqueued`, as turns waiting for a start. Alternatively, queue turns from a `RunStarted` policy, with the pending ids carried on `RunOwed`.

### R3. The addressee is not on the events, and cannot be added to old ones
- **Scenario.** A stateless policy needs its target on the trigger event:
  - `RunEnded`, `TurnCompletedRecorded` and `IncarnationEnded` carry no session or owner (VERIFIED, `domain-sessions-runs.md` Part 3);
  - the run root is UUIDv5(session, n), which cannot be inverted;
  - "titler answer → target `SetTitle`" needs the *target* on the titler run's answer event, not just the titler session;
  - "distill answer → library write" needs the tree, path, base content id and etag on the answer event.
- **Old events.** An upcaster works on one payload (A8), so it cannot derive these fields for old events.
- **Smallest fix.**
  - Every routed event carries its addressee: `RunEnded{session}`, a purpose-specific `TitleAnswered{target}` and `DistillAnswered{tree, path, base}` emitted by the run's decision.
  - Legacy events are skipped (B1).

### R4. Synchronous cascades and cycles
- **Close of a large tree.** Close cascades through `ChildCloseOwed` to every descendant, then each descendant's `RequestStop`, then each `CloseView`. All of it runs inside the closing RPC's or MCP tool's `handle` call (A1), with no depth cap. If any step fails, the caller gets a failure for a close that **did** commit. A retry answers DUPLICATE and finishes the chain, so it is recoverable, but the client must treat `Downstream` after acceptance as success.
- **Hooks.** A hook-recorded fact, such as `TurnCompleted`, sets off owner notices, `SendMessage`, the owner's `QueueTurn` and projectors. All of that sits inside the hook's 10 s `HOOK_BOUND`.
- **Cycles.** Several cycles only earn a generator warning (A9):
  - Session → Session (close, notice);
  - Session → Run → Session (titler);
  - Library → Session → Run → (distill) → Library.
- **Smallest fix.**
  - The run client acknowledges hooks locally and forwards facts asynchronously from its outbox, so hooks never wait for chains.
  - API callers take "accepted" from the first step.
  - Write down each cycle's termination argument (for example, an internal session never owes a title or a view).

### R5. Hot streams and unbounded state
- **User-wide library tree.** It carries:
  - every session's view open and close (B4);
  - `RecordTreeListed` with **file bytes** (`library_api::observe::contents_of`);
  - every write;
  - the "write outcome per request id", which the aggregate state keeps **forever** (today's `library-checkout` keeps every intent ever).

  With the race cap at 10 (A7), a burst can exhaust retries: for example, a restart re-hosting N children that each open a view. That fails a write or a run start.
- **Run stream.** Capture, turns, approvals and lease all share it. Claude's parallel tool calls fire concurrent `Pre`/`PostToolUse` hooks, which race on one stream. This is no worse than today's session stream, but it is now also where the user's `AnswerApproval` lands.
- **Project stream.** It holds the "session names" of **every** session, including one titler per titled session and one distill per request. It is therefore a project-wide serialisation point that grows without bound.
- **Smallest fix.**
  - Split the per-tree "views" stream from the tree's CAS stream.
  - Keep request outcomes in a TTL'd journal (AIP-155 allows expiry).
  - Snapshot the library, session and run aggregates.
  - Do not claim project names for internal sessions: name them under the parent, or by request id.

### R6. A view opened while the library changes
- **Scenario.**
  1. The run reads the tree from disk at time T0.
  2. A change commits at T1, before `OpenView` commits at T2. The library has no open view at T1, so it emits nothing.
  3. The session's loadout stays stale until some later change.
- **Second problem.** The library knows only what it has observed. Outside edits (an editor, `git checkout`) reach it only at the next scan, which is hook-driven and trusted for 300 s.
- **Evidence.** `library-in-session.md` claim 3 and §4c (VERIFIED). The race is INFERRED.
- **Smallest fix.** `OpenView` carries the content ids actually loaded. The library compares them with its record in the same decision and emits `ViewOwed` at once if they differ.
- **Caveat.** The aggregate's CAS is advisory. The authority is the filesystem re-hash under the per-path lock (`content_fs::operations::TreeOperations`). Say so in the model.

### R7. A run is not the unit of context
- **Problem.** Inside one run, `/clear` and compaction discard hook-delivered context. Today this is tracked as `context_epoch` (`ConversationCleared`, `Compacted(AFTER)`), and deliveries are keyed by it in `hook_delivery_key`.
- **Gap in the straw man.** It records "the loadout each run was given", so after a compaction it believes context is still held that is gone.
- **opencode.** It has no hook feed (`Engine::feed` returns `NoFeed`), so `ContextOwed` is never delivered.
- **Smallest fix.**
  - Key the view's coverage by (run, context epoch). Clear and compaction then re-owe what was delivered after the launch.
  - Declare, per engine, whether context can be delivered at all.

### R8. Facts buffered offline against decisions made on stale run state
- **Scenario.**
  1. The daemon is down. The client has buffered `TurnCompleted`.
  2. A new daemon accepts a steer, which `decide_turn` joins to the in-flight head, or an interrupt.
  3. In reality that turn has already ended. The client receives a steer for a dead turn, and `TurnCut` misclassifies it.
- **Smallest fix.** Mark the run "unsettled" from daemon start until its client reattaches and flushes. `QueueTurn` is parked meanwhile; messages stay pending on the session. A similar flag exists today (`Inbound.unsettled`).

### R9. Version skew between long-lived clients and an upgraded daemon
- **Problem.** Clients that outlive the daemon keep sending old command shapes. angzarr discourages command upcasting (A8).
- **Smallest fix.**
  - Put a protocol version in the attach.
  - The daemon replaces each old client at its next idle point: re-host with `--resume`, behind the B2 fence.

### R10. Terminal primaries do not fit the turn gate
- **Problem.**
  - The human types straight into the TUI, so turns start that the run never queued. The run sees them only through hooks, after the fact.
  - Steer, urgent and interrupt cannot be delivered to a primary; today it takes only Wake, and only while watched (`deliveries::takes`).
  - A wake racing a human-started turn is not refused `turn-in-flight` until the hook lands.
- **Wake protocol.** The single outstanding nonce, disarm after 60 s, and redeem by the prompt hook (`DeliverMessages`) have no stated home. Watchers and `close_stale_watches` at daemon start are impossible once clients outlive the daemon.
- **Smallest fix.**
  - The run records its *face* (driven or terminal). For a terminal face, turns are observed, not gated.
  - The wake protocol moves to the run, because the client owns the messaging socket and the MCP server.
  - "Wakeable" becomes "a terminal run is attached", which replaces the watcher facts.

### R11. Internal sessions: lifecycle, admission and recursion
- **Distill.** One session per request is never closed. Names stay claimed (a destroyed session's name stays claimed), and nothing is destroyed outside the `purge` build. Sessions, runs and name claims grow forever, and every O(history) read model folds them.
- **Titler admission.** Retries run up to an hour after the target's run ended (backoff 60 s / 600 s / 3600 s). Today `LaunchChild` refuses `no-open-incarnation` and `owner-closed`. An internal child therefore needs its own admission rule, not `LaunchChild` minus the count.
- **Titler resume.** A titler session's later runs would re-host with `resume = native_id`, so each retitle grows one conversation.
- **Recursion.** A titler of a titler is possible unless internal sessions are never titled.
- **Pollution.** Internal children appear in `children`, in cascades, in `top` and in session lists unless they are filtered by origin.
- **Smallest fix.**
  - Internal sessions close themselves on `TitleWritten` / `DistillWritten`.
  - They are never titled and open no views (`no_context` today).
  - Each run starts a fresh conversation.
  - Admit them with `AdmitInternalChild`, which has no open-run or count requirement.
  - Read models filter by `Origin::Internal`.

### R12. Stored-data migration: what tidemark cannot do, and what it costs
- **What cannot move.** Upcasting cannot move events between streams (A8, `sessions::upcast` doc). The 82f01b8 crossing lands rows where they were (A10). Concretely:
  - **Capture stays on session streams forever.** It is the bulk of the 157 MB sessions domain (INFERRED). The session aggregate must still decode all 21 capture types, because decoding is strict (A8). Upcast them into one opaque `LegacyCaptured`, a no-op fold.
  - **Transcript projections read two domains:** legacy capture on sessions plus run streams. A session load replays the legacy volume unless it is snapshotted.
  - **Approvals:** the `approvals` domain stays registered for old streams. `pending-approvals` folds both old and new. Old waiting asks are dead, because their runs ended; close them with a one-time keyed fact.
  - **Titler fields:** `TitleFailed`, `RetitleRequested`, `OneShotHanded` and `TitleRetryDue` stay on session streams. They become no-op folds or are upcast to legacy. In-flight retries at cutover are lost; re-plan them once.
  - **`distill-run`:** its streams remain, and its aggregate stays registered or is declared read-only.
  - **Renames** (`IncarnationOwed` → `RunOwed`) are fine as upcasts, but see B1.
- **Moving data for real.** The only route is the `store_migrations` pattern: keyed facts plus a marker (VERIFIED, notes). It doubles the stored volume and keeps the old copies forever, because destruction happens only in `purge`.
- **Smallest fix.** Accept the old-shape residue: legacy no-op folds, dual-domain transcript projections and snapshots. Do not copy.

### R13. Evidence must not come from the run client
- **Problem.** Trust and delegation limit are evidence in `LaunchChild`. If the run client writes commands as a remote writer, it supplies that evidence. The agent's shell can reach the per-run bearer through the client's endpoint or config. Today's user bearer has the same exposure (the discovery file is the same user's), so this is not new, but the straw man should not freeze it in.
- **Smallest fix.** Client commands go through a daemon handler that stamps the evidence from projections, which is the `runs_application::stamp` pattern.

---

## 3. GAPS (today's behaviour with no home in the straw man)

| # | Today | Where today (VERIFIED, notes) | Suggested home |
|---|---|---|---|
| G1 | The session-removal saga: keep flag, retention, lock-held and live evidence, and purge steps | `projects::RemoveSession`, `SessionRemovalIntended`, `RecordRemovalStepDone`; `SetKept` | A removal process manager keyed by session (it needs a correlation id) or a runner; keep stays on the session |
| G2 | Isolation axes: runtime containment (`less-contained-child`), the workspace axis (`workspace-mismatch` on resume), per-session worktrees | `isolation-axes::decide`; `sessions::daemon::child_launched`; `lifeline::resumed` | Session (immutable at mint) plus evidence in admission |
| G3 | Containers (M10b): where the run client lives, how hooks inside reach it, and its certificate and bearer | `CTXLOOM_ENDPOINT/BEARER/TLS_CERT`, `ctxloom_daemon::containers` | Run (the client's placement), plus B3 |
| G4 | Restart (`RequestRestart` → `RestartOwed`), the re-host budget, clear (`ClearChild` → `ClearHanded`, at-most-once, lost-by-design on a crash), repurpose | `sessions::lifeline`, `Daemon::clear` | Session (owed) with run effects. Clear must hold back later deliveries (C3.5) |
| G5 | Multi-step library sagas: `RunSequence` for deps pull/upgrade, `TreeInstalled`, materialize/uninstall with foreign writers (**no CAS**, empty base), exports, trash purge (run opportunistically on reads) | `daemon_api::{deps_writes, foreign, library_writes}`, `Observations::purge_due` | A library-write process manager or runner per request id; a scheduler alarm per trash slot |
| G6 | Lost before bind: no native session, so no re-host and no notice to the owner (C1.3, C5.3) | `plan::rehosts`, `notices` | The session's `RecordRunEnded` rule: with no native id, start fresh and tell the owner |
| G7 | The outbox hold: an on-disk spool shared by hooks, frontend and MCP; `Caller::queue` holds outgoing messages when the daemon is down; `Outbox*` facts | `runs_application::hold` | The run client's outbox; the `Outbox*` facts go to the run |
| G8 | Drain and hand-over, recorded nowhere (C5.1, counted against the budget) | `Daemon::end_the_idle` | Simpler once clients outlive the daemon, but "replace the client" needs a recorded cause (R9) |
| G9 | Read models: `top`, board, timeline, approval names (`projects/{harp}/approvals/{ask}`), transcripts spread across run streams | `daemon_api::top`, `session-timeline`, `approval-names` | Projections over runs; name claims for approvals move or are dropped |
| G10 | User-settings change log carried on the run spec (`user_settings_sequence`) | `run_application::settings_log` | A fact on the run (it is only evidence) |
| G11 | User tree per `CTXLOOM_DATA_DIR`, not per account (two homes on one store collide) | `library_tree::name` | State the key: account plus home harp |

---

## 4. Is "one run at a time per session" the right invariant?

**Verdict:** yes as a *store* invariant, but only with two additions: a world fence (B2) and a face distinction (R10). Each case:

- **One-shots** (user `--one-shot`, titler, distiller). One run each, so no conflict. The titler and distiller *sessions* serialise their attempts, which is good, provided they never resume (R11).
- **Parallel tool calls and subagents.** These happen inside one turn of one engine process. They stress the stream (R5), not the invariant.
- **Compaction and `/clear`.** These happen inside one run and rotate the native session (`EngineSessionBound{displaced}`). The invariant holds; the view's unit does not (R7).
- **A primary with a TUI and hooks.** One run is right, but the *turn* gate inside it is observation-only (R10).
- **Client replacement or upgrade.** This needs a strictly sequential hand-over under the session lock. An overlap, as in B2, is the failure mode, not a reason to allow two runs.
- **Unaddressed case.** `claude --resume <native>` started outside ctxloom on the same conversation is a foreign run. ctxloom cannot fence it. Document it as out of scope.

## 5. Axes checked that hold

- **A message to a session closing concurrently.** `SendMessage` and `CloseSession` serialise on the session stream. `settle_stream` processes source events in order, so a message recorded before the close is queued before the stop. A message after the close is refused `session-closed`. Holds (VERIFIED angzarr `settle_stream`; session rules).
- **`LaunchChild` against an owner close.** Both are on the owner stream, so they serialise. The admitted-but-unminted child is minted and then closed in stream order. Holds, except for the effect leg (R1).
- **`RunEnded` arriving after a new `RunOwed`.** Guard it by run number, as `open_incarnation == incarnation` does today. Holds. Using a policy also removes today's C3.2 wedge, where an exit was recorded and `IncarnationEnded` was never written.
- **Approvals answered after run end.** The run refuses them, and withdraw-on-end happens inside the run's own `RunEnded` decision, so it is atomic. Holds. NIT: a resumed engine re-asks under a new engine request id, so the user's answer to the old ask is refused "settled". Show the successor.
- **No process manager or correlation id needed** if B5's runners are used and every routed event carries its addressee (R3). Nothing in the straw man needs to send *to* a process manager. G1 (removal) is the one candidate, and it can be a runner instead.

## 6. NITs

- **N1.** `RecordAgentLaunch` is recorded on the child's stream before the mint (no liveness gate). The straw man's "agent and profiles named at creation" should keep this pre-mint launch record. The mint chain in B5 depends on it.
- **N2.** A CLI core today registers no policies (`Resume::Never`). If any CLI path still writes the store directly, its cascades stay owed until the daemon next touches that stream. The one-writer rule must also remove the CLI's direct writes (INFERRED).
- **N3.** Approval asks are keyed by engine request id within a run. Two engines' request id spaces never meet across runs, so the key needs the run root. It has it today (`ask_root(session, run, request_id)`).
- **N4.** `ContextOwed → QueueContext` is delivered only at a hook (`UserPromptSubmit`, or `PostToolUse` after a Skill call). Make it a pending item on the run that the hook redeems through the keyed gate (`ContextRedelivered`, record-then-hand, at most once), not a fed turn.

## Deferred / not covered

- The angzarr bus mode (NATS) and whether policies run asynchronously there. This could relieve R4, but it was not read.
- The cost of `Kernel::resume`'s scan of every source stream at every start: shape only, not measured.
- Whether claude actually fires `UserPromptSubmit` for stream-json user messages: INFERRED in the notes, not re-checked.
- Container placement of the run client (M10b): not traced beyond the environment-variable contract.
