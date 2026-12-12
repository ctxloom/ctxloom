# The `sessions` and `runs` write-side domains: inventory and seams (2026-12-11)

**Source.** origin/main 495e59a93, from the scratchpad snapshot `src/`. Read only: nothing was built or run.
**Tags.** VERIFIED = read in the code (crate + symbol cited). INFERRED = reasoned from the code's shape, not traced end to end.
**Note.** The snapshot root has **no `CLAUDE.md`**, so conventions were taken from the crate docs (`sessions` lib doc, `runs` lib doc, `session_policies` lib doc). VERIFIED (`ls src/`).

---

## 0. Size, and what the crates hold

| crate | prod `.rs` lines | test `.rs` lines | protos |
|---|---|---|---|
| `sessions` (`crates/core/domain/sessions`) | 5,829 | 7,219 | `proto/ctxloom/sessions/v1/*`: 2,847 lines (sessions 807, capture 784, daemon 665, projects 372, outbox 127, names 92) |
| `runs` (`crates/core/domain/runs`) | 2,001 | 3,166 | `proto/ctxloom/runs/v1/runs.proto` 1,229 (+ `distill_runs.proto` and `store_migrations.proto`, which belong to other crates) |

VERIFIED (`wc`). So the "~13k" of `sessions` is 45% production code and 55% tests. The production code is about 5.8k lines, and the session aggregate's own share is smaller still, because:

- **The `sessions` crate holds four aggregates, not one.** VERIFIED (`sessions` lib: `SessionAggregate`, `NameClaimAggregate` in `names.rs`, and `ProjectAggregate` plus `ProjectNameAggregate` in `projects.rs`). The domains are `sessions`, `session-names`, `projects` and `project-names` (`state.rs` `SESSION_DOMAIN`, `NAMES_DOMAIN`, `PROJECTS_DOMAIN`, `PROJECT_NAMES_DOMAIN`). About 820 prod lines (`projects.rs`, `names.rs`, `name.rs`) are not the session aggregate. A first, almost free split is to move `projects` and `project-names` into a crate of their own. They share only `SessionRejection`, `validate` and `NAMESPACE`.
- About 900 lines of `sessions/src/aggregate.rs` are the 21 capture-fact handlers and their no-op `#[applies]`. They are boilerplate (§1.3, cluster S-A).

---

# PART 1: `sessions` (`SessionAggregate`, domain `sessions`)

## 1.1 Stream identity

- **Root:** UUIDv5(`NAMESPACE`, `"projects/{project}/sessions/{session}"`), where both segments are harps. VERIFIED (`sessions::name::root_of`, `SessionName::id`/`root`; lib doc). `NAMESPACE` is fixed for ever (`name.rs` doc).
- **Name uniqueness:** a separate claim stream with **the same root** in domain `session-names` (`NameClaimAggregate`: `ClaimName`, `ReleaseName`). VERIFIED. A destroyed session's name stays claimed (lib doc). VERIFIED (doc only).
- **One stream = one session for its whole life**, across all its incarnations (runs), rotations of the engine's native session, closes and reopens. VERIFIED (state carries `incarnation`, `rotations`, `closed`, with reopen via `SessionReopened`).
- **correlation_id: none is used.** No session or run command or fact sets `CommandPage.correlation_id`. Books are built with `..CommandPage::default()` (`sessions::keyed_book`, `sessions::fact_book`, `sessions::bind_book`), and `daemon_api_grpc::runner_writes` sets `correlation_id: None`. The only non-test setter in the tree is `scheduler_loop` (an alarm's delivery carries the alarm's correlation). VERIFIED (grep `correlation_id`).
- **Idempotency** comes instead from a command id: `sessions::command_id(key)` = UUIDv5(UUIDv5(URL, "ctxloom:command"), key). Facts use `FactOrigin.external_id`. Keys are cause-derived, for example `send:<msg>`, `cascade:<owner>:<child>`, `notice:<child>:<inc>`, `bind:<session>:<native>`, `incarnation-ended:<s>:<n>`, `loadout:<s>:<inc>`, `owed:<s>:<tree>@<seq>`, `handed:<s>:<epoch>:<nonce>:<ids>`, `title-run:<s>:<retitle>:<attempt>`, `agent-launched:<s>`, `watch:<s>:<watcher>:open|close`. VERIFIED (`sessions::daemon::command_id`, `keyed_book`; key helpers in `sessions` lib, `daemon.rs`, `launch.rs`, `outbox.rs`).
- **Per-project store:** each `Keyed` carries a `project_id`, and a child minted in another project is minted "in the target store" (`session_policies::launch` doc). INFERRED: every project has its own store, so an owner and its child may live in different stores. That matters for any split that wants an owner and a child in one transaction: they cannot be.

## 1.2 State (`sessions::SessionState`), grouped by concern

"Decision-read" means a `#[handles_*]` rule reads the field. "Record-only" means only `apply` writes it and no rule in the crate reads it; read models and the loop use it. VERIFIED by reading every rule (`lib.rs`, `daemon.rs`, `lifeline.rs`, `wake.rs`, `outbox.rs`, `context.rs`, `deliveries.rs`) and by grep.

| Concern | Fields (type) | Meaning | Decision-read? |
|---|---|---|---|
| **Identity / mint** | `harp: String`, `project_id`, `project_dir`, `output_dir`, `engine`, `origin: Option<Origin>`, `started_at: Timestamp`, `depth: u32`, `owner: Option<SessionRef>`, `workspace`, `runtime` | Set once by `SessionMinted` | `harp` (= "live", read everywhere via `live`), `project_id` (LaunchChild requester check), `engine` (SendMessage/Resume), `depth` (ChildAdmitted), `owner` (owner_may, takes), `workspace` (Resume), `runtime` (LaunchChild containment; copied into IncarnationOwed). **Record-only:** `project_dir`, `output_dir`, `origin`, `started_at` |
| **Engine binding / lineage** | `native_id`, `transcript_path`, `engine_version`, `rotations: Vec<Rotation>` | The engine's native session and transcript, plus displaced bindings | All read: by `engine_bound`, `adopted`, and `native_id` by Resume/Rehost/RequestRestart (`NoNativeSession`) |
| **Keep** | `kept: bool` | Keep the transcript | Read only by `kept_changed` (a no-op check). Removal reads it outside, as evidence (§1.8) |
| **Lifeline (incarnations)** | `incarnation: u32`, `open_incarnation: Option<u32>`, `restart_owed: Option<RestartOwed>`, `rehosted_at: Vec<Timestamp>`, `incarnation_lost_at: Option<Timestamp>`, `ended_at: Option<Timestamp>` | The incarnation owed or open, re-host budget history, last loss | All decision-read except `ended_at` (record-only) |
| **Close** | `closed: bool`, `closed_cause`, `closed_by: Option<SessionRef>` | Terminal close (reopenable by resume) | `closed` is read by nearly every command. **Record-only:** `closed_cause`, `closed_by` (`session_policies::plan` reads them) |
| **Children (owner side)** | `children: Vec<Child{session, root}>` | Children admitted and not yet ended, failed or forgotten | Read by LaunchChild (delegation count), EndChild, ForgetChild, RecordChildLaunchFailed (`holds`) |
| **Own launch** | `driven: bool`, `grant: Option<Grant>` | `AgentLaunched` recorded: the daemon hosts it | `driven` is read by `takes` (deliveries). **`grant` is record-only**: LaunchChild takes `delegation_limit` from the command, not from `grant` |
| **Title** | `title`, `titled`, `title_generated`, `retitle`, `title_failed_for: Option<String>`, `title_failure`, `title_failures: u32`, `title_failed_at`, `title_failure_kind: i32`, `title_failure_inputs` | Title text, plus the titler's retry bookkeeping | All read by the title rules, except `title_failure` and `title_failure_inputs` (record-only) |
| **Mailbox / terminal wake** | `pending_messages: Vec<String>`, `wake_outstanding`, `wake_unanswered`, `woken: Vec<String>`, `watchers: Vec<String>` | Message ids sent and not yet delivered (via hook), the single outstanding wake, and watchers (who makes a primary wakeable) | `pending_messages` (DeliverMessages), `wake_outstanding` and `wake_unanswered` (IssueWake/DisarmWake/DeliverMessages), `watchers` (SendMessage via `wakeable`, watch facts). **`woken` is record-only** (the MCP poster reads it) |
| **Context (library loadout)** | `context: Option<ContextHanded{bundles, loaded_at, covered}>`, `context_epoch: u32` | What the loadout drew on and which tree positions it covers; count of clears and compactions | `context` is read by RecordLibraryChanged. **`context_epoch` is record-only** (`daemon_api::hook_context` keys deliveries by it) |
| **Outbox** | `outbox: Option<OutboxState>` | The client-side fact hold's phase | **Record-only** (read by `top`, `hold`, `hook_context`, the frontend) |

**Finding (VERIFIED):** about 14 of 47 fields are carried in aggregate state only because read models fold the session **through the aggregate**. `daemon_board::Board` keeps `fold.aggregate.state()` per session, and `sessions::apply` is public "so a reader of the stream folds as the aggregate does". The state is therefore both a write model and a shared read model. Any split has to keep those readers working, or give them their own projections.

## 1.3 Commands and facts

Refusal codes are `SessionRejection::code` (`sessions/src/rejection.rs`), for example `no-session`. On the wire the refusal is a typed message (`NoSession`, ...). "→ none" means the rule records nothing in that case. All VERIFIED (`sessions/src/aggregate.rs` handlers and the rule fns they call).

### Commands (refusable)

| Command (key fields) | Checks → refusals | Emits | Rule fn |
|---|---|---|---|
| `MintSession` (harp, project_id, project_dir, output_dir, engine, origin, depth, owner, workspace, runtime, title) | stream holds a session → `session-exists`; harp grammar → `harp-invalid` | `SessionMinted` + `IncarnationOwed{1,"first"}` | `session_minted`, `lifeline::first_owed` |
| `SetKept` (kept) | `no-session`; → none if unchanged | `KeptChanged` | `kept_changed` |
| `SetSessionTitle` (title, requester) | `no-session`, `not-owner`; → none if same and not generated | `TitleSet{generated:false}` | `title_set` |
| `SuggestTitle` (title, run) | `no-session`; → none if already titled and no retitle stands, or title unusable. **`run` is not checked** | `TitleSet{generated:true}` | `title_suggested` |
| `RequestRetitle` (id, requester) | `no-session`, `not-owner`; → none if same id | `RetitleRequested` | `retitle_requested` |
| `AdoptRotations` (rotations) | `no-session`; → none if nothing new | `SessionAdopted` | `adopted` |
| `RecordEnd` (at) | `no-session` | `EndRecorded` | `end_recorded` |
| `CloseSession` (cause, requester) | `no-session`, `not-owner`; → none if already closed | `SessionClosed` | `daemon::closed` |
| `SendMessage` (message_id, delivery, text, requester, in_reply_to, record_unwakeable) | `no-session`, `session-closed`; non-wake from non-owner → `not-owner`; unwatched primary → `not-wakeable` (unless wake + record_unwakeable); delivery not in `takes` → `delivery-unsupported` | `MessageSent` (+ `IncarnationOwed{inc+1,"wake"}` when no incarnation is open, except the unwatched-primary notice path) | `daemon::message_sent`, `deliveries::takes` |
| `ClearChild` (clear_id, requester) | `no-session`, `session-closed`, `not-owner` | `ClearRequested` | `daemon::clear_requested` |
| `LaunchChild` (child_project_id, child_session, child_root, trust{same_project,trusted}, delegation_limit, requester, runtime, workspace) | requester ≠ self or other project → `not-owner`; empty target → `child-target-missing`; bad axis → `isolation-axis-invalid`; `owner-closed`; no open incarnation → `no-open-incarnation`; child runtime less contained → `less-contained-child`; `children.len() >= delegation_limit` → `delegation-limit`; `!same_project && !trusted` → `untrusted-target` | `ChildAdmitted{child, child_root, depth+1}` | `daemon::child_launched` |
| `ResumeSession` (harp, engine, workspace, runtime) | not live → `session-destroyed`; open incarnation → `session-running`; engine differs → `engine-mismatch`; workspace differs → `workspace-mismatch`; no native id → `no-native-session`. (`SessionUnknown` is listed but never raised here; the caller raises it) | `SessionReopened` (if closed) + `IncarnationOwed{inc+1,"resume"}` | `lifeline::resumed` |
| `RehostSession` (cause, runtime) | `no-session`, `session-closed`, `session-running`, `no-native-session`; cause `rehost` with ≥60 re-hosts in the hour before the last loss → `rehost-budget-spent` | `IncarnationOwed{inc+1, cause}` | `lifeline::rehosted`, `recent_rehosts` |
| `RequestRestart` (reason, note) | `no-session`, `session-closed`, no open incarnation → `no-run-to-restart`, `no-native-session`; → none if a restart is already owed | `RestartOwed{reason, incarnation, note}` | `lifeline::restart_requested` |
| `IssueWake` (nonce, woken) | `no-session`, `session-closed`; another wake outstanding → `wake-outstanding` | `WakeIssued` | `wake::wake_issued` |
| `DisarmWake` (nonce) | `no-session`; → none unless it is the outstanding nonce | `WakeDisarmed` | `wake::wake_disarmed` |
| `DeliverMessages` (message_ids, wake_nonce) | `no-session`; keeps only ids still pending; redeems if nonce = outstanding or last unanswered | `MessagesDelivered`? + `WakeRedeemed`? | `wake::delivered` |
| `EndChild` (child, cause) | `no-session`; → none if not held | `ChildEnded` | `daemon::child_ended` |
| `ForgetChild` (child) | `no-session`; → none if not held | `ChildForgotten` | `daemon::child_forgotten` |

### Facts (never refused; "→ none" on no live session unless noted)

| Fact (key) | Gate | Emits |
|---|---|---|
| `BindEngineSession` (native_id, transcript_path, engine_version) | live; → none if unchanged; a new id with a transcript = rotation | `EngineSessionBound{displaced?}` |
| `RecordTitleFailed` (retitle, reason, attempt, kind, inputs) | live and `attempt == failures_for(retitle)+1` | `TitleFailed` |
| `scheduler::RecordAlarmReached` (alarm_id, at) | live, failure retryable, alarm id = `title_retry_alarm(root, failures)`, at = `title_retry_at(failed_at, failures)` | `TitleRetryDue{attempt}` |
| `RecordIncarnationEnded` (incarnation, cause) | live and `open_incarnation == incarnation` | `IncarnationEnded{notice_parent = cause != "idle-reaped"}` |
| `RecordChildLaunchFailed` (child, reason) | live and child held | `ChildLaunchFailed` |
| `RecordAgentLaunch` (launch: AgentLaunch) | **none: recorded even with no session minted** (it precedes the mint) | `AgentLaunched` |
| `RecordWatchOpened` (watcher) / `RecordWatchClosed` (watcher, cause) | opened: live, not already open; closed: open (**no liveness check**) | `WatchOpened` / `WatchClosed` |
| `RecordLoadout` (loadout, incarnation, covered) | live | `LoadoutRecorded` |
| `RecordContextRedelivered` (bundles, cause, size, sha256, carried_by, covered) | live | `ContextRedelivered` |
| `RecordLibraryChanged` (tree, sequence, paths, recorded) | live, has a loadout, change not covered and touches a bundle or config | `ContextOwed` (`context::owed_by`) |
| `RecordClearHanded` (clear_id) | live | `ClearHanded` |
| `RecordOneShotHanded` (retitle, attempt) | live | `OneShotHanded` |
| `RecordOutboxDraining` / `RecordOutboxFlushed` / `RecordOutboxNoticeSaid` | live | `OutboxDraining` / `OutboxFlushed` / `OutboxNoticeSaid` |
| **21 capture facts**: `RecordPromptSubmitted`, `RecordAssistantText`, `RecordToolCall`, `RecordToolStarted`, `RecordToolFailed`, `RecordToolDenied`, `RecordTurnFailed`, `RecordTurnEnded`, `RecordSubagentStarted`, `RecordSubagentStopped`, `RecordNotified`, `RecordEngineSessionEnded`, `RecordElicitationAsked`, `RecordElicitationAnswered`, `RecordPromptExpanded`, `RecordInstructionsLoaded`, `RecordTaskCreated`, `RecordTaskCompleted`, `RecordCompaction`, `RecordCaptureGap`, `RecordConversationCleared` | live only; payload copied 1:1 | the matching past-tense event |

## 1.4 Events and what their apply touches

VERIFIED (`sessions::apply`, `daemon::apply`, `lifeline::apply`, `wake::apply`, `outbox::apply`).

| Event | Payload (short) | State touched |
|---|---|---|
| `SessionMinted` | all mint fields | identity group; `title`/`titled` if a launch title is given |
| `EngineSessionBound` | native_id, transcript_path, engine_version, displaced? | binding; `rotations` += displaced |
| `SessionAdopted` | rotations | `rotations` (merged, sorted) |
| `KeptChanged` | kept | `kept` |
| `TitleSet` | title, generated | `title`, `titled`, `title_generated`; clears `retitle` and all `title_fail*` |
| `RetitleRequested` | id | `retitle` |
| `TitleFailed` | retitle, reason, attempt, kind, inputs | `title_failures`, `title_failed_for`, `title_failure`, `title_failed_at`, `title_failure_kind`, `title_failure_inputs` |
| `TitleRetryDue` | attempt | none (it wakes the daemon's round) |
| `EndRecorded` | at | `ended_at` |
| `IncarnationOwed` | incarnation, reason, runtime | `incarnation`, `open_incarnation`; `restart_owed = None`; `rehosted_at` += now if reason `rehost` |
| `RestartOwed` | reason, incarnation, note | `restart_owed` |
| `IncarnationEnded` | incarnation, cause, notice_parent | `open_incarnation = None`, `incarnation_lost_at`, `ended_at`, prunes `rehosted_at` |
| `SessionClosed` | cause, requester | `closed`, `closed_cause`, `closed_by` |
| `SessionReopened` | cause | clears close fields |
| `ChildAdmitted` | child, child_root, depth | `children` += |
| `ChildLaunched` (**legacy**, no emitter) | full launch inputs | `children` += |
| `ChildEnded` / `ChildForgotten` / `ChildLaunchFailed` | child (+cause/reason) | `children` -= |
| `AgentLaunched` | launch (owner, harp, engine, agent, prompt, env, settings, title, runtime, workspace, grant) | `driven = true`, `grant` |
| `MessageSent` | message_id, delivery, text, sender, in_reply_to | `pending_messages` += id |
| `MessagesDelivered` | message_ids | `pending_messages` -=, `woken` -= |
| `WakeIssued` | nonce, woken | `wake_outstanding`, clears `wake_unanswered`, `woken` += |
| `WakeDisarmed` | nonce | `wake_outstanding` cleared, `wake_unanswered = nonce` |
| `WakeRedeemed` | nonce | both wake fields cleared |
| `WatchOpened` / `WatchClosed` | watcher (+cause) | `watchers` |
| `LoadoutRecorded` | loadout, incarnation, covered | `context` replaced |
| `ContextRedelivered` | bundles, cause, size, sha256, carried_by, covered | `context.covered` advanced |
| `ConversationCleared` | native_session, trigger | `context_epoch += 1` |
| `Compacted` | prompt_id, phase, trigger, summary | `context_epoch += 1` on phase AFTER |
| `OutboxDraining` / `OutboxFlushed` / `OutboxNoticeSaid` | counts, keys | `outbox` |
| `ContextOwed` | tree, sequence, bundles, paths | none |
| `ClearRequested` / `ClearHanded` / `OneShotHanded` | clear_id / retitle, attempt | none |
| the 19 other capture events (`PromptSubmitted` ... `TaskCompleted`, `CaptureGapped`) | hook payloads | none |
| `StopOrdered`, `SessionEnded` (**retired**, no emitter) | reason / native_session | none |

**Count:** 59 events. **26 touch no state**: the 19 capture events that fold to nothing (including `CaptureGapped`), the retired `SessionEnded` and `StopOrdered`, and `ContextOwed`, `ClearRequested`, `ClearHanded`, `OneShotHanded` and `TitleRetryDue`. The legacy `ChildLaunched` still folds into `children`. VERIFIED (`sessions::apply`).

**Dead or legacy write paths.** `AdoptRotations` has no sender outside tests. `RecordEnd` is sent only by `ctxloom_daemon::seed` (test-support). `ChildLaunched`, `StopOrdered` and `SessionEnded` are folded for old streams only. VERIFIED (grep). `ctxloom_daemon::seed` and `record` are test-support only (their module docs).

## 1.5 Invariants actually protected (decisions that need the stream's own state)

Real invariants. Each is VERIFIED in the rule fns named.

1. **One mint per stream, a valid harp** (`session_minted`).
2. **Incarnation lifeline: at most one incarnation open; numbers rise by one.** `IncarnationOwed` comes only from Mint, SendMessage (none open), Resume (none open), Rehost (none open). `RecordIncarnationEnded` closes only the open number. `RequestRestart` needs one open and is idempotent (`lifeline` module).
3. **Re-host budget:** ≤ 60 `rehost` re-hosts in the hour before the last loss (`recent_rehosts`, `REHOST_BUDGET`).
4. **Resume compatibility:** same engine, same workspace axis, a native session bound (`resumed`).
5. **Close is terminal for new work:** no message, clear, wake, re-host, restart or child launch while closed. Only `ResumeSession` reopens (`daemon::open`, `resumed`).
6. **Owner authority (tree rule):** steer, urgent, interrupt, clear, close, title and retitle from a session other than the owner → `not-owner` (`daemon::owner_may`). LaunchChild only from the owner itself (`child_launched`).
7. **Delegation:** owner open, running (open incarnation), runtime containment, open-children count below the limit, and target trust (`child_launched`). The limit and the trust are **evidence passed in the command**, not state.
8. **Deliverability:** a delivery must be in what the target takes: engine table for driven or owned sessions, wake only while watched for primaries (`message_sent`, `deliveries::takes`).
9. **Wake protocol:** one wake outstanding; disarm or redeem only the matching nonce; a message is delivered once (`wake` module).
10. **Title retry protocol:** a failure counts only as the next attempt for the current retitle id; an alarm counts only if it matches the armed id and instant; a suggestion never overwrites a held title unless a retitle stands (`title_failed`, `title_retry_due`, `title_suggested`).
11. **Context owed:** a library change is owed only past the covered position and only if it touches the loadout (`context::owed_by`).
12. **Children set membership:** end, forget and launch-failed act only on held children (`holds`).
13. **Watch set, launch-once (keyed), binding/rotation lineage dedup** (`watch_opened`, `engine_bound`, `adopted`).

Mere record-keeping (always accepted on a live session, nothing decided):

- The 21 capture facts.
- `RecordOutbox*`, `RecordClearHanded`, `RecordOneShotHanded`, `RecordContextRedelivered`, `RecordLoadout`.
- `RecordAgentLaunch` (not even liveness-gated).
- `ClearChild` beyond closed and owner, and `RecordEnd`.

These are 31 of the 56 handlers (19 commands, 37 facts). VERIFIED.

## 1.6 Who sends to it

VERIFIED by grep for constructions outside the domain and outside tests. Crate → symbol or file.

| Command / fact | Senders |
|---|---|
| `MintSession` | `session_policies::launch` (child, Step::Launch); `run_application::one_shot` (interactive, one-shot and titler sessions) |
| `ClaimName` / `ReleaseName` (name-claim agg.) | `session_policies::launch`; `run_application::one_shot` |
| `BindEngineSession` | `runs_application::capture` / `facts` (hook path); `runner_core::record`; `run_launcher::launcher` |
| capture facts (`RecordPromptSubmitted` ...) | `runs_application::capture::Capture` (engine hooks, through `runs_application::hold::Holding`); `runner_core::record` (`RecordConversationCleared`) |
| `RecordOutboxDraining` / `Flushed` | `runs_application::hold` (the client-side flusher) |
| `RecordOutboxNoticeSaid`, `DeliverMessages` | `daemon_api::hook_context` (`DeliverHookContext` RPC); `DeliverMessages` is also allowlisted for runs in `runs_application::run_gate` |
| `SetKept`, `RequestRestart` | `daemon_api_client::caller` (CLI: `session keep`, `session restart`) |
| `SetSessionTitle`, `RequestRetitle`, `ClearChild` | `daemon_api_client::caller` (CLI/MCP), requester stamped by `runs_application::stamp` |
| `SuggestTitle` + run `RecordTitleWritten` | `session_policies::title_written` (driven by `Daemon::write_titles`) |
| `RecordTitleFailed` | `session_policies::title_failed` (driven by `Daemon::record_lost_titles` / `record_unrun_titles`) |
| `RecordAlarmReached` | `scheduler_loop` via `sessions::DeliverToSessions`; the alarm is armed by the `sessions::ArmsTitleRetry` policy on `TitleFailed` |
| `RecordOneShotHanded`, `RecordClearHanded`, `RecordLoadout` (children) | `daemon_application::daemon` (`Daemon` round: titler hand, clear hand, start) |
| `RecordLoadout` (own) | `run_application::one_shot` |
| `RecordLibraryChanged` | `daemon_application::owed::OwedContexts` |
| `RecordContextRedelivered` | `daemon_api::reactions` |
| `RecordWatchOpened` / `Closed` | `daemon_api::watch` (`watch_opened_book`, `watch_closed_book`); `daemon_application::watches` (close at daemon start) |
| `RecordAgentLaunch` | `daemon_api::hand_off` (`CreateHandOff`, before LaunchChild); `daemon_application::agent_launches` (legacy migration) |
| `LaunchChild` | `daemon_api_client::caller` (`child_launch`), stamped by `runs_application::stamp`; allowlisted in `run_gate`/`user_gate`; `daemon_api::shown` |
| `SendMessage` | `daemon_api::actions` (`session send`); `session_policies::notice`, `drain_guidance`, `plan` (`notices`); `daemon_application::rehost` (budget notice) |
| `CloseSession` | `daemon_api::actions` (CLI close); `session_policies::cascade`, `destroy` |
| `EndChild`, `ForgetChild`, `RecordChildLaunchFailed` | `session_policies::child_ended`, `destroy`, `launch_failed` |
| `ResumeSession` | `run_application::one_shot` (`run --session`) |
| `RehostSession` | `daemon_application::rehost` (Step::Rehost) |
| `IssueWake`, `DisarmWake` | `daemon_api_client::caller_wake` (the MCP server's `Waker`) |
| `RecordIncarnationEnded` | `runs_application::facts::Facts::incarnation_ended`, called by `run_application::one_shot`, `run_launcher::launcher` (orphan sweep), `daemon_application::adopt` |

**Observation (VERIFIED):** a run's end reaches its session **imperatively**. Every runner path calls `incarnation_ended` after its run ends. No policy maps `runs::RunEnded` to `sessions::RecordIncarnationEnded`, and the `cause` text is chosen by the caller. For hosted children that is `Daemon::end_cause`, from the in-memory sets `closing`, `stopping`, `restarting` and `drained`. This confirms audit §2.5.

## 1.7 SEAMS inside `sessions`

Each cluster lists its members, the state it reads and writes, and the evidence for independence or the coupling. "Cleanliness" ranks how cheaply it could leave the stream.

### S-A. Transcript capture (cleanest)

- **Members:** the 21 capture facts and their events listed above; `Compacted` and `ConversationCleared` included.
- **State:** reads only `harp` (liveness). Writes nothing, except `ConversationCleared` and `Compacted(AFTER)` → `context_epoch`.
- **Evidence:** each handler is `record(live(&self.session).ok().map(|_| ...))`, and `apply` folds them to nothing (`sessions::apply` arm "The transcript's observations are the read side's"). VERIFIED.
- **Coupling:** (a) the liveness gate; (b) `context_epoch`, which is record-only and read by `daemon_api::hook_context` for `hook_delivery_key`. It could be derived by a projection, or kept as a tiny counter on the new stream.
- **Shape:** a `transcript` stream per session (same root, another domain), or an append-only log. Volume is the point: capture is the bulk of the 157 MB sessions domain cited in the audit (INFERRED; it is the high-frequency path).

### S-B. Outbox signal (very clean)

- **Members:** `RecordOutboxDraining`, `RecordOutboxFlushed`, `RecordOutboxNoticeSaid` → `Outbox*` events; state `outbox`.
- **Evidence:** `outbox.rs` reads only `live`. No other rule reads `outbox`. VERIFIED.
- **Coupling:** liveness only.

### S-C. Context / loadout (clean)

- **Members:** `RecordLoadout`, `RecordContextRedelivered`, `RecordLibraryChanged` → `LoadoutRecorded`, `ContextRedelivered`, `ContextOwed`; state `context` (plus `context_epoch` from S-A).
- **Evidence:** `context::owed_by` reads only `context`; no other rule reads `context`. VERIFIED.
- **Coupling:** liveness. `LoadoutRecorded.incarnation` names an incarnation but nothing checks it against the lifeline. VERIFIED.
- **Entity hint:** "the context handed to incarnation N" has cardinality per incarnation (`loadout_key(session, incarnation)`). It could live on the run stream or on a `session-context` stream.

### S-D. Title + titler retry (clean, but a cross-stream saga)

- **Members:** `SetSessionTitle`, `SuggestTitle`, `RequestRetitle`, `RecordTitleFailed`, `RecordAlarmReached`, `RecordOneShotHanded` → `TitleSet`, `RetitleRequested`, `TitleFailed`, `TitleRetryDue`, `OneShotHanded`; the 10 `title*` and `retitle` fields; policy `ArmsTitleRetry`; `DeliverToSessions`.
- **Evidence:** the title rules read only title fields, plus `live` and `owner` (via `owner_may`). No other rule reads a title field. `SessionMinted.title` writes `title`/`titled` (launch title). VERIFIED.
- **Couplings:**
  1. `owner_may`, which reads `owner`, an immutable mint fact and safe to copy.
  2. Mint seeds `titled`.
  3. The scheduler alarm is delivered to the **session** domain (`DeliverToSessions`), so a split moves the delivery target.
  4. The titler attempt is **a different entity**, keyed (session, retitle, attempt), whose state is spread over three places: the session (`retitle`, `title_failures`, `OneShotHanded`), the titler's own run (`runs::TitlePurpose`, `answer`, `title_written`), and the titler's own internal session (`Origin::Internal`, minted by `run_application::one_shot`). `daemon_board::Board::titles_owed`, `titles_lost`, `titles_handed_unrun` and `titles_due` join them. VERIFIED.
- **Shape:** a `titles` aggregate per session (or a titler PM keyed per session), owning title, retitle and attempts. The title text itself is a read model plus a `TitleSet` fact.

### S-E. Mailbox and terminal wake (medium: coupled to lifeline and identity)

- **Members:** `SendMessage`, `DeliverMessages`, `IssueWake`, `DisarmWake`, `RecordWatchOpened`, `RecordWatchClosed` → `MessageSent`, `MessagesDelivered`, `WakeIssued`, `WakeDisarmed`, `WakeRedeemed`, `WatchOpened`, `WatchClosed`; state `pending_messages`, `wake_outstanding`, `wake_unanswered`, `woken`, `watchers`.
- **Internal cohesion:** `wake.rs` reads only wake fields plus `live` and `closed`. VERIFIED.
- **Couplings (the specific ties):**
  1. `SendMessage` reads `closed`, `owner` (authority and primary-ness), `engine` and `driven` (`takes`), and `watchers` (`wakeable`).
  2. **`SendMessage` writes the lifeline.** It emits `IncarnationOwed` when `open_incarnation` is none, so it reads `open_incarnation` and `incarnation` and moves the lifeline counter. This is the one hard tie: "a message to an idle session starts a run" is decided atomically with the message. VERIFIED (`daemon::message_sent`).
  3. `IssueWake` reads `closed`.
- **Entity hint:** the mailbox is split across aggregates. A **child's** messages are delivered as `runs::QueueTurn` and `TurnFed` on the run stream. The join is `pending_messages::Pending`, a projection that folds `MessageSent`, `MessagesDelivered`, `SessionClosed`, `SessionReopened` and the run's `TurnQueued`, `MessagesJoined`, `TurnFed`, `Turn*Recorded` and `RunEnded`. VERIFIED. INFERRED: a child's `SessionState.pending_messages` is never shrunk, because only the hook path sends `DeliverMessages`, so the field is meaningful only for primaries.
- **Shape:** a `mailbox` stream per session (recipient). The "owe an incarnation" side effect would become a policy `MessageSent → owe incarnation` (losing the atomic decision), or the mailbox would carry an "idle" bit given as evidence.

### S-F. Children / delegation (owner side) (medium)

- **Members:** `LaunchChild`, `EndChild`, `ForgetChild`, `RecordChildLaunchFailed` → `ChildAdmitted`, `ChildEnded`, `ChildForgotten`, `ChildLaunchFailed`, (legacy) `ChildLaunched`; state `children`.
- **Couplings:** `LaunchChild` reads `closed`, `open_incarnation`, `runtime`, `project_id` and `depth`. Membership is read only by these four. VERIFIED (`daemon::child_launched`, `holds`).
- **Entity hint:** each child is **a relationship with its own key**, (owner, child), and its own lifecycle (admitted → launched (child's mint) → ended | failed | forgotten). Its other half lives on the **child's** stream: `owner` in `SessionMinted`, `AgentLaunched` recorded on the child's stream before the child exists (`daemon_api::hand_off` doc). The owner's `children` list only counts toward the delegation limit and filters ends. VERIFIED.
- **Shape:** a `delegation` or `child-link` stream keyed (owner, child), or a child-hosting PM (the audit's proposal), with the owner keeping only an open-children counter for the limit.

### S-G. Own launch record (`RecordAgentLaunch` → `AgentLaunched`; `driven`, `grant`)

- **Evidence:** recorded without a liveness gate, before `SessionMinted` (`agent_launch` handler; `hand_off` doc). `driven` is read only by `deliveries::takes`. `grant` is never read in the domain. VERIFIED.
- **Entity hint:** this is the **launch spec** of a session, a different entity whose stream exists before the session does. It is clean to move out. `takes` would need `driven` passed in, or derived from `owner.is_some()` plus a launch projection.

### S-H. Engine binding / lineage (clean-ish)

- **Members:** `BindEngineSession`, `AdoptRotations` → `EngineSessionBound`, `SessionAdopted`; `native_id`, `transcript_path`, `engine_version`, `rotations`.
- **Coupling:** the lifeline reads `native_id` (Resume, Rehost and RequestRestart refuse `no-native-session`). VERIFIED. If split, "a native session is bound" must reach the lifeline as evidence or as a copied fact.

### S-I. Lifeline: incarnations, close, restart, re-host (the core; not separable from identity)

- **Members:** `MintSession` (first owed), `ResumeSession`, `RehostSession`, `RequestRestart`, `RecordIncarnationEnded`, `CloseSession`, `RecordEnd` → `SessionMinted`, `IncarnationOwed`, `IncarnationEnded`, `RestartOwed`, `SessionClosed`, `SessionReopened`, `EndRecorded`.
- **This is what every other cluster leans on** (`closed`, `open_incarnation`). VERIFIED.
- **Entity hint:** **the incarnation is a different entity** with its own key, (session, n), and the run stream is **already** that entity (`runs::run_root(session, incarnation)`). The session holds only "which n is open" and the re-host history. Ending an incarnation is decided twice: the run ends once (`RunEnded`), and the session then records `IncarnationEnded` for the open n (§2.8).

### S-J. Keep (`SetKept` → `KeptChanged`; `kept`)

- A one-field flag. Its only consumer is the `projects` removal decision, as **evidence** (`RemoveSession.evidence`, refusal `session-kept`). VERIFIED. It is trivially separable (it could live on the project's removal rules or on its own stream).

### S-K. Clear (`ClearChild` → `ClearRequested`, `RecordClearHanded` → `ClearHanded`)

- No state. It reads `closed` and `owner`. It is a PM progress record (request → handed) for the daemon's `Step::Clear`. VERIFIED. Belongs to the child-hosting PM.

**Fields no rule reads (record-only), by cluster:** S-A `context_epoch`; S-B `outbox`; S-D `title_failure`, `title_failure_inputs`; S-E `woken`; S-G `grant`; S-I `ended_at`, `closed_cause`, `closed_by`; identity `project_dir`, `output_dir`, `origin`, `started_at`. VERIFIED.

## 1.8 Cross-aggregate coupling (sessions)

| Decision | Needs facts owned by | How it gets them | Tag |
|---|---|---|---|
| `LaunchChild` trust | trust / projects | `TargetTrust{same_project, trusted}` **evidence in the command** (set by `daemon_api::hand_off`) | VERIFIED |
| `LaunchChild` delegation limit | child's own grant / config | `delegation_limit` evidence in the command; the owner's recorded `grant` is ignored | VERIFIED |
| Child launch pre-checks (credential, untrusted settings) | runs | `runs::pre_launch_refusal` run by `daemon_api::hand_off` before `RecordAgentLaunch`, outside any aggregate | VERIFIED |
| Child mint after admission | owner stream → child stream (+ name claim) | `session_policies::launch` (Step::Launch in the loop), compensated by `RecordChildLaunchFailed` | VERIFIED |
| Cascade close, child ended on owner, forget | owner ↔ child | `session_policies::cascade`, `child_ended`, `destroy`, run from the loop's `plan` over `daemon_board`. **`SessionClosed` carries neither the children nor the owner** (fields: cause, requester) | VERIFIED |
| Owner notice of child run end | child session, owner session | `session_policies::notice` reads `IncarnationEnded` (**no owner or harp on the event**: incarnation, cause, notice_parent) plus the board for the owner | VERIFIED |
| Incarnation end | runs | imperative `Facts::incarnation_ended`; the cause comes from the caller (in-memory `Daemon::end_cause` for hosted children) | VERIFIED |
| Re-host decision | runs (did the host die?) | `Step::Rehost` from `plan::rehosts`, branching on `IncarnationEnded.cause` | VERIFIED (audit), INFERRED detail |
| Session removal (`projects::RemoveSession`) | session `kept`, liveness, lock | `RemovalEvidence` in the command | VERIFIED |
| Library change owed | library trees | `RecordLibraryChanged` told by `OwedContexts`; the session decides on its own `context` | VERIFIED |
| Message → turn | runs | `pending_messages` projection, then `session_policies::deliver` → `runs::QueueTurn` | VERIFIED |

---

# PART 2: `runs` (`RunAggregate`, domain `runs`)

## 2.1 Stream identity

- **Root:** UUIDv5(namespace = the session's UUID, `incarnation.to_string()`). A non-UUID session text gets UUIDv5(OID, text) as its namespace. VERIFIED (`runs::run_root`). **One run per incarnation, not per turn** (lib doc).
- The enqueue refuses a command addressed to any other root (`decide_enqueue` → `not-its-stream`), so the key is enforced by the aggregate. VERIFIED.
- **correlation_id:** none (§1.1). Idempotency is by command keys (`send:<msg>`, `stop:<run>`, `notify:<run>:<text>`) and fact external ids (`fed:<run>:<turn>:<first>:<count>` = `runs::turn_fed_key`, `title-written:<run>`, `noticed:<run>`). VERIFIED.

## 2.2 State (`runs::RunState`)

| Concern | Fields | Decision-read? |
|---|---|---|
| **Enqueue / spec** | `session`, `incarnation`, `mode: Option<RunMode>`, `grant: Option<Grant>`, `distill: Option<DistillPurpose>`, `title: Option<TitlePurpose>` | `mode` (= "enqueued"); `distill` and `title` gate the purpose facts. **Record-only:** `session`, `incarnation`, `grant` |
| **Runner bring-up** | `runner_attached: bool`, `runner_started: Option<RunnerStartedRecorded>`, `launch_prepared: bool`, `bootstrap_digest`, `attach_digest: Option<Vec<u8>>` | `runner_started` (lapse cause), `launch_prepared` (once), both digests (once per kind). **Record-only:** `runner_attached` |
| **Turn gate** | `turns: Vec<OpenTurn{turn, message_ids, joined, delivery, interrupt_requested, interrupted_by}>`, `turn_in_flight: Option<u64>` (derived = first of `turns`), `answer: Option<String>` | `turns` (QueueTurn, TurnCut, resolved_turn, LeaseLapsed); `answer` gates the purpose facts |
| **Stop** | `stop_requested`, `stop_cause`, `stop_requester` | read by `decide_stop` and `turn_cut` (interrupted vs failed) |
| **End** | `ended: Option<EndCause>` | read everywhere (`live`) |
| **Lease** | `lease: Option<Lease{holder, ttl_seconds, expires}>` | `held_by` (release, lapse). `expires` is record-only |
| **Holder notice** | `told: Option<String>` | NotifyHolder dedup |
| **Model claims** | `summaries: u32`, `final_reported: Option<u64>` | **record-only** |
| **Purpose outcomes** | `distill_written`, `title_written`, `noticed: bool` | once-only gates |

VERIFIED (`runs::state`, `runs::aggregate`).

## 2.3 Commands and facts

Refusal codes are `RunRejection::code` (`runs/src/rejection.rs`).

| Command / fact | Checks / gate → refusals | Emits |
|---|---|---|
| **cmd** `EnqueueRun` (session, incarnation, mode, engine, drivable_engines, credential evidence, prompt_given, untrusted_settings, fatal_findings, fatal, grant, spec, session_runtime) | already enqueued → `already-enqueued`; root ≠ `run_root(session, inc)` → `not-its-stream`; then `launchable`: one-shot without prompt → `no-prompt`; engine not drivable → `unknown-engine`; credential: file-only → `file-only-credential`, required var unset → `no-credential`; untrusted settings → `untrusted-project-settings`; ≥2 failures or any fatal finding → `launch-refused` (`LaunchRefusals`) | `RunEnqueued` |
| **cmd** `QueueTurn` (message_ids, delivery, requester, prompt_ref, resume) | `no-run`, `ended`; idle → queue; in flight: steer → join; interrupt/urgent → cut (once) + queue; wake → `turn-in-flight` | `MessagesJoined` or `[InterruptRequested] + TurnQueued` |
| **cmd** `RequestStop` (reason, requester, cause) | `no-run`; → none if ended or already asked | `StopRequested` |
| **cmd** `NotifyHolder` (text) | `no-run`, `ended`; → none if the same text | `HolderNotified` |
| fact `RecordRunnerAttached` | live | `RunnerAttachedRecorded` |
| fact `RecordRunCredential` (kind, digest) | live, none of that kind yet, 32-byte digest | `RunCredentialIssued` |
| fact `RecordLaunchPrepared` | live, once | `LaunchPrepared` |
| fact `RecordRunnerStarted` (runtime, workspace, pid) | live | `RunnerStartedRecorded` |
| fact `RecordTurnStarted` | live (turn resolved by message id) | `TurnStartedRecorded` |
| fact `RecordTurnFed` | enqueued (even if ended) | `TurnFed` |
| fact `RecordTurnCompleted` | live | `TurnCompletedRecorded` |
| fact `RecordTurnFailed` | live | `TurnFailedRecorded` |
| fact `RecordTurnCut` | live; interrupt asked on that turn, or stop asked → `TurnInterrupted`; else `TurnFailedRecorded{EngineError}` | one of the two |
| fact `RecordRunExited` (code, diagnosis) | live | `[LeaseReleased] + RunEnded{RunnerExit}` |
| fact `RecordLaunchFailed` | live | `RunEnded{LaunchFailed}` |
| fact `RecordRunnerLost` | live | `RunEnded{RunnerLoss}` |
| fact `RecordLaunchOrphaned` | live | `RunEnded{LaunchOrphaned}` |
| fact `RecordLeaseTaken` (holder, ttl) | live, ttl > 0, holder set | `LeaseTaken` |
| fact `RecordLeaseReleased` (holder) | held by holder on a live run | `LeaseReleased` |
| fact `RecordLeaseLapsed` (holder) | held by holder, not `daemon:*` | `TurnFailedRecorded{RunnerLost}` × open turns + `RunEnded{RunnerLoss or LaunchOrphaned, "lease expired"}` |
| fact `RecordSummaryReported` / `RecordFinalReported` | enqueued | `SummaryReportedRecorded` / `FinalReportedRecorded` |
| fact `RecordDistillWritten` | `distill` purpose, an answer, once | `DistillWritten` |
| fact `RecordTitleWritten` | `title` purpose, an answer, once | `TitleWritten` |
| fact `RecordRunNoticed` | enqueued, once | `RunNoticed` |
| fact `scheduler::RecordAlarmReached` | always → none (vestigial: leases no longer arm alarms) | none |

VERIFIED (`runs::aggregate` handlers, `decide_enqueue`, `launchable`, `credential`, `decide_turn`, `decide_stop`, `end`).

## 2.4 Events

| Event | Payload | Apply touches |
|---|---|---|
| `RunEnqueued` | session, incarnation, mode, grant, spec (`LaunchSpec`: ~25 fields incl. sealed env, surfaces, `distill`, `title`) | session, incarnation, mode, grant, distill, title |
| `RunCredentialIssued` | kind, digest | bootstrap_digest / attach_digest |
| `RunnerAttachedRecorded` | runner_id, protocol | runner_attached |
| `LaunchPrepared` | launch bytes, env | launch_prepared |
| `RunnerStartedRecorded` | runtime, workspace, pid | runner_started |
| `TurnQueued` | prompt_ref, resume, message_ids, delivery | turns += (turn = page sequence) |
| `InterruptRequested` | turn, message_ids, requester | that turn's interrupt flags |
| `MessagesJoined` | turn, message_ids | that turn's `joined` |
| `TurnStartedRecorded`, `TurnFed` | turn, message_ids | none |
| `TurnCompletedRecorded` | turn, native_key, exit_code, message_ids, answer, notices | `answer`; frees the turn |
| `TurnFailedRecorded` | turn, class, detail, message_ids | frees the turn |
| `TurnInterrupted` | turn, message_ids, requester, cause, output | frees the turn |
| `StopRequested` | reason, requester, cause | stop_* |
| `SummaryReportedRecorded` / `FinalReportedRecorded` | turn, ordinal/scope/text_ref | summaries++ / final_reported |
| `RunEnded` | cause, exit_code, detail, code, args, refusals, notices, exit_status | ended |
| `LeaseTaken` / `LeaseReleased` | holder, ttl / – | lease |
| `LeaseRenewed`, `LeaseGraced` (**legacy**) | ttl | none |
| `HolderNotified` | text | told |
| `DistillWritten` / `TitleWritten` / `RunNoticed` | end+notices / applied / notices | the matching once-flag |

VERIFIED (`runs::state::fold`).

## 2.5 Invariants actually protected

1. **One enqueue, on its own derived stream** (`already-enqueued`, `not-its-stream`).
2. **Pre-launch admissibility** of the evidence (`launchable`). This is pure validation of command data. The only state it reads is "enqueued?". It is not an invariant over history. `runs::pre_launch_refusal` exposes the same check for `daemon_api::hand_off` to run outside the aggregate. VERIFIED.
3. **Turn gate (S-b):** one turn in flight; steer joins; interrupt/urgent cuts the head once and queues; wake waits (`turn-in-flight`); nothing after the end. This is the run's strongest real invariant. VERIFIED (`decide_turn`).
4. **Ends exactly once**, with any lease released first on an orderly exit (`end`, `run_exited`).
5. **Cut classification:** a cut is "interrupted" only if the record says someone asked (interrupt or stop); otherwise it is an engine failure (`turn_cut`).
6. **Lease ownership:** release and lapse only by the current holder; daemon-held leases never lapse; a lapse fails the open turns and then ends the run (`lease_lapsed`).
7. **Once-only records:** each credential kind, launch prepared, distill/title written (only with a purpose and an answer), noticed, holder notice deduplicated by text.

Record-keeping only: `RecordRunnerAttached`, `RecordRunnerStarted`, `RecordTurnStarted`, `RecordTurnFed`, `RecordSummaryReported`, `RecordFinalReported`, plus the no-op `RecordAlarmReached`. VERIFIED.

**Not protected by the aggregate (VERIFIED absent from `decide_enqueue` and `decide_turn`):**

- that the session actually owes or has open that incarnation;
- that `QueueTurn.message_ids` are messages pending for the session;
- that the session is not closed.

All three are the caller's job (the loop's `plan` and the projections).

## 2.6 Who sends to it

| Command / fact | Senders (VERIFIED by grep) |
|---|---|
| `EnqueueRun` | `runs_application::enqueue::Enqueuer::enqueue`, called by `run_application::one_shot` (one-shot, interactive, titler) and `daemon_application::daemon` (Step::Start for children); pre-checked via `runs::pre_launch_refusal` in `daemon_api::hand_off`; also built in `daemon_api::library_reads` |
| `QueueTurn` | `session_policies::deliver` (Step::Deliver in the `Daemon` round) |
| `RequestStop` | `run_control::client` (`session stop`); `daemon_application::daemon` (`ask_stop`, `end_all`); `ctxloom_daemon::run_record` (frontend stop); `daemon_api::actions`; allowlisted in `runs_application::user_gate` |
| `NotifyHolder` | `daemon_application::lease` |
| runner lifecycle facts (`RecordRunnerAttached`, `RecordRunnerStarted`, `RecordTurn*`, `RecordRunExited`, `RecordSummaryReported`, `RecordFinalReported`) | the runner via `runner_core::record` and `runs_application::facts` (inbound fact port); `run_launcher::launcher`; `ctxloom_compose::frontend` (terminal); `run_application::one_shot` |
| `RecordRunCredential` | `runs_application::facts` (`run_gate` bootstrap exchange) |
| `RecordLaunchFailed`, `RecordRunnerLost`, `RecordLaunchOrphaned` | `runs_application::facts`; `runs_application::user_gate` (`RecordLaunchFailed`) |
| `RecordLeaseTaken` / `Released` / `Lapsed` | `runs_application::user_gate` (frontend takes/releases); `runs_application::facts::Facts::lease` used by `daemon_application::lease` (daemon take, lapse) |
| `RecordTurnFed` | `runs_application::facts::Facts::turn_fed` (Step::Feed); `runner_core::record` |
| `RecordLaunchPrepared` | `ctxloom_daemon::hosted_terminals` |
| `RecordDistillWritten` | `daemon_api::distill` |
| `RecordTitleWritten` | `session_policies::title_written` (with `SuggestTitle` on the session) |
| `RecordRunNoticed` | `ctxloom_daemon::run_record` |
| `RecordAlarmReached` | `scheduler_loop` via `runs::DeliverToRuns` (**vestigial**: the handler records nothing) |

## 2.7 SEAMS inside `runs`

### R-A. Model claims (cleanest)

- **Members:** `RecordSummaryReported`, `RecordFinalReported`; `summaries`, `final_reported`.
- **Evidence:** gated on `enqueued` only; no rule reads either field. VERIFIED.
- **Note:** pure log. It could be a projection of runner output.

### R-B. Purpose outcomes: distill and titler (clean, and a different entity)

- **Members:** `RecordDistillWritten` → `DistillWritten`; `RecordTitleWritten` → `TitleWritten`; `RecordRunNoticed` → `RunNoticed`; fields `distill`, `title`, `distill_written`, `title_written`, `noticed`.
- **Coupling:** reads `answer` (from the turn gate) and the purpose (from `RunEnqueued.spec`).
- **Entity hint:** the purpose is keyed by something other than the run. A distill already has its own aggregate `distill_runs` (domain `distill-run`, one stream per request id, holding `DistillHanded`). So the distill lifecycle is **already split across two aggregates** (distill-run: handed; run: written). A titler is keyed (session, retitle, attempt) (§1.7 S-D). VERIFIED (`distill_runs` lib doc; `runs::TitlePurpose`).

### R-C. Holder notice (clean)

- **Members:** `NotifyHolder` → `HolderNotified`; `told`. Reads `told` plus liveness. VERIFIED.

### R-D. Runner bring-up and credentials (clean)

- **Members:** `RecordRunnerAttached`, `RecordRunCredential`, `RecordLaunchPrepared`, `RecordRunnerStarted`; fields `runner_attached`, `bootstrap_digest`, `attach_digest`, `launch_prepared`, `runner_started`.
- **Coupling:** liveness, plus `runner_started`, which the lease lapse reads to choose `RunnerLoss` vs `LaunchOrphaned`. The attach digest is the runner gate's admission key (`runs_application::run_gate`). VERIFIED.

### R-E. Lease (medium)

- **Members:** `RecordLeaseTaken`, `Released`, `Lapsed`; `lease`; legacy `LeaseRenewed`/`Graced`; `DeliverToRuns` (vestigial).
- **Couplings:** a lapse **ends the run** and **fails the open turns** atomically, and reads `runner_started`. The orderly exit (`RecordRunExited`) releases the lease atomically. VERIFIED. Splitting it would turn a lapse into a policy "LeaseLapsed → RecordRunnerLost" (which already exists as a fact).

### R-F. Turn gate + stop (core)

- **Members:** `QueueTurn`, `RequestStop`, `RecordTurnStarted`, `Fed`, `Completed`, `Failed`, `Cut`; `turns`, `turn_in_flight`, `answer`, `stop_*`.
- **Coupling:** reads `ended`. `RecordTurnCut` reads `stop_*`. Lease lapse writes turn failures. VERIFIED.
- **Entity hint:** each turn has its own key (the `TurnQueued` page sequence, or its first message id). Turns are short-lived children of the run, not a separate stream. Their **inputs are the session's messages** (§1.7 S-E).

### R-G. Enqueue + end (the run's identity)

- **Members:** `EnqueueRun`, the four `Record*` end facts, `RunEnded`, `ended`, `mode`, `session`, `incarnation`, `grant`.
- **Note:** `EnqueueRun` carries the whole `LaunchSpec` (sealed env, surfaces, MCP specs, skills with file contents), so the run stream is also the **launch-spec store**. That is the run-side twin of S-G (`AgentLaunched`). VERIFIED (`runs.proto` `LaunchSpec`).

## 2.8 Cross-aggregate coupling (runs)

| Decision | Needs | How | Tag |
|---|---|---|---|
| Enqueue admissibility | engines, credentials, settings trust, library findings | evidence in `EnqueueRun` | VERIFIED |
| A run exists only for an owed incarnation | sessions lifeline | **not enforced**: the caller (Step::Start / one_shot) chooses the incarnation | VERIFIED (absent) |
| Turn contents | session mailbox | `pending_messages` projection → `session_policies::deliver` | VERIFIED |
| Session incarnation end on run end | runs → sessions | imperative `Facts::incarnation_ended`, cause from the caller | VERIFIED |
| Interrupt/stop cause on the run vs end cause on the session | both | the run records `StopRequested{cause}`, yet the session's `IncarnationEnded.cause` comes from `Daemon::end_cause` (in memory). The run already holds a recorded cause the end could read | VERIFIED (both exist); INFERRED that it could be used |
| Titler written / title suggested | runs + sessions | two writes from `session_policies::title_written`, not atomic, each keyed | VERIFIED |
| Owner notices of turn ends | runs + sessions + owner | `plan::notices` reads the board; turn events carry **no owner or harp** (`TurnCompletedRecorded`, `TurnFailedRecorded` and `RunEnqueued` hold only session id and incarnation) | VERIFIED |

---

# PART 3: Prior audit claims, confirmed or refuted

The audit read db04ebe83. Claims about sessions and runs:

| Claim (audit section) | Verdict |
|---|---|
| `sessions::ArmsTitleRetry` is a true `#[policy]` in `sessions/src/retry.rs`, targeting the scheduler; `DeliverToSessions` and `DeliverToRuns` are `scheduler::delivery!` (§1 table) | **CONFIRMED** (`retry.rs`, `lease.rs`). Addition: `DeliverToRuns` delivers to a handler that records nothing (`RunAggregate::alarm_reached`), so it is **vestigial** |
| The titler's lifecycle (owed → handed → answered → written / failed → retry) is recorded across the session and run streams (§2.3, table #5) | **CONFIRMED**, and refined: it spans **three** streams (target session, titler run, titler's own internal session) plus the scheduler |
| `OwedContexts` routes, and the session decides what a library change owes it (§2.11) | **CONFIRMED** (`context::owed_by`) |
| `wake_outstanding` and `woken` are recorded on the session (§2.16) | **CONFIRMED**. `woken` is record-only in the domain |
| "if `SessionClosed` carries the children" / "the child knows its owner; a policy needs it on the event" (§4 table) | **CONFIRMED as stated**: `SessionClosed{cause, requester}` carries neither children nor owner; `IncarnationEnded{incarnation, cause, notice_parent}` carries no owner or harp |
| "Whether turn and incarnation events carry the owner ref and harp ... not checked" (open item) | **ANSWERED: they do not** (`runs.proto` `TurnCompletedRecorded`, `TurnFailedRecorded`, `RunEnded`, `RunEnqueued`; `sessions.proto` `IncarnationEnded`) |
| `IncarnationEnded.cause` is chosen from in-memory sets by `Daemon::end_cause` (§2.5) | **CONFIRMED** (`daemon_application::daemon` `end_cause`: `closing`, `stopping`, `restarting`, `drained`) |
| Launch policy doc: "the owner's `ChildLaunched` gives the child's name claim and mint" (`session_policies` lib doc, cited by audit §2.2) | **STALE DOC**: today `LaunchChild` emits `ChildAdmitted`, the launch is `AgentLaunched` on the child, and `ChildLaunched` is legacy (no emitter); `session_policies::launch` takes `Admission` + `AgentLaunch` |
| Aggregates "not audited further" (§1 table) | gap filled by this file |

---

# PART 4: Building blocks for alternative breakdowns (INFERRED, from the seams)

1. **Extract-only, no behaviour change.** Move `projects` and `project-names` to their own crate. Move capture (S-A) and outbox (S-B) to a `session-transcript` domain at the same root. This removes about 25 handlers and about 1k prod lines from `SessionAggregate`, and most of the stream volume. The cost is the `live` gate: either accept facts for unknown sessions (they are facts) or pass liveness as a `Cover` check.
2. **Entity split along keys that already exist:**
   - `session` (identity, lifeline, close, binding);
   - `mailbox` (S-E, recipient-keyed);
   - `title` (S-D, per session, with attempts);
   - `delegation` (S-F, keyed (owner, child));
   - `launch-spec` (S-G + `RunEnqueued.spec`, keyed per session or per run);
   - `context` (S-C, per session or per incarnation).

   Hard edge: `SendMessage`'s atomic "owe an incarnation" and `LaunchChild`'s reads of `closed`/`open_incarnation` would become evidence or policies.
3. **Merge-direction alternative:** treat the run as the incarnation entity it already is. Move `open_incarnation`, restart and re-host into a lifeline keyed (session, n) and let the session keep only "current n". `RunEnded` → session end then becomes a policy instead of imperative calls.
4. **Runs:**
   - split the purposes (R-B) into `distill` and `titler` aggregates (distill is half there);
   - move model claims (R-A) to a projection;
   - keep turn gate + stop + lease + end together (R-E/R-F/R-G are atomically coupled by lapse and exit).
