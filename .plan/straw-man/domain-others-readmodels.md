# Domain map: every aggregate but sessions/runs, and every read model (origin/main 495e59a93)

Read-only. The source is the snapshot at `scratchpad/src`. Nothing was built or run.
**VERIFIED** means I read it in the code and cite the symbol. **INFERRED** means I reasoned from the code's shape and did not trace or test it.
Sessions and runs are another agent's scope. The `projects`, `project-names` and `session-names` aggregates live in the `sessions` crate, so they get only a short entry here (§1.9).

---

## 0. What the kernel registers (`ctxloom_daemon::core_link::InProcessCore::begin`)

VERIFIED (`core_link.rs`).

| Domain (Cover.domain) | Aggregate | Crate | Exposure |
|---|---|---|---|
| `sessions` | `SessionAggregate` (with `session_upcaster`) | sessions | Ip |
| `session-names` | `NameClaimAggregate` | sessions | none |
| `runs` | `RunAggregate` | runs | Ip |
| `projects` | `ProjectAggregate` | sessions | none |
| `project-names` | `ProjectNameAggregate` | sessions | none |
| `trust` | `TrustAggregate` | trust | Loopback |
| `library` | `LibraryAggregate` | library-tree | Loopback |
| `user-settings` | `SettingsAggregate` | user-settings | none (the daemon's own edge) |
| `distill-run` | `DistillRunAggregate` | distill-runs | none |
| `store-migration` | `StoreMigrationAggregate` | store-migrations | none |
| `approvals` | `ApprovalAggregate` | approvals | Loopback |
| `approval-names` | `ApprovalNameAggregate` | approvals | none |
| `scheduler` | `SchedulerAggregate` | scheduler | none |

- **Kernel policies.** Only the daemon's core registers them (`ALARM_CONSUMERS`, `Resume::AtStart`). A CLI core registers none (`Resume::Never`). There are five:
  - `approvals::ArmsExpiry` and `approvals::DeliverToApprovals`;
  - `sessions::ArmsTitleRetry` and `sessions::DeliverToSessions`;
  - `runs::DeliverToRuns`, which is delivery only. No policy arms a run alarm; the doc says "the alarms an earlier store armed are still delivered".

  VERIFIED. This confirms the old audit's §1 row.
- **Kernel projectors.** These are registered through `Projectors::register`:
  - `daemon-board`, `pending-messages`, `session-index`, `trust-index`, `pending-approvals`, `session-timeline`, `pending-launches`, `library-checkout`;
  - the scheduler's due model, wrapped as `ctxloom_daemon::scheduling::SchedulerDues`.

  VERIFIED.
- **Registered nowhere in the kernel:**
  - `daemon_application::owed::OwedContexts` (`NAME = "owed-contexts"`). It is a `ProjectorHandler` that only the daemon loop's `CatchUp::new` drives. VERIFIED.
  - The `library`, `deps` and `pin-changes` "read models". These are not event projections at all (§2.10).
- **Shared crate dependency.** Every aggregate crate in my scope except `scheduler` depends on the **`sessions` crate**, for `sessions::root_of`, `parse_id`, `fact_book` and `ProjectName`, i.e. the UUIDv5 namespace and the book builders. So `sessions` is the de-facto shared kernel. VERIFIED (each `Cargo.toml` `[dependencies]`).
- **Domains whose protos live in another package.** `distill-runs` and `store-migrations` take their protos from the **runs** package (`proto/ctxloom/runs/v1/distill_runs.proto`, `store_migrations.proto`), generated against `::runs_proto::v1`. VERIFIED (`build.rs`).

---

## 1. Aggregates

### 1.1 `approvals` — `approvals::ApprovalAggregate` (domain `approvals`)

**Stream identity.** One stream per permission ask. The root is UUIDv5(the asking session's id, `approval:<run>:<engine request id>`) (`approvals::ask_root`, `ask_key`). VERIFIED.

**State** (`approvals::Ask`):

| Concern | Fields |
|---|---|
| Identity / labels | `ask_id` (`ask-<adj>-<noun>`), `child`, `root` (each a `SessionRef`), `run`, `engine`, `tool_name` |
| Decision input | `options: Vec<ApprovalOption>` |
| Lifecycle | `status` (`Unasked → Waiting → Answered(option) / Expired / Withdrawn`) |
| Time | `alarm_id` (`approval-expiry:<root>`, `expiry_alarm`), `expires` (recorded-at + timeout, `expiry_at`) |

Snapshot anchor: `generated::ApprovalState`. VERIFIED.

**Inputs:**

| Input | Kind | Decision | Events |
|---|---|---|---|
| `RecordApprovalAsked` | fact | Nothing unless `Unasked`. A `timeout_seconds == 0` ask is expired in the same decide (D16). | `ApprovalAsked` (+ `ApprovalExpired`) |
| `RecordApprovalWithdrawn` | fact | Only while `Waiting` | `ApprovalWithdrawn{reason}` |
| `scheduler::RecordAlarmReached` | fact | Only if `Waiting` **and** this is its own `alarm_id` **and** `at == expires` | `ApprovalExpired` |
| `AnswerApproval` | command | Refuses, in this order (`option_of`): `approval-unknown` (Unasked), `approval-settled` (`how`), `option-not-offered`, `message-not-relayed` (a message on an ACP option, Q6) | `ApprovalAnswered{option, kind, message}` |

VERIFIED (`aggregate.rs`, `rejection.rs` codes).

**Invariants.** These are real:
- answered at most once;
- only an offered option;
- never answered after it expired or was withdrawn;
- expiry is re-checked against its own arming, so a stale alarm does nothing.

It is a small, genuine state machine. VERIFIED.

**Who sends:**
- `RecordApprovalAsked`: `daemon_api::Api::create_approval` (the RPC `CreateApproval`, from `ctxloom mcp serve`). Keyed `ask_key`. VERIFIED. Before it records anything, the handler:
  - dedupes against the read model `pending_approvals::ApprovalIndex::asked_by`;
  - reads `session-index` for names and the run's spec for the timeout (`recorded_ask`);
  - claims the name (`Api::claim` → `ClaimApprovalName`).
- `RecordApprovalWithdrawn`: `daemon_api_client::Caller::withdraw_approval`, called from `mcp_server` on `notifications/cancelled`. Keyed `approval-withdrawn:<ask>`, through the daemon's `handle`. VERIFIED.
- `AnswerApproval`: `daemon_api::Api::answer_approval` (`actions.rs`, the console RPC), and the user allowlist (`runs_application::user_gate::user_allowlist`). VERIFIED.
- `RecordAlarmReached`: the kernel policy `DeliverToApprovals`. VERIFIED.

**Policies:** `#[policy(name = "approvals-arm-expiry", source = ApprovalAggregate, target = SchedulerAggregate)] ArmsExpiry`:

| Trigger event | Command | Target |
|---|---|---|
| `ApprovalAsked` (timeout > 0) | `ArmAlarm{target: the ask stream, alarm_id, at}` | `scheduler::stream_for(target)` |
| `ApprovalAnswered`, `ApprovalWithdrawn` | `CancelAlarm` | the same |

`scheduler::delivery!(DeliverToApprovals, ApprovalAggregate)` turns `AlarmFired` into `RecordAlarmReached`. VERIFIED.

**Verdict.** A real aggregate. VERIFIED.

**Two-aggregate write without a saga.** `create_approval` claims the name first and records the ask second, in one handler. If two concurrent creates of the same engine request race past `asked_by`, the second claims a fresh name, and its `RecordApprovalAsked` is then a DUPLICATE by key. That leaves an orphan name claim. INFERRED (code shape; not traced).

### 1.2 `approval-names` — `approvals::ApprovalNameAggregate`

- **Stream:** one per resource name `projects/{harp}/approvals/{ask}`. The root is `sessions::root_of(name)` (`approvals::name_root`). VERIFIED.
- **State** (`NameClaim`): `project_id`, `ask_id`, `approval` (the holder's ask root; empty while free).
- **Input:** `ClaimApprovalName`.
  - The same holder claiming again records nothing.
  - Another holder is refused `name-taken`.
  - Otherwise it records `ApprovalNameClaimed`.
  - There is no release.
- **Sender:** `daemon_api::Api::claim` (inside `create_approval`). VERIFIED.
- **Invariant:** set-uniqueness of a name, done the event-sourced way (one stream per name). It is real, but it is generic.

  The same pattern appears three times: `session-names` (`NameClaimAggregate`), `project-names` (`ProjectNameAggregate`) and `approval-names`. Each has its own aggregate, proto and rejection. INFERRED: one generic "name claim" domain, parameterised by kind, would serve all three.

### 1.3 `scheduler` — `scheduler::SchedulerAggregate` (domain `scheduler`)

**Stream.** One per *target* stream. The root is `compute_root("scheduler", stream_text(target))` (`scheduler::stream_for`). VERIFIED.

**State** (`SchedulerState`):
- `target: Option<Stream>`, fixed by the first arming;
- `alarms: BTreeMap<alarm_id, AlarmState{armed: Option<Timestamp>, reached: BTreeSet<instant>}>`.

VERIFIED.

**Inputs:**
- `ArmAlarm`, a command:
  - refused `alarm-id-empty`, or `target-mismatch` (the stream commanded is not `stream_for(target)`, or is in another edition);
  - records nothing when it is already armed at that instant, or was reached at it;
  - otherwise it records `AlarmArmed`.
- `CancelAlarm`, a command that is unrefusable: `AlarmCancelled` only if the alarm is armed.
- `RecordAlarmDue`, a fact: `AlarmFired{target, alarm_id, at}` only if the alarm is armed at exactly `at`.

VERIFIED (`aggregate.rs`). The `reached` set grows forever per alarm id. INFERRED: it is small in practice.

**Invariants:** fire at most once per (alarm, instant); a moved or cancelled alarm never fires. These are real but mechanical.

**Senders:**
- `ArmAlarm` and `CancelAlarm` come from the policies `approvals::ArmsExpiry` and `sessions::ArmsTitleRetry`. VERIFIED.
- `RecordAlarmDue` comes from the runner `scheduler_loop::SchedulerLoop::tick` → `fire`, through `kernel.handle_any`, keyed `alarm_external_id` = `alarm:<stream>/<alarm_id>@<rfc3339>`. VERIFIED.

**Policies attached:** the `scheduler::delivery!` macro gives each consumer its own `AlarmFired → RecordAlarmReached` policy (`DeliverToApprovals`, `DeliverToSessions`, `DeliverToRuns`). VERIFIED.

**Verdict.** This is infrastructure, not ctxloom domain. The crate's own doc says it is to be "lifted into angzarr" (`scheduler` lib doc). It is a correct aggregate for its job. VERIFIED.

### 1.4 `trust` — `trust::TrustAggregate` (domain `trust`)

- **Stream:** one per project. The name is `projects/{harp}/trust` and the root is UUIDv5 of the name (`trust::TrustName::root`, `trust_root`). VERIFIED.
- **State** (`Trusted`): `name`, `project_id`, `trusted: bool`, `user` (the last actor).
- **Inputs:**
  - `GrantTrust` (command): refused `plan-stale` when `cmd.etag != cmd.current_etag`; records nothing if already trusted; otherwise `TrustGranted`.
  - `RevokeTrust` (command, unrefusable): `TrustRevoked` only if trusted.

  VERIFIED.
- **Invariants.** Effectively none.
  - `PlanStale` compares **two fields of the command itself**. The client fills both: `daemon_api_client::Caller::granted` sets `current_etag` from its own `previewed` call just before sending ("D13: client-computed, nothing stamps yet"). So the aggregate judges nothing from its own state except idempotency of the toggle. VERIFIED.
- **Senders:** `daemon_api_client::Caller::{grant_trust, revoke_trust}`, through `handle_sync` on `trust-index`. Both are on the user allowlist. VERIFIED.
- **Readers of the decision:** `trust-index` (§2.5). The decision is consumed as a **read-side gate**, `flags.trusted`, in:
  - `daemon_api` `runs.rs`, `terminal.rs`, `library_reads.rs`, `hand_off.rs`, `titles.rs`;
  - `daemon_application::Daemon` (`daemon.rs`, `self.trusts.projector().index().trusts`).

  VERIFIED.
- **Verdict.** A **register (a boolean toggle with an audit trail)**, not a decision-maker.
  - Candidate: merge into `ProjectAggregate` as `GrantTrust`/`RevokeTrust` on the project stream. It is one per project, and the harp never changes.
  - Or keep it as a log, and move the etag check into the handler where it already effectively lives. INFERRED (design).

### 1.5 `library` — `library_tree::LibraryAggregate` (domain `library`)

The largest aggregate in my scope (~1000 lines of decide and fold).

**Stream.** One per library tree. The name is `projects/{p}/checkouts/{c}/library` or `users/me/library`; the root comes from the name (`library_tree::tree_root`, `TreeName`). VERIFIED (lib doc).

**State** (`library_tree::Library`), grouped by concern. VERIFIED (`state.rs`). The same fold is reused verbatim by the read model `library-checkout`.

| Concern | Fields |
|---|---|
| Observation (scanner / git-era) | `name`, `kind`, `head`, `tree`, `dirty: path → oid`, `baselined`, `baseline_sequence`, `last_cause` |
| Per-path etags | `resources: path → {sequence, oid}` |
| Write saga (intents) | `pending: request_id → Intent{verb, steps, done, base_cause, foreign}` |
| Trash lifecycle | `trashed: request_id → Slot{paths, trashed_at, kept}` |
| Foreign writers' files (a record only) | `foreign: path → Resource` |

**Commands.** Each records `ChangeIntended{Intent}`. VERIFIED.

| Command | Refusals (codes) |
|---|---|
| `ReplaceFile` | `plan-stale`, `builtin-read-only`, `plan-rejected` (incl. `library-tree-foreign-outside-writer`, `library-tree-tree-unreadable`), `one-change-per-call` |
| `CreateDirectory` | `resource-exists`, `builtin-read-only`, `plan-rejected` |
| `TrashPath` | `no-such-resource`, `plan-stale`, `builtin-read-only` |
| `MovePath` | `no-such-resource`, `resource-exists`, `plan-stale` |
| `RunSequence` (retryable multi-step; foreign steps only for `FOREIGN_WRITERS` verbs) | `plan-stale`, `plan-rejected` |
| `PurgeTrash` | `no-such-slot`, `slot-not-due` |

**Facts.** None is ever refused. VERIFIED.

| Fact | Events |
|---|---|
| `RecordTreeObserved` | `TreeObserved` / `StepApplied` (attributed to a pending intent by oid) / `IntentSuperseded` (an outside change overtakes a pending step) |
| `RecordTreeListed` | the same, computed from `listing_changes` against `listed()` |
| `RecordStepDone` | `StepApplied` |
| `RecordTreeInstalled` | `TreeInstalled` |
| `RecordStepFailed` | `ChangeFailed` (final) |
| `RecordBundleExported` | `BundleExported` (folded as a no-op: "The read model keeps it") |

`HomeRepositoryMade` is a legacy event, folded as nothing.

**Real invariants:**
- Optimistic concurrency per path. The command carries the `base_oid` (or `bases`) that the plan read, and `fresh`/`fresh_under` refuse `PlanStale` when the record's `dirty` holds other content.
- Existence (`known_present` / `known_absent`).
- One file per `ReplaceFile` (`one_file`).
- The intent/step state machine: attribution by oid, done counting, supersession by an outside observation.
- Trash slot existence.

All VERIFIED.

**Not invariants of the aggregate's own state.** These are evidence passed in:
- `BuiltinReadOnly` and `PlanRejected` are rubber-stamps of `cmd.evidence.{builtin, plan_rejection, tree_reads}`, which the application computes (`judge`).
- `SlotNotDue` compares `cmd.age_days`, which the caller computes from its clock (`library_api::observe::Observations::purge_due` already filters `days >= KEEP_DAYS` before sending), with `KEEP_DAYS`.

So these refusals are the application's decisions, coded through the domain. VERIFIED.

**Senders:**
- `RecordTreeListed` and `PurgeTrash` (the latter followed by a `RecordStepDone` for the purge step) come from `library_api::observe::Observations`, on **every library read/write RPC**. Its `observe*` calls `sweep_once` and `purge_due`.

  So **a read path sends commands and deletes files** (trash purge). VERIFIED. The old audit (§2.20) called `Observations` an "application handler with an edge cache". That is right, but it understates it: the purge is a time-based policy run opportunistically on reads, not by the scheduler. VERIFIED.
- `ReplaceFile`, `CreateDirectory`, `TrashPath`, `MovePath` and `RunSequence` are built by `library_api::writes`. They are sent by:
  - `daemon_api::library_writes` (the library write RPCs);
  - `daemon_api::foreign` (`project materialize/uninstall`: a foreign `RunSequence`);
  - `daemon_api::deps_writes` (remote edits, `deps pull/upgrade`: a `RunSequence` with `CreateDirectory` + `RecordTreeInstalled` + lock `ReplaceFile` + trash + purge).

  VERIFIED.
- `RecordStepDone` and `RecordStepFailed` come from `daemon_api::library_writes` after the atomic operation (`ctxloom_ports::Operations`), and from `daemon_api::foreign`.
- `RecordBundleExported` comes from `daemon_api::library_writes`. VERIFIED.
- `RecordTreeObserved` has **no production sender** any more. Only `RecordTreeListed` is sent; `RecordTreeObserved` survives in the allowlist doc and in tests. VERIFIED (grep).

**Policies:** none. The downstream reaction to library changes is `OwedContexts` (§3). VERIFIED.

**Verdict.** A real aggregate, but it mixes four or five concerns:
- (a) an observation log of a git-free tree (a log);
- (b) a write saga per request id, i.e. a process manager's state kept on the tree's stream;
- (c) trash-slot lifecycle;
- (d) records with no decisions, `BundleExported` and `foreign`;
- (e) the deps cache install, `TreeInstalled`.

The per-path concurrency check is the true aggregate core. INFERRED (design): a split into "tree" (observation + per-path etags + intent gate) and a "library write" process manager (`Intent`/steps keyed by request id) would match the angzarr PM model.

### 1.6 `user-settings` — `user_settings::SettingsAggregate` (domain `user-settings`)

- **Stream:** exactly one, `users/me/settings` (`settings_root`). VERIFIED.
- **State** (`UserSettings`): `files: SettingsKind → ObservedFile{sequence, path, present, content_id, content (secrets sealed)}`.
- **Input:** `RecordSettingsObserved` (a fact). It records `SettingsObserved` only when `differs(kind, present, content_id)`. There are no commands and no refusals. VERIFIED.
- **Sender:** `run_application::settings_log::observed`, called by `run_application::one_shot` `enqueue_recorded` on every enqueue that has settings files.
  - It keys each fact `settings:<kind>:<content_id>`.
  - Then it reads **the whole stream from 0** (`edge.events(&cover, 0)`) only to learn the last sequence, which goes into the run's spec as `user_settings_sequence`.

  VERIFIED.
- **Readers:** nothing decides from it. `ctxloom test record` (`ctxloom_daemon::record`, test-support) prints it, and runs carry its sequence. VERIFIED (grep).
- **Defect.** INFERRED: the key includes the content id. So a file that goes A → B → A sends the third fact with A's key, which the coordinator answers DUPLICATE. The aggregate's `differs` would have recorded A again, but it never sees the fact, so the stream keeps saying B. No test covers a revert (there is no `settings_log.test.rs`).
- **Verdict.** A **change log**, not a decision-maker. Its one "decision" is change-detection dedupe. It could be a fact on each run, or a content-addressed record.

### 1.7 `distill-run` — `distill_runs::DistillRunAggregate`

- **Stream:** one per distill request id, root UUIDv5(`distill-run/<request_id>`). VERIFIED.
- **State:** `handed: bool`.
- **Input:** `RecordDistillHanded` → `DistillHanded`, recorded once.
- **Sender:** `daemon_api::Api::hand_distill` (`distill.rs`), keyed `distill-run:<request_id>`, **before** launching the distiller one-shot. A DUPLICATE answer means "launch nothing" (`Recorded::answered(Gate::OneShotHanded, …)`). VERIFIED.
- **Verdict.** A **once-marker / idempotency gate** (rule 6), not an aggregate in any meaningful sense.
  - The titler's equivalent gate is a fact on the **session** stream (`RecordOneShotHanded`), so the same concept is modelled in two different places. VERIFIED (old audit §2.3; `Gate::OneShotHanded` reused here).
  - Candidates: one generic "handed" (launch-gate) domain, or a fact on the run stream.

### 1.8 `store-migration` — `store_migrations::StoreMigrationAggregate`

- **Stream:** one per migration name, root UUIDv5(`store-migration/<name>`). The names are `FEED_BUFFER_MIGRATION` and `AGENT_LAUNCH_MIGRATION`. VERIFIED.
- **State:** `applied: bool`.
- **Input:** `RecordMigrationApplied` → `MigrationApplied`, recorded once.
- **Senders:** at daemon start, `daemon_application::Daemon::migrate_feed_buffer` (`feed.rs`) and `Daemon::migrate_agent_launches` (`agent_launches.rs`). Each:
  1. reads the marker stream itself (`edge.events(&cover, 0)`) and returns if it is non-empty;
  2. otherwise writes keyed facts to sessions/runs, from `pending_messages::Pending::buffered_runs` or `daemon_board::Board::unrecorded_launches`;
  3. records the marker last.

  VERIFIED.
- **Verdict.** **Infrastructure** (a schema-migration ledger), not domain. It is fine as is, but it does not belong on a domain map.

### 1.9 In the `sessions` crate but not sessions/runs: `projects`, `project-names`, `session-names` (short)

**`ProjectAggregate`** (domain `projects`, root `project_id_root`). VERIFIED (`sessions/src/projects.rs`). Its inputs:
- `NameProject` (once; refuses `HarpInvalid`);
- `RegisterProject` (refuses `UnnamedProject`, `ProjectHarpMismatch`, `ProjectIdentityMismatch`; adopts a git identity once);
- `RemoveSession`, which records `SessionRemovalIntended`:
  - its refusals are judged **solely on `cmd.evidence`** through `removal_refused`: `SessionLive`, `SessionKept`, `WithinRetention`, `KeepsSession`, `SessionLockHeld`;
  - the same judgement serves the preview;
  - no project state is read;
- facts `RecordSealKeySeen`, `RecordProjectIdMoved` and `RecordRemovalStepDone`.

So the project stream carries (a) the identity invariants (real), (b) a seal-key registry, and (c) **the session-removal saga**, whose decision is pure evidence. INFERRED: removal belongs to a removal process manager, or to the session stream.

Senders (VERIFIED):
- `sessions_application::projects`;
- `daemon_api::server` and `daemon_api::destroy`;
- `ctxloom_daemon::project_secrets` (seal keys).

**`ProjectNameAggregate`** and **`NameClaimAggregate`**: the name-claim pattern again (§1.2). `NameClaimAggregate` adds `ReleaseName` (refuses `NoClaim`, `NotHolder`). VERIFIED.

Detail is deferred to the sessions/runs agent.

### 1.10 Pure domain libraries under `core/domain` that are not aggregates

None of these is registered with the kernel. VERIFIED.
- **`declared-engines`:** plain data (`Declared`, `DeclaredEngine`). It has no dependencies. Users: `run-ports` and the `library` read model.
- **`env-template`:** a pure template grammar (`${env:}`, `${file:}`, `${ctxloom:}`, `dotenv`). It has no dependencies. Users: `run-ports`, `run-launcher`, `library-application`, `auth-application`, the `library` read model and `ctxloom-compose`.
- **`isolation-axes`:** pure decision functions (`decide(Demand, Facts) → Plan | Finding`). Users: the `sessions` domain, the `isolation-*`, `container-*`, `init-*` and `library-*` applications, `run-launcher` and `daemon-application`.

  This is **real domain logic without a stream**: a policy-as-function, which is right.
- **`scheduler-fixture`:** test support. It defines a `DummyAggregate` and `#[policy(name = "dummy-arms-deadline")]`. Mention only.

---

## 2. Read models

**Common shape.**
- Every event projection is a `held_projection::Held<M>`, **in memory, never persisted**.
- Each is driven two ways:
  - inline by the kernel after each commit (`Registry::projector_handler`);
  - by a `CatchUp::new` (held positions) that the daemon loop steps, for what other processes commit.
- Gaps are filled from the store (`StoreFill`, which upcasts sessions).
- Every daemon start replays each source domain from sequence 0.

VERIFIED (`held-projection` lib doc; each crate's `caught_up`/`catch_up` is `CatchUp::new`; `core_link::Projectors::filled`).

A grep of `crates/core/read-model` for `Edge`, `.handle(`, `spawn(`, `Notify`, `SystemTime::now` and `std::fs::` finds nothing outside tests and `blocking_side`. So **the read models are side-effect free**. VERIFIED (this confirms the old audit's §1 claim).

### 2.1 `daemon-board` (`daemon_board::Boards`)

- **Folds:** `SOURCES = [sessions, runs]`. Every session as the session aggregate folds it (`SessionFold`, which holds a `SessionAggregate` plus `first_prompt`, `title_handed`, admissions, launches, clears, ends). Every run as `RunFold{state: RunState, ended_turns, last_failure, end_detail, end_code, end_args}`. VERIFIED.
- **State:** `sessions: BTreeMap<root text, SessionFold>`, `runs: BTreeMap<root text, RunFold>`. **Nothing is ever removed** except by a tombstone (purge), so it holds every session and run ever. VERIFIED.
- **Queries and callers:**

| Query | Scan | Caller |
|---|---|---|
| `titles_owed(now)` | all runs + all sessions | `session_policies::plan` (every round) |
| `titles_lost` | all runs | `Daemon` (`daemon.rs`, every round via `write_titles`) |
| `titles_handed_unrun` | all sessions × their handed attempts + all runs | `Daemon` at start |
| `titles_due` | all runs | `Daemon::write_titles` |
| `distills_due` | all runs | `Daemon::write_distills` (every round) |
| `lapsed` | all runs | `Daemon::follow_up_lapsed` |
| `restarts_due` (hosting.rs) | all sessions | `Daemon::restart_the_due` |
| `unrecorded_launches` | all sessions | `Daemon::migrate_agent_launches` (start) |
| `live_runs(mode)` | all runs | `daemon_api::destroy`, `Daemon`, `ctxloom_daemon::serve` |
| `awaiting_titler` | all sessions | `daemon_api::titles` (RPC) |
| `find(harp)` | linear over sessions | various |
| `session`, `run`, `run_of_root`, `launch_of`, `launch_from`, `admitted`, `clears`, `last_end`, `ends` | keyed | `session_policies::plan`, `daemon_api` (`hand_off`, `runs`), `run-launcher`, `library-application`, `hosted_terminals` |

- **Whole-history to-do lists:** **yes.** `titles_owed`, `titles_lost`, `titles_due`, `distills_due`, `lapsed`, `restarts_due` and `live_runs` each iterate every run or session ever, and their callers run every daemon round. VERIFIED. This confirms the old audit's §3 "to-do lists" for the shape of the code. I did not measure the cost.
- **Persisted:** no.

### 2.2 `pending-messages` (`pending_messages::PendingMessages`)

- **Folds:** `[sessions, runs]`, for `MessageSent`, `TurnQueued`, `MessagesJoined`, `TurnFed`, `TurnStartedRecorded`, turn ends, `RunEnded` and session close. VERIFIED (lib doc).
- **State** (`Pending`):
  - `sessions: id → Inbound{sent: Vec, closed, delivered, sent_ids: BTreeSet, unsettled}`;
  - `runs: root → Carried{session, ids, unfed, ended, given_back, delta}`;
  - the indices `carrying`, `with_unfed` and `owing`.
- **Queries:**
  - `owed()` iterates the `owing` index. This is **fixed** relative to the 12-10 diagnosis.
  - `unfed_runs()` iterates `with_unfed`. It is indexed.
  - `unfed(run)` is keyed. `pending(session)` is linear in that session's `sent`.
  - **`has_sent(session, id)` is a linear scan of `inbound.sent`**, even though `Inbound.sent_ids: BTreeSet` exists. VERIFIED: the old audit's claim still holds, and the fix is one line.
  - `buffered_runs()` scans all runs. Only the start migration calls it.
- **Callers:**
  - `session_policies::plan` (`owed`, `unfed_runs`, `has_sent`, each round);
  - `daemon_application` (`feed.rs`; `migrate_feed_buffer`);
  - `daemon_api` (`session show`, `watch`).

  VERIFIED (grep by crate).
- **Persisted:** no.

### 2.3 `pending-launches` (`pending_launches::PendingLaunches`)

- **Folds:** `[sessions, runs]`. A run's stage `Waiting → Started → Past` (`RunEnqueued`, `RunnerStartedRecorded`, `RunEnded`); each session's place (mint, loadouts per incarnation); `IncarnationOwed`; and leases (`leases::Leases`: `LeaseTaken`, `LeaseReleased`, `RunEnded`). VERIFIED.
- **State:** `runs: (session, incarnation) → Stage`, `keys`, `owed`, `places`, `leases`. **`Stage::Past` rows are never dropped.** VERIFIED.
- **Queries:**
  - `launches()`, `launchable()` and `started()` scan **every run ever**, filtering `Waiting`/`Started`;
  - `owed()` iterates the owed map (indexed);
  - `leases()` returns the open leases.

  VERIFIED.
- **Callers:**
  - `run_launcher::Launcher` (`launchable`, `launches`, `leases`);
  - `daemon_application::Daemon` (`launches`, `started`, `owed`, `leases`, `lease.rs`);
  - `ctxloom_daemon::hosted_terminals` (`launches`).

  VERIFIED.
- **Fresh replay per launcher.** `run_launcher::Launcher::new` still builds a **fresh `pending_launches::catch_up()`** and calls `.step(store, catalog)`, a full replay of sessions + runs, per one-shot or titler launcher. VERIFIED (`launcher.rs`; the old audit's §2.14 is still true).
- **Stale doc.** `leases.rs`'s doc says "the scheduler holds the instant it runs out". But `core_link::runs_lease` says no alarm is armed for a lease. INFERRED: the doc is stale.
- **Persisted:** no.

### 2.4 `session-index` (`session_index::SessionIndexes`)

- **Folds:** `[sessions, projects]`. It builds a `SessionAggregate` per stream, project harps, loadouts plus `Handed`/owed changes, and **every session's full transcript** (`transcripts: root → Folded{projection, entries: Vec<LogEntry>, printed, last}`). VERIFIED.
- **Queries:**
  - `rows()` (prebuilt `SessionRows`, rebuilt per touched session);
  - `records()`, which builds and **sorts a Vec of every session** on each call;
  - `find(harp)` and `find_by_native_id`, which call `records()` and then a linear search: O(N log N) per lookup;
  - `find_by_id` (keyed through `roots`), `transcript(id)`, `captured`, `first_prompt`, `name_of`, `project_harp`, `projects`, `resource`.

  VERIFIED.
- **Callers:** `daemon_api` (10 files), `ctxloom_daemon`, `sessions_application`, `reclaim_application`, `doctor_checks`, `daemon_application` and `daemon_api_client`. These are RPC handlers and the loop. VERIFIED (grep by crate).
- **To-do scan:** none here. The cost is `find(harp)` over all sessions per call, and all transcripts held in memory. INFERRED: memory grows with total transcript volume.
- **Persisted:** no.

### 2.5 `trust-index` (`trust_index::TrustIndexes`)

- **Folds:** `[trust]`.
- **State:** `TrustRow{name, project_id, trusted, user, grant_time}` per stream.
- **Queries:**
  - `named` (the `GetTrust` RPC);
  - `trusts(project_id)` (the launch gate);
  - `trusted_now()` (the `ListTrusts` RPC).
- **Callers:**
  - `daemon_api::trust`, and the launch flag in `runs.rs`, `terminal.rs`, `library_reads.rs`, `hand_off.rs` and `titles.rs`;
  - `daemon_application::Daemon`.

  The client's `HandleSync` names it. VERIFIED.
- **Persisted:** no.

### 2.6 `pending-approvals` (`pending_approvals::PendingApprovals`)

- **Folds:** `[approvals]`. One `ApprovalRow` per ask (`uid`, `name`, child/root refs and names, run, engine, tool, excerpt, options, timeout, `ask_time`, `state`, answer). Rows are never dropped except by a tombstone. VERIFIED.
- **Queries:**
  - `by_uid` and `view` are keyed;
  - `named(name)`, `asked_by(session, request_id)` and `listed(parent, root, waiting)` are **linear over every ask ever**.
- **Callers:**
  - `daemon_api::approvals` (`create_approval` dedupe, `list_approvals`, `wait_approval`);
  - `daemon_api::approval_watch`;
  - `daemon_api::top` (`listed(.., waiting=true)` per project);
  - `AnswerApproval`'s `HandleSync`.

  VERIFIED.
- **To-do scan:** `listed(.., waiting = true)` is the "asks to answer" list, computed by filtering all history. VERIFIED.
- **Persisted:** no.

### 2.7 `session-timeline` (`session_timeline::SessionTimelines`)

- **Folds:** `[sessions, approvals]`: lifecycle events, ask asked/settled, and transcript entries through `session_index::Projection`. VERIFIED.
- **State:**
  - `sessions: id → Timeline`, capped at `KEPT = 2000` entries per session;
  - `transcripts: root → Projection`, **a second in-memory transcript fold beside `session-index`'s**;
  - `asks: root → (session, name)`.
- **Queries and callers:** `entries`, `after(session, n)`, `last_activity_at`, `is_working` and `waiting_on`, used by `daemon_api::top` (`ctxloom top`, `deck`) and `daemon_application`. VERIFIED.
- **Persisted:** no.

### 2.8 `scheduler-due` (`scheduler_due::DueModel`), wrapped by `ctxloom_daemon::scheduling::SchedulerDues`

- **Folds:** `[scheduler]`. `AlarmArmed` inserts; `AlarmCancelled` and `AlarmFired` remove. VERIFIED.
- **State:** `streams: root → (target, Armed{alarm_id → (at, correlation)})`.
- **Queries:** `due_at_or_before(now)` and `next_after(now)`. Both iterate armed alarms only, across all scheduler streams ever (an empty entry stays).
- **Caller:** `scheduler_loop::SchedulerLoop::tick` / `run` (the clock runner).
- **Wake:** `SchedulerDues` notifies `woken: Arc<Notify>` from `dispatch`, a doorbell. VERIFIED. This confirms the old audit's §2.12.
- **To-do scan:** none over history. This is the model shape to copy.
- **Persisted:** no. Its doc says why: "a stored position with a lost in-memory fold would skip alarms". VERIFIED.

### 2.9 `library-checkout` (`library_checkout::LibraryCheckouts`)

- **Folds:** `[library]`, with the domain's own fold (`library_tree::Library::apply_page`). So its row per tree **is** the aggregate's state. VERIFIED.
- **State:**
  - `rows: root → Library`;
  - `intents: request_id → Known{root, intent, end}`, **every intent ever**;
  - `exports: request_id → BundleExported`, every export ever;
  - a change `log: VecDeque<Recorded>` (capped at `LOG_KEPT = 4096`);
  - `logged`, `last`.
- **Queries and callers:**
  - `tree`, `etag`, `trees` and `intent(request_id)` (a write's retry lookup), from `library_api::observe::Observations` (`held`, `known`, `exported`, `checkouts`), `daemon_api::{init, foreign, library_writes, deps_writes}` and `reclaim_application::held`;
  - `since(at)` and `gapped(at)`, from `daemon_api::reactions` (`WatchLibrary`).

  VERIFIED.
- **Role.** The application reads this read model to build the library commands' evidence (`base_oid`, `bases`), and the aggregate re-checks freshness on its own state. That is legitimate: an aggregate never reads a projection. VERIFIED.
- **Persisted:** no.

### 2.10 Not event projections: `library`, `deps`, `pin-changes`

- None of the three implements `ProjectorHandler` or depends on angzarr-embedded. They use `angzarr-yaml` only. VERIFIED (grep).
- **`library`** (~12k lines of non-test code) is the pure files-as-truth model of the library: refs, bundles, profiles, compose, config schema, and write planning. **`deps`** is the pure dependency model: `remotes.yaml`, `lock.yaml`, constraints, plans. **`pin-changes`** is the pure pin-change disclosure.
- "Read model" here means *a read model of files*, not a CQRS projection. **They are domain logic.** On a domain map they sit beside `isolation-axes` and `env-template` as stateless policy and parsing crates, and should not be drawn as projections. INFERRED (naming / design).

### 2.11 The projector that drives commands: `daemon_application::owed::OwedContexts`

This is not in `read-model`, but it is a `ProjectorHandler`.
- **Folds:** `[library, sessions, projects]`, into `Fold` (each tree's paths, each session's state and context, each project's harp). This is in memory and replayed from 0 at every start (`CatchUp::new`). VERIFIED.
- **What it does:**
  - **it sends `sessions::RecordLibraryChanged` facts from `dispatch`** (`OwedContexts::tell` → `edge.handle`);
  - it pre-filters with `sessions::touched(&context.bundles, &change.paths)` and `context.owes(..)` ("A first judgement of the pair, cheap: the session decides").

  VERIFIED. The old audit's §2.11/§3 #2 still holds: the cross-aggregate correlation lives in a projector that sends commands, with in-memory state.

---

## 3. Cross-aggregate dependency map

| # | Trigger (aggregate: event) | Effect (aggregate: command/fact) | Carrier | Symbol | Push / poll |
|---|---|---|---|---|---|
| 1 | approvals: `ApprovalAsked` (timeout > 0) | scheduler: `ArmAlarm` | **kernel policy** | `approvals::ArmsExpiry::asked` | push |
| 2 | approvals: `ApprovalAnswered` / `ApprovalWithdrawn` | scheduler: `CancelAlarm` | kernel policy | `approvals::ArmsExpiry::{answered, withdrawn}` | push |
| 3 | scheduler: `AlarmFired` (target approvals) | approvals: `RecordAlarmReached` → `ApprovalExpired` | kernel policy | `approvals::DeliverToApprovals` (`scheduler::delivery!`) | push |
| 4 | sessions: title failure | scheduler: `ArmAlarm` | kernel policy | `sessions::ArmsTitleRetry` (`sessions/src/retry.rs`) | push |
| 5 | scheduler: `AlarmFired` (target sessions/runs) | sessions / runs: `RecordAlarmReached` | kernel policy | `sessions::DeliverToSessions`, `runs::DeliverToRuns` | push |
| 6 | scheduler state (armed instant reached) | scheduler: `RecordAlarmDue` | **runner** (clock) | `scheduler_loop::SchedulerLoop::tick` over `SchedulerDues` | timer + `Notify` |
| 7 | library: `TreeObserved` / `StepApplied`; sessions: `LoadoutRecorded` | sessions: `RecordLibraryChanged` | **projector-as-PM** in the daemon loop | `daemon_application::owed::OwedContexts::{library, session, tell}` | push-ish (`CatchUp` stepped each `Daemon::tick`) |
| 8 | runs: answer recorded on a distill run | library: `ReplaceFile` + `RecordStepDone`; runs: `RecordDistillWritten` | **daemon loop** → application handler | `Daemon::write_distills` → `ctxloom_daemon::serve::DistillWrites` (`impl Distilling`) → `daemon_api::distill` | **poll** (`Board::distills_due`, all runs, every round) |
| 9 | RPC `DistillFragment` | distill-run: `RecordDistillHanded`, then runs (one-shot launch) | application handler | `daemon_api::Api::hand_distill`, `distill_fragment` | request |
| 10 | runs: titler answer | sessions: title facts; sessions/runs: `RecordOneShotHanded` | daemon loop | `Daemon::write_titles`, `session_policies::plan` `Step::Title` | **poll** (`titles_owed/due/lost`) |
| 11 | RPC `CreateApproval` (MCP server) | approval-names: `ClaimApprovalName`; approvals: `RecordApprovalAsked` | application handler, reading `session-index`, `pending-approvals` and the run stream | `daemon_api::Api::{create_approval, claim, recorded_ask}` | request |
| 12 | approvals: `ApprovalAnswered` / `Expired` | engine's tool call answered | **MCP server process**, waiting on the read model | `daemon_api::Api::wait_approval` / `approval_watch` ← `mcp_server` | push (projection `changed`) |
| 13 | trust: `TrustGranted` / `Revoked` | launch flags (`flags.trusted`) | read-side gate, no command | `trust_index::TrustIndex::trusts` in `daemon_api::{runs, terminal, hand_off, library_reads, titles}`, `Daemon` | read |
| 14 | run enqueue (RPC / one-shot) | user-settings: `RecordSettingsObserved`; run spec carries `user_settings_sequence` | application handler | `run_application::one_shot` `enqueue_recorded` → `settings_log::observed` | request |
| 15 | library read/write RPC | library: `RecordTreeListed`, `PurgeTrash` + `RecordStepDone` (and file deletion) | application handler (opportunistic) | `library_api::observe::Observations::{observe*, sweep_once, purge_due}` | request; **time policy run on reads** |
| 16 | library writes (deps pull, materialize) | library: `RunSequence`, `CreateDirectory`, `RecordTreeInstalled`, foreign `ReplaceFile` steps | application handler (a resumable saga keyed by request id) | `daemon_api::{deps_writes, foreign, library_writes}` | request; retry resumes |
| 17 | daemon start | sessions/runs: migration facts; store-migration: `RecordMigrationApplied` | daemon start-up | `Daemon::{migrate_feed_buffer, migrate_agent_launches}` | once |
| 18 | sessions: removal (RPC) | projects: `RemoveSession` → `SessionRemovalIntended`, then `RecordRemovalStepDone` per step (including purging session streams) | application handler | `daemon_api::{server, destroy}`, `sessions_application::projects` | request |

The table is VERIFIED for every symbol named, and for push/poll where the shape was read. Row 10 is mainly the other agent's area, carried over from the old audit's §2.3 and checked only for the board queries.

**Pattern:**
- Only rows 1–5 are kernel policies. All five are timer plumbing.
- Every other cross-aggregate flow is one of:
  - an RPC handler doing several writes in sequence (rows 9, 11, 14, 15, 16, 18);
  - a daemon-loop poll over an O(history) query (rows 8, 10);
  - a projector that sends commands (row 7).
- No domain-level cross-aggregate reaction is a policy or a process manager registered with the kernel.

---

## 4. The old audit (`architecture-audit-2026-12-11.md`, db04ebe83) checked against 495e59a93

| Claim | Status |
|---|---|
| 5 kernel policies, push, resumed at start | **Confirmed** (`core_link`) |
| Read models are pure (no side effects) | **Confirmed** (grep) |
| `OwedContexts` is a PM registered as a projector, sends from `dispatch`, replays 3 domains at start | **Confirmed**. Its doc now says "decides nothing", but `library()` still pre-filters with `touched` / `owes` |
| Board to-do lists (`titles_*`, `distills_due`, `restarts_due`, `lapsed`, `unrecorded_launches`) are O(history) | **Confirmed** (code shape) |
| `Pending::owed` fixed to an index | **Confirmed** (`owing` set) |
| `Pending::has_sent` linear | **Confirmed**, and `sent_ids` already exists unused there |
| `Launcher::new` fresh `catch_up()` + `CatchUp::step` per one-shot | **Confirmed** |
| `SchedulerLoop` is a correct clock runner; `SchedulerDues.woken: Arc<Notify>` doorbell | **Confirmed** |
| `library_api::observe::Observations` is an application handler with an edge cache | **Confirmed, with an amendment**: it also runs the trash-purge time policy (`purge_due`) on reads, sending `PurgeTrash` and deleting files |
| New, not in the old audit | `pending-launches` `launches()` / `started()` scan every run ever; `pending-approvals` `listed` / `asked_by` / `named` scan every ask ever; `session-index` `find` sorts every session per call; two in-memory transcript folds (index and timeline); the user-settings revert key collision (INFERRED); `RecordTreeObserved` has no production sender |

---

## 5. Sizing verdicts (aggregate or not)

| Domain | Decides? | Verdict |
|---|---|---|
| approvals | yes (state machine, option validation, re-checked expiry) | a real aggregate, correctly sized |
| approval-names / project-names / session-names | uniqueness only | correct pattern, **triplicated**; candidate: one generic name-claim domain |
| scheduler | mechanical (fire once per armed instant) | correct; infrastructure (to be lifted into angzarr) |
| library | yes (per-path CAS, existence, intent attribution / supersession) | real, but **oversized**: observation log + write saga + trash lifecycle + export/foreign records + deps install on one stream. Several refusals are app evidence passed through. Candidate split: tree (observation + etags) vs a write PM |
| trust | no (a toggle; `PlanStale` compares two client fields) | **too thin**: a register. Candidate: merge into `projects` |
| user-settings | no (change-detect dedupe) | **too thin**: a log. Possible revert bug (INFERRED) |
| distill-run | no (a once-marker) | **too thin**: an idempotency gate, and it duplicates `RecordOneShotHanded` on sessions. Candidate: one "launch handed" gate domain, or a fact on the run |
| store-migration | no (a once-marker) | infrastructure; drop from the domain map |
| projects (sessions crate) | identity: yes; removal: evidence only | mixed; the removal saga rides on the project stream (other agent's scope) |
| declared-engines, env-template, isolation-axes; read-model/library, deps, pin-changes | pure functions over files and config | domain policy and parsing crates, not aggregates and not projections |

## Deferred / not covered

- The sessions and runs aggregates, the session removal saga's detail, and `NameClaimAggregate` / `ProjectNameAggregate` beyond their signatures are the other agent's.
- The CPU and memory cost of every O(history) query, and of the in-memory transcripts: code shape only, nothing measured.
- Whether angzarr's external-id dedupe is per stream and forever, which decides the user-settings revert defect: not checked in angzarr.
- The body of `daemon_api::distill`'s write path (`RecordDistillWritten`) and `session_policies::plan`'s title steps: read only where cited.
- The `library` read model's 12k lines (its internals): not audited, only classified.
