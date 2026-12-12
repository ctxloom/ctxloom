# Workflow traces, hop by hop (side workflows): origin/main 495e59a93

Source: the scratchpad snapshot `src/` only. The angzarr kernel semantics come from the pinned rev 82f01b8 (`~/.cargo/git/checkouts/angzarr-*/82f01b8/crates/angzarr-embedded`). Citations are crate + symbol. Tags: **V** = VERIFIED (read in code), **I** = INFERRED (from docs, names, or partial reading).

## 0. Shared machinery, so each trace can cite it

- **The daemon round.** `ctxloom-daemon::serve` loop → `daemon-application::Daemon::tick`.
  - Triggers: every commit through this process's store (`store().next_commit()`), `shared.wake`, or the `pace.poll` timeout. **V**
  - Order inside `tick`: `hear`, `watch_leases`, `end_the_adopted`, `board.step_if_changed`, `pending.step_if_changed`, `follow_up_lapsed`, `step_the_other_models`, `owed.step_if_changed`, `restart_the_due`, `write_distills`, `write_titles`, the drain steps, then `take_the_plan`. **V**
  - The commands a round sends commit, which wakes the next round. So the loop re-triggers itself until a round sends nothing. **V**
- **Kernel policies.** `angzarr-embedded::policy` runs them in the same kernel call as the commit of their source event.
  - The ids of their outputs are `ids::policy_command_id(trigger, Policy::NAME, index)`, so a re-run deduplicates. **V**
  - After a crash, `Kernel::resume` runs the steps still owed, by each policy's recorded position. The daemon's core resumes at start (`ctxloom-daemon::core_link::CoreStores::at_start`, `Resume::AtStart`). A CLI command's core registers no policy and never resumes. **V**
- **Inline projectors.** Registered in `core_link::Projectors::register`: board, pending, index, trusts, approvals, timelines, `due`, launches, checkouts.
  - **`OwedContexts` is not among them.** It is only a daemon-loop `CatchUp`. **V**
  - Each `Held` fold is shared between the kernel's inline dispatch and the daemon's own `CatchUp::step_if_changed`, which picks up other processes' commits. **V**
- **"Keyed".** `sessions::keyed_book` (a command) and `sessions::fact_book` (a fact) derive the command id from a text key (`sessions::command_id`). A resend answers DUPLICATE. **V**
- **In-memory decision state of `Daemon` that later hops depend on:**
  - `done`: the keys of steps taken this process;
  - `refused`;
  - `complained`;
  - `hosted[run].held`: messages a runner holds;
  - `fold.pending` inside `OwedContexts`;
  - the per-round local `behind`.

  All marked [MEM] below. **V**

---

## 1. Session titling, with retry

**External trigger:** a live primary or agent session records its first prompt. The hook records `sessions::RecordPromptSubmitted` → `PromptSubmitted`.

| # | Actor (crate::symbol), kind | Trigger | Reads | Decides | Emits (key) | Crash right after |
|---|---|---|---|---|---|---|
| 1 | `daemon-board::Boards` (`SessionFold::fold`), inline projector | kernel push on the commit | the `PromptSubmitted` page | keeps `first_prompt` (the first non-empty one) | nothing | nothing lost: a fresh process rebuilds the fold from 0 (Held). **V** |
| 2 | `Daemon::tick` → `take_the_plan` → `Daemon::plan` → `session-policies::plan::titles` → `daemon-board::Board::titles_owed(now)`, **daemon loop step (PM-shaped poll)** | the round (any commit, or the poll) | board: every run's `TitlePurpose` (the "asked" set), every session's `wants_title`, `failures_for`, `title_handed`, `retry_gate(now)`, where `now` = `Daemon.dated` (wall clock) | a session is owed attempt `failures+1` when it is untitled or retitled, live, has a prompt, is not asked or handed, and the backoff has passed (retryable) or the inputs changed (needs-change) | `Step::Title`, key `title-run:<session>:<retitle>:<attempt>` (`session_policies::title_run_key`). Filtered by [MEM] `done ∪ refused` | nothing recorded yet. **V** |
| 3 | `Daemon::host_title`, daemon loop step | the plan step | `Daemon::child_inputs` (the session's recorded launch hand-off), then `TitleHosting::host_request` → `ctxloom-daemon::serve::TitleHostings` → `daemon-api::Api::title_request` (index, trust, library config `infrastructure_agent(Titling)`) | Skip (no titler configured), Host, or Declined. If the needs-change inputs are unchanged → `Taken::Again`: not put in `done`, so it is re-planned and its config re-read **every round** | on Declined: `RecordTitleFailed`, key `title-failed:<s>:<retitle>:<attempt>` (`session_policies::title_failed`) | **V** |
| 4 | `Daemon::hand_title`: **the rule-6 gate** | Host | — | — | fact `sessions::RecordOneShotHanded`, key `title-run:<s>:<retitle>:<attempt>` (`sessions::title_run_key`) → `OneShotHanded`. Token: `Recorded::answered(Gate::OneShotHanded, …)`, so a DUPLICATE launches nothing | a crash here, before the launch, leaves a handed attempt with no run. Compensated at the next start by `Daemon::start_up` → `record_unrun_titles` → `Board::titles_handed_unrun` → `RecordTitleFailed` (`TITLE_LAUNCH_LOST`, retryable). **V** |
| 5 | `daemon-application::OneShots::start`, **runner thread** (fire and forget) | `Ok(Some(token))` | the `HostRequest` (its `titling: TitlePurpose`) | — | spawns a thread: `ctxloom-daemon::hosted_oneshots` → `Runs::one_shot` → `run-launcher::Launcher::step` (`EnqueueRun` carrying the purpose, then the runner facts). The token is dropped (`let _ = handed`) | between handed and enqueued, the request lives only in the thread [MEM]. Same compensation as hop 4. **V** (thread chain **I**, from the audit and module docs) |
| 6 | the titler run's runner (`runner-core` / `run-launcher` `RunnerFact::TurnCompleted`), runner | the engine answers | the engine output | — | `RecordTurnCompleted` → run `TurnCompletedRecorded` (sets `RunState.answer`) | a lost runner ends the run `RunnerLoss`/`LaunchOrphaned` with no answer → hop 9. **V** (fact) / **I** (the runner path) |
| 7 | `Daemon::write_titles` → `Board::titles_due`, **daemon loop step, every round** | the round | board: runs with a title purpose, an answer and `!title_written`. **O(all runs)** | `session_policies::title_written`: a usable answer → suggest | (a) command `SuggestTitle`, key `generated-title:<run>` → the session aggregate's `title_suggested` (an earlier rename wins) → `TitleSet`. (b) fact `RecordTitleWritten{applied}`, key `title-written:<run>` → run `TitleWritten`. If (a) was not delivered, (b) is skipped and the run stays due | a crash between (a) and (b): the run is still due, so (a) is resent → DUPLICATE, then (b). **V** |
| 8 | failure path: `Daemon::record_lost_titles` (every round) → `Board::titles_lost` | the round | runs with a title purpose that ended with no answer (`lost()`: Stopped, RunnerLoss, Drained, DrainInterrupted, LaunchOrphaned), where `owed_a_failure` holds | it is a retryable failure | `RecordTitleFailed` (`TITLE_RUN_LOST`), key `title-failed:…` → session `TitleFailed` (the aggregate refuses any attempt but failures+1) | idempotent by key. **V** |
| 9 | `sessions::ArmsTitleRetry` (`#[policy] sessions-arm-title-retry`), **kernel policy** | push: `TitleFailed` | the event, `ctx.recorded_at()` | only a retryable failure under the cap (`title_backoff_seconds`: 60 s, 600 s, 3600 s; 3 attempts) | command `scheduler::ArmAlarm{alarm_id: title-retry:<session>:<attempt>, at: failed_at+backoff}` on `scheduler::stream_for(target)`. Id: `policy_command_id(trigger, NAME, 0)` | resumed at start. **V** |
| 10–12 | the scheduler hops of §6, with `DeliverToSessions` (`scheduler::delivery!`) delivering `RecordAlarmReached` to the session | — | — | — | — | see §6 |
| 13 | `SessionAggregate::alarm_reached` → `sessions::title_retry_due`, aggregate | `RecordAlarmReached` (fact) | its own state: `title_failed_at`, `title_failures`, kind, live | it is our alarm, at our instant, still retryable | `TitleRetryDue{attempt}`. **`sessions::apply` folds it to nothing, and no read model or daemon code reads it**: it is purely a doorbell, whose commit wakes `Daemon::tick` | **V** |
| 14 | back to hop 2 | the commit from hop 13 | `retry_gate` compares **the daemon's wall clock** with `title_retry_at` | the backoff passed → the attempt is owed | — | **V** |

**Crash points (titling)**
- Between hops 4 and 5: compensated only at start (`record_unrun_titles`). A live daemon cannot tell this case from a launch in flight. **V**
- [MEM] `done` holds `title-run:…`. A restart re-plans, and the board's `title_handed` / "asked" sets suppress the attempt. Correct across a restart. **V**
- The retry's real gate is the board's `retry_gate` on the wall clock, not the alarm. The alarm only shortens the latency. Without it, the next `pace.poll` round would retry anyway. So the scheduler path is redundant with the poll. **V** (`TitleRetryDue` has no consumer)
- Needs-change failures: hop 3 re-reads the library config for each one, every round (`Taken::Again` never enters `done`). **V** in code; the cost is **I**.

---

## 2. Distilling a run

**External trigger:** RPC `DistillFragment` / `DistillCommand`, from `fragment|command distill`.

| # | Actor, kind | Trigger | Reads | Decides | Emits (key) | Crash right after |
|---|---|---|---|---|---|---|
| 1 | `daemon-api::Api::distill_fragment` / `distill_command` → `Api::distill`, **RPC handler** | RPC | library preview (`library_write` with `validate_only`, `item_distill_ask`, an `item_distilled` probe), giving the etag | fresh or `no_distill` → answer at once, no run | — | nothing. **V** |
| 2 | `Api::hand_distill`: **the rule-6 gate** | Model ask | — | — | fact `distill_runs::RecordDistillHanded`, key `distill-run:<request_id>` on stream `distill_run_root(request_id)` → `DistillHanded` (once). `Recorded::answered(Gate::OneShotHanded)`; a DUPLICATE → answered "done" with no run | handed with no run: **no compensation**. Nothing like `record_unrun_titles` exists for distills; a client retry with the same request id gets DUPLICATE and no run. **V** (no compensator found by grep) |
| 3 | `OneShots::create_handed` → `OneShots::hosted`, runner thread; the RPC thread **parks until the run is placed** | token | `HostRequest` with `distill: DistillPurpose{reference, kind, digest, etag, cwd}` | — | `EnqueueRun` (the purpose in the spec) and runner facts; the RPC answers with the run name | between hop 2 and enqueue: in-thread only [MEM]. **V** |
| 4 | the runner records `RecordTurnCompleted` → `RunState.answer` | engine | — | — | — | the run ends with no answer → never due; the distill is lost, and the watcher sees the run's end (`failed_end`). **I** |
| 5 | `Daemon::write_distills` → `daemon-board::Board::distills_due`, **daemon loop step, every round** | the round | board: runs with `distill` set, an `answer`, `!distill_written`. **O(all runs)** | — | `Distilling::write(due)` → `ctxloom-daemon::serve::DistillWrites` → `daemon_api::Calls::write_distilled` | **V** |
| 6 | `Api::write_distilled`, an RPC-layer handler called from the loop | — | the purpose; a library re-plan (`item_distilled` re-checks the digest and the etag) | write, or refuse (`PlanStale`, source moved, too short) | the library write under request id `keyed_request_id("distill:<run>")`; then `Api::record_outcome` → fact `runs::RecordDistillWritten{end, notices}`, key `distill:<run>` → run `DistillWritten` (only if still due) | crash between the library write and `RecordDistillWritten`: the run is still due, so the write is retried under the same request id (DUPLICATE claimed by the module doc). **V** (keys) / **I** (that the library write is answered DUPLICATE rather than `PlanStale`) |
| 7 | `daemon-api::run_log` `WatchRun` | read | `DistillWritten` | — | the client's end | **V** (module doc) |

**Crash points (distill)**
- Hop 2→3 has no compensation; the audit is silent on this gap. **V**
- Each round retries a write whose `RecordDistillWritten` failed. `complained` says it once [MEM].

---

## 3. Owed contexts: computed by `OwedContexts`, delivered by the hook RPC

**External trigger:** a library tree changes and is *observed*. The trees are observed only on need: a hook's `RedeliverContext` / `DeliverHookContext` (`Api::session_trees` → `observe_trees_trusting`, 300 s trust), or a library read, preview or write. Those record `library_tree` `TreeObserved` / `StepApplied`.

| # | Actor, kind | Trigger | Reads | Decides | Emits (key) | Crash right after |
|---|---|---|---|---|---|---|
| 1 | `daemon-api::reactions::Api::session_trees`, **RPC handler** inside the hook call | hook RPC | the tree scan | — | library `TreeObserved` (library aggregate) | **I** (the library aggregate was not read) |
| 2 | `daemon-application::owed::OwedContexts` (`impl ProjectorHandler`, `NAME="owed-contexts"`), **a PM registered as a projector, stepped only by the daemon loop** (`Daemon::tick` → `owed.step_if_changed`); not kernel-inline | the round | its own `Fold` [MEM]: tree paths by (sequence, instant); sessions via `sessions::apply`; project harps; per-stream `next`; `pending` | `Fold::library`: for each change × live session with a loadout drawing on the tree (`SessionTrees::trees`), where `context.owes(...)` and `sessions::touched` is non-empty. `Fold::session`, on `LoadoutRecorded`: `at_load` tells every change past the covered position | `OwedContexts::tell` → fact `sessions::RecordLibraryChanged`, key `owed:<session>:<tree>@<sequence>` (`sessions::owed_key`), via `edge.handle` **from inside `dispatch`**. A failure fails the book, and `fold.pending` [MEM] is retried first next time | the fold is lost. The `CatchUp::new` held positions replay library + sessions + projects from 0 at the next start, and the changes still uncovered are re-told → DUPLICATE. **V** |
| 3 | `SessionAggregate::library_changed` → `sessions::context::owed_by`, aggregate | fact | its own `context` (loadout bundles, covered positions, `loaded_at`) | re-judges owes + touched | `ContextOwed{tree, sequence, bundles, paths}`. The aggregate's own state ignores it (`sessions::apply` → `{}`) | **V** |
| 4 | `session-index` (inline projector) | push | `ContextOwed` | — | `SessionRecord.context.owed` | **I** (from the `owed.rs` doc and its use in `collect`) |
| 5 | the hook process: `ctxloom-compose::hook_messages::DaemonHookContexts` → `daemon-api-client::Caller::hook_context` → RPC `DeliverHookContext` (`setup-application::hooks_wake`: `turn_start` = UserPromptSubmit, `post_tool` = PostToolUse) | **the engine's next hook**, at least one hook after the observing one | — | — | RPC | **V** |
| 6 | `daemon-api::hook_context::Api::deliver_hook_context` → `Api::redeliver_context` → `Api::collect`, **RPC handler** | RPC | index record (loadout, `context.owed`); `owed_positions()` read **before** reassembly | the budget (`budget_of`), `feed.carries_context(carried_by)` | `reassembled` (assemble_context), `run_launcher::redelivered_context` / `redelivered_within` | **V** |
| 7 | `Api::redelivered`: **the rule-6 gate** | — | — | — | fact `sessions::RecordContextRedelivered{covered, sha256, size,…}`, key `reinject:<session>:<uuidv5(positions_text)>` (`sessions::redelivery_key`) → `ContextRedelivered` (covers the positions, so the index drops the owed entries). `Recorded::answered(Gate::ContextRedelivered)` | **the record is made before the hand-off.** A daemon or hook that dies here, or a hook that times out before printing, loses the context for good (the positions are marked covered) | **V** |
| 8 | `run_ports::Engine::feed()` → `AgentFeed::hand_context(token, hook, text)` (`engine-claude::drive::Claude` returns the text) | token | — | — | the RPC answer → the hook's stdout → the engine puts it in the LLM context | lost if the hook does not print. **V** (port) / **I** (the stdout path) |

**Crash points (owed)**
- [MEM] `OwedContexts.fold` and `fold.pending`, rebuilt by a full replay of three domains at start. **V**
- Record-before-hand (hop 7) is at-most-once: the opposite of the turn feed's at-least-once. **V**
- Doc drift: `redeliver_context`'s doc says "the loop's next round awaited", while its code comment says "No round is awaited". The code is right. **V**

---

## 4. A message from one session to another, into the target's LLM

**Origin:** the MCP tool `message_send` (`mcp-server::tools`) → `daemon-api-client::Caller::message`. The message id is minted once and reused on a retry. If the daemon cannot be reached, it is **queued in the session's on-disk hold** (`Caller::queue`, `HeldBody::Request`) for a later flush. That flush path was not traced. Then RPC `SendMessage` → `daemon-api::actions::Api::send_message`. **V**

| # | Actor, kind | Trigger | Reads | Decides | Emits (key) | Crash right after |
|---|---|---|---|---|---|---|
| 1 | `Api::send_message`, RPC handler | RPC | nothing of the target | — | command `sessions::SendMessage{message_id, delivery, requester,…}`, key `<message_id>` (`command_session`) | the client retries with the same id → DUPLICATE. **V** |
| 2 | `SessionAggregate::send_message` → `sessions::daemon::message_sent`, aggregate | command | its own state | not a wake → only its owner may send (`owner_may`). A primary with no open watch → `NotWakeable` (unless `record_unwakeable`). The delivery must be in `takes(held)`: **a primary takes only Wake, and only while watched**; a driven child takes its engine's deliveries | `MessageSent`, plus `IncarnationOwed{reason:"wake"}` when no run is open | **V** |
| 3 | `pending-messages::PendingMessages`, inline projector | push | `MessageSent` | — | pending until a `TurnQueued`/`MessagesJoined` (child) or a `MessagesDelivered` (primary) names it | Held; rebuilt from 0 at start. **V** |

### 4a. The target is a hosted child (it has an owner): steer, urgent, interrupt, wake

| # | Actor, kind | Trigger | Reads | Decides | Emits (key) | Crash right after |
|---|---|---|---|---|---|---|
| 4 | `Daemon::plan` → `session_policies::plan::runs` → `unheld` → `deliver`, **daemon loop step (PM poll)** | the round | board (run gate: `in_flight` = `!run.state.turns.is_empty()`), the pending messages copied out (`Pending::owed`), `told` (`awaited_notices` ∩ `has_sent`) | **the hold:** a Wake from a child to its own owner is held while that child's turn is in flight, or until the child's last-turn notice is recorded. Idle → every pending message rides one turn (the trigger is the first). In flight → only the first non-Wake. A restart that is owed and idle → parked | `Step::Deliver{queue: QueueTurn}`. Command key `send:<trigger message_id>`; step key `<run>/send:<id>` [MEM `done`] | **V** |
| 5 | `Daemon::deliver` (`daemon-application::feed`), loop step | the step | `hosted` [MEM] | — | `runs::QueueTurn` → `RunAggregate::queue_turn` / `decide_turn`: **steer** → `MessagesJoined{turn: head}`; **urgent / interrupt** with a turn in flight → `InterruptRequested` + `TurnQueued`; **wake** while in flight → refused `TurnInFlight` | after commit, before the feed: the turn sits in the pending-messages **buffer** (`Pending::unfed_runs`); a later round's `Step::Feed` feeds it with `Recorded::pending()` (at least once). **V** |
| 6 | `feed::hand` → `ChildControl`/`AgentFeed::send(token, Queueing{cause: run/turn}, ChildMessage, child_delivery(..))`, **runner (in-process engine control)**, or `daemon-application::runner_child::RunnerChild::send` → `Down::Feed` to an attached runner | the token is `Recorded::answered(Gate::TurnQueued, Applied)` only on a first recording (a DUPLICATE feeds nothing; the buffer does); a `Failure::Projection` that committed → its page is extracted | — | the first message has the turn's delivery, the rest are steers | the engine input. **RunnerChild answers `Queued::Held`** → `hosted.held` [MEM], with no fed record; the runner records it fed | between the feed and `RecordTurnFed`: fed once more after a restart (rule 6's accepted "at most once more"). **V** |
| 7 | `Daemon::hand_entry` | written ids | — | — | `runs_application::turn_fed_book` → `TurnFed`, key `fed:<run>:<turn>:<first id>:<count>` (`runs::turn_fed_key`); [MEM] `done.insert(fed_key)` keeps it from being refed in this process until the fold lands | **V** |
| 8 | the engine's turn, then `RecordTurnStarted` / `Completed` / `InterruptRequested` handling in the engine adapter | engine | — | urgent vs interrupt semantics live in the engine adapter | — | **I** |
| 9 | the notice back to the owner: `plan::notices` → `turn_notice`: `SendMessage` Wake, key `notice:<child>:<incarnation>:<turn>`, `record_unwakeable`. After a restart it is filtered by `Daemon::without_what_is_sent` (`Pending::has_sent`) | the round | board `ended_turns` for **every child × incarnation × turn ever** | — | — | DUPLICATE-safe. **V** |

### 4b. The target is a primary (a terminal TUI): wake only

| # | Actor, kind | Trigger | Reads | Decides | Emits (key) | Crash right after |
|---|---|---|---|---|---|---|
| 4' | `daemon-api::watch::SessionTail::next_change` (`WatchSession` stream), **RPC stream** | push on the `pending` / `board` positions (`changed`) | `watch::released` = `session_policies::unheld` over `awaited_notices`, `has_sent`, `Pending::pending`; `daemon_application::signal_of` | the same hold as 4a, for a primary owner | `SessionSignal{wakes, outstanding_wake, woken}` | stateless. **V** |
| 5' | `daemon-api-client::Waker::heard`, **a PM in the MCP server process** [MEM: `armed`, `woken_for`] | signal | the signal | a wake is due if some pending wake id is not yet woken for and none is outstanding. An outstanding wake that is not ours → `Disarm` (and **marks all current wakes woken-for**) | `WakeAct::Wake(nonce)` | an MCP restart rebuilds `woken_for` from the recorded `woken`. **V** |
| 6' | `mcp-server::wake::act_on` → `Caller::issue_wake`: **the rule-6 gate** | Wake | — | — | command `sessions::IssueWake{nonce, woken}`, key `wake:<session>:<nonce>` (refused `WakeOutstanding`); `Recorded::applied(Gate::WakeIssued, applied)` | issued but not posted (MCP died) → the outstanding wake is orphaned; the next poster disarms it (`disarm:<s>:<nonce>`) and treats the pending wakes as woken for, so **the message waits for the next human prompt**. **V** (code) |
| 7' | `AgentFeed::post_wake` (`engine-claude::messaging::MessagingWake`) | token | — | — | the wake line `wake_line(nonce)` on claude's messaging socket → claude starts a turn with that prompt. Timer `DISARM_AFTER` = 60 s → `DisarmWake` | the post fails → disarm at once. **V** |
| 8' | the claude UserPromptSubmit hook → `setup-application::hooks_wake` (`AT_A_PROMPT = ["wake"]`) → RPC `DeliverHookContext` with `wake_nonce` → `daemon-api::hook_context::Api::hook_messages` | hook | `watch::released` again, `messages_context` (the budget) | `carries_context`; an empty offer with no nonce → nothing | command `sessions::DeliverMessages{ids, wake_nonce}`, key `handed:<session>:<context_epoch>:<nonce>:<ids>` (`sessions::hook_delivery_key`) → `MessagesDelivered` (redeems the wake); `Recorded::answered(Gate::MessagesDelivered)` → `hand_context` → the hook's stdout | **record before the hand (accepted divergence, ruling 2026-12-10):** a hook that dies or times out after this loses the message from the LLM. Re-offered only in a new context epoch. **V** |
| — | a steer, urgent or interrupt to a primary | — | — | refused in hop 2 (`DeliveryUnsupported`); `post_tool` delivers no message | — | **V** |

---

## 5. An approval request, through its answer, withdrawal or expiry

**Origin:** a hosted claude child (or one-shot) is launched with `--permission-prompt-tool mcp__ctxloom__approval_prompt` and calls the tool `approval_prompt` (`mcp-server::approval`).

| # | Actor, kind | Trigger | Reads | Decides | Emits (key) | Crash right after |
|---|---|---|---|---|---|---|
| 1 | `mcp-server` approval tool → `daemon-api-client::Caller::create_approval` | the engine's MCP call | — | — | RPC `CreateApproval{engine_request_id = tool_use_id, request_id minted}` | **V** |
| 2 | `daemon-api::approvals::Api::create_approval`, RPC handler | RPC | dedup via `pending_approvals` `asked_by`; `tree_of` (session index); `recorded_ask` reads **the run stream from 0** (`RunEnqueued.spec.approval_timeout_seconds`) | not hosted → `SessionNotHosted` | `ClaimApprovalName` (approval-names); fact `approvals::RecordApprovalAsked`, key `approval:<run>:<engine_request_id>` (`approvals::ask_key`) on `ask_root(session, run, request_id)` → `ApprovalAsked` (+ `ApprovalExpired` in the same decide when the timeout is 0) | a retry: index dedup or DUPLICATE. **V** |
| 3 | `approvals::ArmsExpiry` (`#[policy] approvals-arm-expiry`), kernel policy | push: `ApprovalAsked` | the event, `recorded_at` | timeout > 0 | `ArmAlarm{approval-expiry:<root>, at = recorded + timeout}`, id `policy_command_id` | resumed at start. **V** |
| 4 | `pending-approvals` inline projector, plus `SchedulerDues` (§6) | push | — | — | the row is Waiting | **V** |
| 5 | MCP → `Caller::wait_approval(name, until = expire + WAIT_MARGIN 60 s)` → `Api::wait_approval`, **RPC long-poll** on `pending_approvals.position()` / `changed` | RPC | the index row | Waiting → keep waiting | — | a daemon restart: the client retries on the new daemon until the same instant. **V** |
| 6a | the answer: `session answer` CLI → `Caller::answer_approval` (request_id minted) → `daemon-api::actions::Api::answer_approval` → `ApprovalAggregate::answer` | user RPC | the ask's state, its options | refused if unknown, settled, or the option is not offered | command `AnswerApproval`, key `answer:<request_id>` → `ApprovalAnswered`; then `ArmsExpiry::answered` → `CancelAlarm` → `AlarmCancelled` | **V** |
| 6b | the withdrawal: claude's `notifications/cancelled` → `mcp-server::approval::intercepted` → `Caller::withdraw_approval` | engine | — | — | fact `RecordApprovalWithdrawn`, key `approval-withdrawn:<ask_id>` → `ApprovalWithdrawn` → `CancelAlarm` | **V** |
| 6c | the expiry: §6 hops → `DeliverToApprovals` → `ApprovalAggregate::reached` | alarm | its own state: Waiting, its own `alarm_id`, `expires == at` | — | `ApprovalExpired` | **V** |
| 7 | `wait_approval` returns → `mcp-server::approval::answer_of` → `{"behavior":"allow"…}` or `deny` | the projection changes | the row | — | **the MCP tool result into the LLM.** No feed gate: it is the reply to the engine's own pending call, which a replay cannot re-trigger | the MCP process dies → claude's tool call fails. **V** (shape) / **I** (the claude behaviour) |

---

## 6. A scheduled alarm ("scheduled wake")

**No session wake is ever scheduled.** A grep for wake-at, remind, cron and scheduled-wake found none. `core_link::ALARM_CONSUMERS` = `approvals_expiry`, `runs_lease` (delivery only: "no alarm is armed for it"), `sessions_title_retry`. So the scheduler serves only the approval expiry and the titler retry. **V**

| # | Actor, kind | Trigger | Reads | Decides | Emits (key) | Crash right after |
|---|---|---|---|---|---|---|
| 1 | an arming policy (`ArmsTitleRetry`, `ArmsExpiry`), kernel policy | the source event | the event | — | `ArmAlarm` / `CancelAlarm` → `SchedulerAggregate::arm` / `cancel` → `AlarmArmed` / `AlarmCancelled` (re-arming moves the alarm; the same instant records nothing) | resume. **V** |
| 2 | `ctxloom-daemon::scheduling::SchedulerDues` (a `Held<DueFold>` over `scheduler-due::Due`), inline projector | push | scheduler events | — | the fold, then `woken.notify_one()` (a Notify doorbell [MEM; carries no data]) | a held model, rebuilt from every scheduler stream at start. **V** |
| 3 | `scheduler-loop::SchedulerLoop::run` / `tick` (task `scheduling::looped`), **runner (the clock)** | timer: `pause(now, next, every)`, cut short by the Notify | `due.step_if_changed` (other processes' commits); `Due::due_at_or_before(now)`; `next_after` | every alarm at or before now, earliest first | fact `scheduler::RecordAlarmDue{alarm_id, at}`, external id `alarm:<stream>/<alarm_id>@<rfc3339 at>` (`alarm_external_id`), command id `ids::fact_command_id`, carrying the arming correlation, via `Kernel::handle_any` | a resend → DUPLICATE. **V** |
| 4 | `SchedulerAggregate::due`, aggregate | fact | its alarm table | armed at exactly this instant | `AlarmFired{target, alarm_id, at}` | **V** |
| 5 | `scheduler::delivery!` (`DeliverToSessions`, `DeliverToApprovals`, `DeliverToRuns`), kernel policy, in the same call | `AlarmFired` | — | the target's domain matches | fact `RecordAlarmReached` on the target's root (id `policy_command_id`) | a crash between hops 4 and 5 → resumed at start (`scheduling.test.rs` per the `core_link` doc). **V** |
| 6 | the target aggregate re-checks against its own state (`title_retry_due`, `ApprovalAggregate::reached`; runs settle it) | — | — | — | `TitleRetryDue` / `ApprovalExpired` | **V** |

An alarm that came due while no daemon ran fires once, late, at its armed instant: the next start rebuilds the model and finds it due. **V** (module doc and code shape)

---

## Crash points: the in-memory state that carries a decision between hops

| State | Where | What it carries | Effect if lost |
|---|---|---|---|
| `Daemon.done` | daemon-application | step keys taken (`title-run`, `<run>/send:`, `fed:`, `notice:`) | a restart re-plans from 0. Sends are filtered by `without_what_is_sent`; the rest are DUPLICATE. A feed can repeat once |
| `Hosted.held` | daemon-application | messages a runner holds, unfed by the daemon | re-told to the runner after a restart. **I**: the runner dedups by the cited cause |
| `OwedContexts.fold` / `pending` | daemon-application::owed | correlation of library × loadout; tells not yet recorded | full replay of three domains at start; re-tells → DUPLICATE |
| `Waker.armed` / `woken_for` | daemon-api-client (MCP process) | one outstanding wake; which ids were woken for | an orphaned wake is disarmed, and **its messages wait for the next human prompt** |
| `OneShots` threads | daemon-application | a titler or distiller between handed and enqueued | titler: compensated at start. **Distiller: not compensated** |
| `SchedulerDues` Notify | ctxloom-daemon::scheduling | only a doorbell | none |

### What this means for the proposed design

- **Titling** is already recorded end to end. It lacks only a push trigger and a stream of its own (handed, answered and written are spread over the session and run streams). Its alarm doorbell (`TitleRetryDue`) is decorative today.
- **Distilling** is a runner reaction polled every round. It needs a compensator for handed-but-unrun.
- **Owed contexts**: the PM (`OwedContexts`) is the in-memory correlator. The delivery half (`DeliverHookContext`) is an RPC handler, gated at-most-once by record-then-hand.
- **Messages**: two PMs share the pure functions `unheld` / `deliver`.
  - The daemon loop's `plan`, for owned children.
  - The API's `released` (`WatchSession` and `DeliverHookContext`) together with the MCP `Waker`, for primaries.
- **Approvals and the scheduler** already fit the target shape: kernel policies, a clock runner, and aggregates that re-check.
