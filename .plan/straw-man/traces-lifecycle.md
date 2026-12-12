# Lifecycle workflow traces, hop by hop (origin/main 495e59a93, 2026-12-11)

Read-only. Source: the scratchpad snapshot `src/`. Nothing was built or run.
Tags: **VERIFIED** = read in the code at the named symbol. **INFERRED** = reasoned from the code's shape, not traced to the end.
Cites are crate + symbol. "crate `daemon-application`" means `crates/core/application/daemon-application`.

## 0. Common machinery: every hop below rides on this

| Piece | Symbol (crate) | Kind | Notes |
|---|---|---|---|
| The loop | `serve::run` (crate `ctxloom-daemon`) | daemon loop | Each pass arms `core.store().next_commit()` **before** the round, runs `Daemon::tick`, then waits on `timeout(pace.poll, either(commit, shared.wake.notified()))`. Any commit through this process's store, any `Notify`, or the poll timeout starts the next round. A round that sends commands commits, and that commit starts the next round, so the loop **re-triggers itself** until a round sends nothing. VERIFIED |
| The round | `Daemon::tick` (crate `daemon-application`) | daemon loop step | Order: `hear` → `watch_leases` → `end_the_adopted` → `board.step_if_changed` → `pending.step_if_changed` → `follow_up_lapsed` → `step_the_other_models` → `owed.step_if_changed` → (clear `refused` if board/pending moved) → `restart_the_due` → `write_distills` → `write_titles` → [handing over: `guide_the_busy`, `end_the_idle`, `hand_over_the_overdue`] → `take_the_plan`. VERIFIED |
| The planner | `session_policies::plan` (crate `session-policies`, pure) called by `Daemon::plan`, executed by `Daemon::take_the_plan` → `Daemon::take` | "policy" that is really a polling process manager | `plan` = `launches`, `closes`, `notices`, `rehosts`, `runs`, `titles`, then drops keys in `Scene.done`. `Daemon::plan` builds `Scene` from: projection `daemon-board` (`Board`), projection `pending-messages` (`owed()`, `unfed_runs()`, `has_sent`), in-memory `hosted` keys, and in-memory `done ∪ refused`. Then `without_what_is_sent` drops any `Step::Send` whose `SendMessage` id `Pending::has_sent` already holds. VERIFIED |
| In-memory decision state on `Daemon<E>` | crate `daemon-application`, `struct Daemon` | process-local | `hosted: BTreeMap<run, Hosted>` (the engine handles); `done`/`refused`/`complained: BTreeSet<String>`; `closing`, `stopping`, `restarting`, `drained: BTreeSet<run>`; `handing_over`, `hand_over_began`, `guided_once`, `guided: BTreeMap<run,msg>`; `asked_to_stop`; `adopted: BTreeMap`; `unflushed`. All are lost on a restart. VERIFIED |
| Read models | `daemon_board::Boards`, `pending_messages::PendingMessages`, `pending_launches::PendingLaunches`, and others | projectors (`Held`) | Registered in the kernel by `core_link::Projectors::register`, so they are folded **inline after each commit**. The daemon also steps them with `CatchUp::step_if_changed` for other processes' commits. They are rebuilt from 0 at start (`Daemon::start_up`). VERIFIED |
| Engine observations | `serve::Pumps` (`impl Ears`, crate `ctxloom-daemon`) + `recorder::Recorder` (crate `daemon-application`) + `runner_core::{fact_of, written}` (crate `runner-core`) | runner (one thread per child) | Each child's `observations` iterator is drained on a `ctxloom-pump` thread. Each observation is recorded at once through `runs_application::Facts`, then `wake.notify_one()`. **Channel/iterator + `Notify`**: an in-memory hand-off, but the data reaches the loop only through the store. VERIFIED |
| Runner hosting | `RunnerChild`, `RunnerStreams::refused`, `daemon_api_grpc::runner_turn::Turns.given_back` | off in production | `ctxloom-daemon::runner_hosting::hosting_runners` is `false` in every build but a test's. So the `given_back` → `Daemon::unhold_the_refused` → `done.remove` path runs only in tests. VERIFIED |
| Idempotency | `sessions::keyed_book` / `KeyedFact` / `runs_application::facts` keys | — | Every daemon write is keyed. **The coordinator's DUPLICATE answer is the only dedupe that survives a restart.** VERIFIED |

---

## 1. Launching a child session (a parent asks; up to the engine running its first turn)

| # | Actor (crate) | Kind | Trigger | Reads | Decides | Emits (key) | Crash right after |
|---|---|---|---|---|---|---|---|
| 1 | MCP tool `child_launch` → `Caller::launch` → `Caller::launched` (crates `mcp-server`, `daemon-api-client`) | client application handler (in the parent's MCP server process) | parent agent's tool call | — | resolves owner, harp and target project; mints `request_id` | RPC `CreateHandOff` | nothing written yet. VERIFIED |
| 2 | `Api::create_hand_off` (crate `daemon-api`, `hand_off.rs`) | RPC handler | RPC | warm `session-index` (owner, project), trusts, `LaunchPlans::plan` (a dry run), `runs::pre_launch_refusal` | refuses before writing anything; seals the env | fact `RecordAgentLaunch` on the **child's** stream (`agent-launched:<child>`) → `AgentLaunched` | a stream holding only a launch. `Board::sessions()` hides it (harp empty). The client's retry is DUPLICATE. VERIFIED |
| 3 | `Caller::launch_child` → `Caller::write` (crate `daemon-api-client`) | client | after step 2's answer | `GetProject`, `GetSession`(owner), `GetTrust` | builds `LaunchChild` | coordinator `HandleSync` (`launch:<owner>:<child>`), projection `session-index` | the client retries on a new daemon (DUPLICATE). VERIFIED. The gate that sets `delegation_limit` is `runs_application::run_gate`/`user_gate`, INFERRED from names and docs |
| 4 | `SessionAggregate::launch_child` → `sessions::daemon::child_launched` (crate `sessions`) | aggregate (owner) | command | the owner's state (open incarnation, delegation limit, trust, runtime containment) | admit or refuse | `ChildAdmitted` on the owner; `state.children` += child | recorded: nothing lost. VERIFIED |
| 5 | kernel inline projector `daemon_board::Board::project` | projector | push (commit) | — | — | `SessionFold.admitted` | — |
| 6 | loop wakes (commit) → `tick` → `Daemon::plan` → `plan::launches` | polling PM step | next round | `Board::admitted(owner)`, `owner.children`, `Board::launch_from(owner, child)` (the child's `AgentLaunched`), `Board::session(child)` = None | owed: claim + mint | `Step::Launch` (key `mint:<owner>:<child>`) | recomputed from the board each round: not lost. VERIFIED |
| 7 | `Daemon::take` `Step::Launch` arm | daemon loop step | same round | project config via `ChildPlans::output_root` (`output_of`) | the output folder; on a refusal, compensate | `ClaimName` (`claim:<owner>:<child>`), then `MintSession{owner}` (`mint:<owner>:<child>`); if either is refused, the fact `RecordChildLaunchFailed` (`launch-failed:<owner>:<child>`) → `ChildLaunchFailed` removes the child from the owner | after the claim, before the mint: the next round or the next daemon replans, the claim is answered DUPLICATE, and the mint is sent. On success the key goes into in-memory `done`. VERIFIED |
| 8 | `SessionAggregate::mint` (crate `sessions`) | aggregate (child) | command | — | the session plus its first incarnation in one decision | `SessionMinted` + `IncarnationOwed{1}` (`lifeline::first_owed`) | — VERIFIED |
| 9 | `plan::launches` (`Some(state)` arm, `prompt`) **and** `plan::runs` | polling PM | next round | board: child minted, `open_incarnation=1`, no run; `hosted` lacks the run | send the first task; start the child | `Step::Send` `SendMessage{Wake}` id/key `launch:<child>`; `Step::Start` key `start:<run>` | recomputed. `launch:<child>` is filtered by `has_sent` once folded. VERIFIED |
| 10 | `SessionAggregate::send_message` → `sessions::daemon::message_sent` | aggregate | command | `open_incarnation` is Some, so no `IncarnationOwed` | — | `MessageSent` → `pending-messages` pending | — VERIFIED |
| 11 | `Daemon::start` (crate `daemon-application`) | daemon loop step (runner-ish) | same round, after the Send | engine table, `child_inputs` (the board's `AgentLaunched`, unsealed), trust index, `positions_of` (checkouts + index), `ChildPlans::preview`, `homes.hold_session` (session lock file) | plan the child; refuse it or try again | `EnqueueRun` (`CommandBook::command_of`, **not keyed**: the run root is derived, so a second one is refused `AlreadyEnqueued`) → `RunEnqueued`; `take_lease` → `RecordLeaseTaken` (`lease:<run>:daemon:<pid>:take`); `record_loadout` (`loadout:<session>:<n>`). On a refusal: `launch_refused` → `IncarnationEnded{launch-failed}` + (incarnation 1) `RecordChildLaunchFailed` on the owner | see crash point C1.3. VERIFIED |
| 12 | `Daemon::started` → `spawn_child` → `run_launcher::launch_of` + `ChildEngine::start` (or `spawn_runner`, test only) | runner effect | same step | `ChildHomes::records`, workspaces | — | **OS process spawned**; `bootstrap_of` (runner mode only); `RecordRunnerStarted` (`started:<run>`); on a spawn failure, `launch_failed_as` + `IncarnationEnded{launch-failed}` | see C1.4. VERIFIED |
| 13 | `Daemon::host` | in-memory | same step | — | — | `hosted.insert(run, Hosted{control, session lock, checkout})`; `Ears::listen` starts the pump thread with a `Recorder` | `hosted` is the only proof that this process runs that engine. VERIFIED |
| 14 | `plan::runs` (hosted arm) → `session_policies::unheld` + `deliver` | polling PM | next round (the commit from step 12) | `RunGate{in_flight}`, the pending messages for the child | an idle child gets all pending messages in one turn | `Step::Deliver` key `<run>/send:launch:<child>` | recomputed. VERIFIED |
| 15 | `Daemon::deliver` (`feed.rs`) | daemon loop step + LLM effect | same round | the coordinator's answer | the feed right is `Recorded::answered(TurnQueued, Applied)` only; DUPLICATE feeds nothing now | `QueueTurn` (`send:launch:<child>`) → `TurnQueued`; then `hand` → `ChildControl::send` (**prompt into the LLM**); then `RecordTurnFed` (`fed:<run>:<turn>:<first>:<n>`); `done.insert(fed_key)` | see C1.5. VERIFIED |
| 16 | pump thread → `Recorder::say` | runner | engine observation | — | — | `RecordTurnStarted` (`turn:<run>:…:started`), `BindEngineSession` (`bind:<session>:<native>`) → `EngineSessionBound` (`native_id`), and so on | each is recorded as heard. VERIFIED |

**Crash points (launch)**
- C1.1 After step 2 or 3 and before the admission: the launch record is orphaned and harmless. VERIFIED
- C1.2 After `ChildAdmitted`, the claim or the mint: the plan is recomputed from the board, and keyed sends are DUPLICATE. Nothing is lost. VERIFIED
- C1.3 After `RunEnqueued` / `LeaseTaken`, before the spawn: the run is listed `Waiting` with the lease `daemon:<old pid>`. The next start's `Daemon::sweep` classes it lost (not a `frontend:` holder) → `Reaper::orphaned` → `RecordLaunchOrphaned` (`launch-orphaned:<run>`) + `IncarnationEnded{orphaned}`. Then `plan::rehosts` **skips it because `native_id` is empty** ("no conversation to resume"). `notices` skips `orphaned`, so the owner is told nothing. The `launch:<child>` task stays pending, and nothing starts a run until something new wakes the child. **The child is stuck, silently.** VERIFIED (each rule); the stuck outcome is INFERRED.
- C1.4 After the spawn, before `RecordRunnerStarted` / `host`: the same as C1.3 (`RunnerLost` if the start was recorded). Whether the spawned engine outlives the daemon was not established (no PDEATHSIG or kill-on-drop found in a grep). If it does, the next daemon's re-host could resume the same conversation in parallel. INFERRED / open.
- C1.5 After `TurnQueued`, before the feed or before `TurnFed`: the entry stays in the `pending-messages` buffer. In-process, the next round's `Step::Feed` feeds it unless `done` already holds `fed_key`. Across a restart, the run is swept and its unfed entries are "given back" as pending for the next run (`pending_messages` module doc), so the message is fed **at most once more** (rule 6 as documented). VERIFIED (docs + code shape)

---

## 2. A child's turn ends → its owner is notified (wake / delivery to the owner)

| # | Actor (crate) | Kind | Trigger | Reads | Decides | Emits (key) | Crash right after |
|---|---|---|---|---|---|---|---|
| 1 | engine child adapter → `ChildObservation::TurnEnded` | engine | the engine's own output | — | — | an item on the observation iterator (**in-memory channel**) | the observation is lost if the daemon dies first. The process dies with it (INFERRED). |
| 2 | `serve::Pumps` thread → `Recorder::say` → `runner_core::fact_of`/`written` → `Facts::record` | runner | push (observation) | — | the outcome class → `TurnCompleted` / `TurnFailed` / `TurnCut` | `RecordTurnCompleted` (`turn:<run>:<turnkey>:completed`; `failed`/`cut` likewise) → `TurnCompletedRecorded` / `TurnFailedRecorded` / `TurnInterrupted`; then `wake.notify_one()` (**Notify**) | recorded; the next start rebuilds the board. VERIFIED |
| 3 | kernel inline `Board::project` | projector | push | — | — | `RunFold.ended_turns += EndedTurn{turn, message_ids, failed, interruption}`; `state.turns` shrinks | — VERIFIED |
| 4 | `tick` → `Daemon::plan` → `plan::notices` → `turn_notice` | polling PM | the round after the commit / Notify | **for every child session ever × every incarnation × every `ended_turns` entry** on the board; the owner must exist and be open; `sessions::told_by_the_daemon(owner)` | a turn cut by the owner's own interrupt, or by close/stop/drain, is no news; otherwise "child X finished/failed its turn for <ids>" | `Step::Send` `SendMessage{Wake, record_unwakeable: true}`, id = key `notice:<child>:<n>:<turn>`, to the owner's stream | recomputed every round; `without_what_is_sent` (`Pending::has_sent`, a **linear** scan of `inbound.sent`) drops the ones already sent. Nothing is lost. VERIFIED |
| 4b | same, `notices` over `Board::ends(child)` | polling PM | when an incarnation ended | `IncarnationEnded{notice_parent}` | skip `orphaned`, `drained`, `restarted`, and a close the owner itself asked for | `SendMessage` `notice:<child>:<n>` ("ended its run n: cause") | as above. VERIFIED |
| 5 | `SessionAggregate::send_message` (owner) | aggregate | command | owner state | an unwatched primary + `record_unwakeable`: recorded, no wake. A child owner (or a watched primary) with no open run: `IncarnationOwed{wake}` in the same decision | `MessageSent` (+ `IncarnationOwed`) | — VERIFIED |
| 6a | owner is a **daemon-hosted child**: `plan::runs` for the owner → `unheld` → `deliver` | polling PM | next round | `pending.owed()[owner]`; `awaited_notices` + `told` (has_sent); the owner's `RunGate` | a child's own wake to its owner is **held** while that child is busy or until its turn notice is recorded (bundled). The notice itself has no sender, so it is never held. Idle owner: all pending in one turn. Busy owner: only a non-wake acts now; wakes wait for the turn's end | `Step::Deliver` (`<run>/send:<msgid>`) → `Daemon::deliver`: `QueueTurn` (`send:<msgid>`) → `TurnQueued` → `ChildControl::send` (LLM) → `RecordTurnFed` | as C1.5. If the owner has no run but owes one (step 5), `Step::Start` first (workflow 1, steps 11–13, with `resume`). VERIFIED |
| 6b | owner is a **primary terminal session**: `daemon_api::watch::SessionTail::next_change` (crate `daemon-api`) | RPC stream (query) | push on the `pending-messages`/`daemon-board` positions (`Held::changed`) | `released` = `awaited_notices` + `has_sent` + **`session_policies::unheld` again**, then `signal_of` | the same hold decision as the plan, **computed a second time** | `SessionSignal{wakes, outstanding_wake, woken}` to the MCP server | nothing recorded. VERIFIED |
| 7b | `mcp_server::wake::keep_awake` + `daemon_api_client::Waker::heard` (MCP process) | client-side PM | each signal | in-memory `Waker.armed`, `woken_for` (seeded from `signal.woken`) | wake due? orphan to disarm? | `Caller::issue_wake` → `IssueWake` → `WakeIssued`; **only on a first recording** (`Recorded::applied(Gate::WakeIssued)`), `post_wake` to the engine socket (LLM); a timer of `DISARM_AFTER` → `DisarmWake` | VERIFIED (record before post). The redemption by the primary's prompt hook (`DeliverMessages` → `MessagesDelivered` + `WakeRedeemed`) is INFERRED from `SessionAggregate::deliver_messages`; the hook side was not traced. |

**Crash points (notify)**
- C2.1 Between step 1 and step 2 (the observation not yet recorded): the turn's end is never recorded. The next start sweeps the run `RunnerLost`, and `Reaper::turns_lost` records each open turn `TurnFailed{RunnerLost}` (`turn:<run>:<turn>:failed`), so the owner is told "failed", not "finished". INFERRED (the `turns_lost` code is VERIFIED).
- C2.2 After step 2, before the notice: the plan recomputes it after the restart. Not lost. VERIFIED
- C2.3 After the notice is recorded: `has_sent` filters it (or the send is answered DUPLICATE). No duplicate wake. VERIFIED
- C2.4 Cost note: step 4 re-derives **every notice ever owed** on every round, and every commit starts a round. VERIFIED shape.

---

## 3a. Stopping a child (`session stop`)

| # | Actor (crate) | Kind | Trigger | Reads | Decides | Emits (key) | Crash right after |
|---|---|---|---|---|---|---|---|
| 1 | `Caller::stop` → RPC `StopSession` → `Api::stop_session` (crate `daemon-api`, `actions.rs`) | RPC handler | user/agent | `GetSession` (index) | refuses for a session with no owner | `runs::RequestStop{cause:"stopped"}` on the run (`stop:<session>:<incarnation>`) → `StopRequested` (once: `decide_stop`) | recorded. VERIFIED |
| 2 | `plan::runs` (hosted arm) | polling PM | next round | `run.state.stop_requested` | stop, child left open | `Step::Stop` key `stop:<run>` | recomputed. VERIFIED |
| 3 | `Daemon::take` `Step::Stop` arm | loop step + effect | same round | `stop_requested()` = `page_of` → **`edge.events(run, 0)`, the whole run stream** | — | **`stopping.insert(run)`** (in-memory); `control.end(END_GRACE, Some(StopRequested page))` | see C3.1. VERIFIED |
| 4 | engine exits → pump → `Recorder` | runner | observation `Exited` (plus possibly `TurnEnded{Cut}`) | — | — | `RecordRunExited` (`exit:<run>`) → `LeaseReleased` + `RunEnded{RunnerExit}`; `TurnCut` (`turn:…:cut`) | see C3.2. VERIFIED |
| 5 | `Daemon::hear` → `exited` → `end_cause` | loop step | next round | `Board::run(..).state.ended` for each `hosted` | **cause from in-memory sets**: `drained` > `closing` > `stopping` > `restarting` > "runner-exit" | `IncarnationEnded{stopped}` (`incarnation-ended:<s>:<n>`); `hosted.remove`; `let_go` (checkout released WIP-safe, locks dropped) | VERIFIED |
| 6 | `plan::notices` (ends) / `plan::rehosts` | polling PM | next round | `Board::ends`, `last_end` | notice "ended its run n: stopped"; no re-host (only `orphaned`/`drained`/restart owed re-host) | `SendMessage` `notice:<child>:<n>` | VERIFIED |

## 3b. Closing a child (`child_close`, cascade)

| # | Actor | Kind | Trigger | Reads | Decides | Emits (key) |
|---|---|---|---|---|---|---|
| 1 | `Api::close_session` (crate `daemon-api`) | RPC | tool/user | `GetSession` | cause "closed by its owner"/"by the user" | `CloseSession` (`close:<session>`) → `SessionClosed{cause, requester}`. VERIFIED |
| 2 | `plan::closes` | polling PM | round | closed sessions' `children`; the owner's `children` | cascade to each child; end on the owner | `CloseSession` (`cascade:<owner>:<child>`); `EndChild` (`child-ended:<owner>:<child>`) → `ChildEnded`. VERIFIED |
| 3 | `plan::runs` → `Step::End` (`end:<run>`) → `Daemon::end_closed` | loop step + effect | round | `stop_requested()` (whole run stream) | — | `RequestStop{cause:"closed", requester}` (`stop:<run>`, a **different key** from step 1 of 3a; `decide_stop` makes the second a no-op); **`closing.insert`**; `control.end`. VERIFIED |
| 4–6 | as 3a steps 4–6 | | | | `end_cause` → `closed`; the notice is skipped when the owner closed it | `IncarnationEnded{closed}`. VERIFIED |

## 3c. Clearing a child's context (`child_clear`, `child_repurpose`)

| # | Actor | Kind | Trigger | Reads | Decides | Emits (key) | Crash right after |
|---|---|---|---|---|---|---|---|
| 1 | `Caller::clear`/`cleared` → `Caller::write` → `HandleSync` | client | tool | `GetSession` (refuses a closed one) | mints `clear_id` | `ClearChild` (key = `clear_id`) → `ClearRequested` | VERIFIED |
| 2 | `Board::project` `SessionFold.clears` | projector | push | — | — | `clears += clear_id` (dropped on `ClearHanded`) | VERIFIED |
| 3 | `plan::runs` | polling PM | round | `Board::clears(child)`; hosted | a clear is planned **before** feed and deliver | `Step::Clear` (`clear-child:<id>:<clear>`) | VERIFIED |
| 4 | `Daemon::clear` | loop step + effect | same round | not hosted → `Again`; the coordinator's answer | the hand right = `Recorded::answered(Gate::ClearHanded, Applied)` (a projection/downstream failure counts as applied); **DUPLICATE ⇒ never handed** | `RecordClearHanded` (`clear-handed:<session>:<clear_id>`) → `ClearHanded`; `page_of` (**whole session stream from 0**) for the cause; `control.clear(token, Clearing)` (effect on the LLM) | see C3.4. VERIFIED |
| 5 | pump → `Recorder` | runner | `ChildObservation::Cleared{native_id}` | — | — | `RecordConversationCleared` + `BindEngineSession` (`bind:<session>:<native>`) | VERIFIED |

**Crash points (stop / close / clear)**
- C3.1 After `control.end`, before the exit is recorded. `stopping`/`closing` die with the process. At the next start the run is still `Started` with the lease `daemon:<old>`, so it is swept: `RunnerLost` + open turns `TurnFailed{RunnerLost}` + `IncarnationEnded{orphaned}`. The **re-host decision is still right**: `plan::rehosts` skips it because `run.state.stop_requested` (stop) or `session.closed` (close). What is lost is the *record*: the incarnation ends `orphaned`, not `stopped`/`closed`, and `notices` skips `orphaned`, so **the owner is never told "stopped"**. It may instead hear of a turn failed "runner-lost". VERIFIED (each rule); the composite is INFERRED.
- C3.2 After `RunEnded` is recorded by the pump thread, before the loop's `exited` records `IncarnationEnded`. The run is `Past` in `pending-launches` (neither `launches()` nor `started()`), so **the sweep does not see it**. `Board::lapsed` needs detail `lease expired`. `hear` walks only `hosted`, which is empty after a restart. A grep of every `incarnation_ended(` caller found no other healer. The session keeps `open_incarnation = Some(n)` while its run has ended. `plan::runs` then never starts it (`startable` needs `run.is_none()`), and a wake owes no new incarnation (`message_sent` owes one only when `open_incarnation` is None). **The session is wedged.** This window exists for every hosted child's exit (stop, close, crash, drain), not only for a stop. INFERRED (no healer found); the pieces are VERIFIED.
- C3.3 Close cascade: everything is keyed and recomputed. Not lost. VERIFIED
- C3.4 After `ClearHanded` is recorded, before `control.clear`: after the restart the plan no longer lists the clear (the board dropped it), and a resend would be DUPLICATE anyway. **The clear is lost by design.** A `child_repurpose` task sent after it then lands in the old conversation of the resumed engine. VERIFIED (the doc of `Daemon::clear` says "a clear the engine then refuses is lost"); the repurpose effect is INFERRED.
- C3.5 In-process ordering gap: when `Step::Clear` answers `Again` (the record failed transiently), `take_the_plan` does **not** hold back the same run's later `Step::Deliver` (`behind` is filled only by `Step::Feed`'s `Again`). A task can reach the old conversation ahead of its clear. VERIFIED (code of `take_the_plan`); its occurrence is INFERRED.

---

## 4. A child process exits or crashes: end cause, restart, lapsed follow-up, adoption

### 4a. The engine exits on its own (the daemon is alive)
1. pump → `Recorder` → `RecordRunExited` (`exit:<run>`) → `RunEnded{RunnerExit}` + `LeaseReleased`; `Notify`. VERIFIED
2. `Daemon::hear` → `exited` → `end_cause` = "runner-exit" (the run is in none of the sets). Because the cause is runner-exit, it reads the `RunEnded` page (`run_page`, the whole stream) and calls `control.end` (a no-op for an exited engine; it ends an engine whose run was ended under it by a destroy). Then `IncarnationEnded{runner-exit}`, `hosted.remove`, `let_go`. VERIFIED
3. `plan::notices` → `notice:<child>:<n>` ("ended its run n: runner-exit"). `plan::rehosts`: **no automatic restart** on runner-exit. The child stays open, with no run, until the next `SendMessage` owes `IncarnationOwed{wake}` → `Step::Start` with `resume = native_id`. VERIFIED. (The runner-core crash-restart policy, `Fact::AgentRestarted`/`AgentCrashLoop`, exists only in runner mode, which is off. VERIFIED)
4. A turn open at the crash: whether the child adapter emits `TurnEnded{Failed}` before `Exited` was not traced. If it does not, the run ends with the turn open, no turn notice is sent, and only the incarnation notice is. INFERRED.

### 4b. A restart asked (`session restart`, `RestartReason::Operator`, or another reason)
1. `Caller::restart` → `RequestRestart` (`restart:<session>:<n>:operator`) → `RestartOwed`. VERIFIED
2. `Daemon::restart_the_due` (only when the board caught up and not handing over): `Board::restarts_due` (`Agent::Restarting` = restart owed and no turn in flight, run live) → **`restarting.insert`** → `restart_owed()` (**the whole session stream from 0**) → `control.end(END_GRACE, RestartOwed page)`. VERIFIED
3. exit → `end_cause` = `restarted` → `IncarnationEnded{restarted}` (no notice) → `plan::rehosts`: `restart_owed.is_some()` ⇒ `Step::Rehost` (`rehost:<s>:<n+1>`, cause `restarted`) → `Daemon::rehost` → `RehostSession` → `IncarnationOwed` (whose fold clears `restart_owed`) → `Step::Start` with resume. VERIFIED
4. Crash after `control.end`: the next sweep ends it `orphaned`, but `rehosts` checks `restart_owed` **first**, so the cause stays `restarted`. **The in-memory `restarting` set is redundant with the recorded `RestartOwed`**, as its own doc says. VERIFIED

### 4c. The daemon dies (SIGKILL / crash) while hosting children; the next daemon starts
1. `serve` → `Daemon::start_up`: every read model is caught up from 0 → `migrate_feed_buffer`, `migrate_agent_launches`, `close_stale_watches` → `sweep` → `record_unrun_titles`. VERIFIED
2. `Daemon::sweep`: from `pending_launches` (`launches()`, `started()`, `leases()`). It runs `flush_the_judged_holds` (delivers the TUI holds first), then splits: a lease holder starting with `frontend:` ⇒ **adopt**; any other (all daemon-hosted children: `daemon:<pid>`) ⇒ **lost**. VERIFIED
3. Lost → `Daemon::reaped` → `run_launcher::Reaper::reap` → `orphaned`: re-reads the run stream from 0; skips it if it ended or started since; `turns_lost` (`TurnFailed{RunnerLost}`, `turn:<run>:<turn>:failed`); `RecordRunnerLost` (`runner-lost:<run>`) or `RecordLaunchOrphaned` (`launch-orphaned:<run>`); `IncarnationEnded{orphaned}` (`incarnation-ended:<s>:<n>`); the checkout and container released. VERIFIED
4. First round → `plan::rehosts`: `last_end == orphaned` for the current incarnation, not open, not closed, `native_id` non-empty, not `stop_requested` ⇒ `Step::Rehost` cause `rehost` (counted: `sessions::REHOST_BUDGET`; past it the session refuses → `Daemon::tell_budget_spent` → `notice:<child>:<n>:rehost-budget`) → `IncarnationOwed` → `Step::Start` with resume. VERIFIED
5. Messages pending or unfed for the lost run are given back as pending and delivered to the new run (the `pending_messages` module doc). VERIFIED (doc)

### 4d. Lapsed follow-up (**frontend-held runs only**)
1. `Api::renew_lease` (RPC `RenewLease`) → `Liveness::renewed` (an in-memory `Mutex<BTreeMap>`; nothing is recorded). VERIFIED
2. `Daemon::watch_leases`, every round: the `frontend:` leases from `pending_launches::leases()` → `Liveness::lapsed` (a holder silent past its TTL; a new lease's time starts at first sight, so a restarted daemon gives every TUI a full TTL) → `RecordLeaseLapsed` (`lease:<run>:<holder>:lapsed`). VERIFIED
3. `RunAggregate::lease_lapsed`: **ignores a `daemon:` holder**. It ends the run (`RunnerLoss`/`LaunchOrphaned`, detail `lease expired`) and fails its open turns in the same decision. VERIFIED
4. `Daemon::follow_up_lapsed`, every round: `Board::lapsed()` (every run × `ends(session)` scan) → `reaped` with `ended: true` → `IncarnationEnded{orphaned}` and the checkout released. VERIFIED
5. The doc comment on `follow_up_lapsed` still says "the scheduler's alarm ended"; `core_link::runs_lease` says no alarm is armed for a lease any more. **The doc is stale.** VERIFIED

### 4e. Adoption (**TUI / terminal runs only**)
1. `Daemon::adopt` at start: the runs left by the sweep (`frontend:` holders) go into **`adopted: BTreeMap`** (in memory). VERIFIED
2. `Daemon::end_the_adopted`, every round: for each adopted run, `run_read` = **`edge.events(run, 0)`, the whole stream, every round**. Once it ended: if not lapsed, `IncarnationEnded{runner-exit | launch-failed}` + `let_go_of_checkout`. If it lapsed, the run is left to `follow_up_lapsed`. Then `adopted.remove`. VERIFIED
3. Crash after the adopted run ended, before the follow-up: the next daemon's sweep no longer lists it (it is `Past`). Same gap as C3.2: **nobody records `IncarnationEnded`**. INFERRED.

**Crash points (exit / crash)**
- C4.1 The decision carried in `drained` is the **only** end cause with no recorded twin (see 5). `closing` is shadowed by `SessionClosed` and `StopRequested{closed}`, `stopping` by `StopRequested{stopped}`, and `restarting` by `RestartOwed`. VERIFIED
- C4.2 The C3.2 wedge applies to every hosted exit, and to adopted runs as well. INFERRED
- C4.3 C1.3: a child lost before it bound a native session is never re-hosted, and its owner is never told. VERIFIED rules / INFERRED effect.

---

## 5. Daemon shutdown and drain (guide the busy, end the idle, hand over)

| # | Actor (crate) | Kind | Trigger | Reads | Decides | Emits (key) / state | Crash right after |
|---|---|---|---|---|---|---|---|
| 1 | `serve::hear_terminate` (SIGTERM) or RPC `StopDaemon` → `daemon_api::Hosting::drain` (`serve::Shared`) | RPC / signal handler | external | — | — | `Shared` drain flag + deadline (**`Mutex<Round>`**), `shared.wake.notify_one()` (**Notify**) | nothing recorded. VERIFIED |
| 2 | `serve::run` → `drain_begins` → `Daemon::hand_over` | loop | the next pass | `Hosting::draining` | — | **`handing_over = true`, `hand_over_began = clock.now()`**; the loop sets `stopping`; `Shared::begin_leaving` (readiness withdrawn) | VERIFIED |
| 3 | `Staying::drain_round` → `tell_and_stop` | loop | each pass | `shared.drain_period`, `Daemon::live_frontends` (the `frontend:` leases) | tell the TUIs once per period; stop them after it | `NotifyHolder` (`notify:<run>:<text>`); after the period, `RequestStop{"drain"}` (`stop:<run>`) via `stop_frontends` (**`asked_to_stop`**) | VERIFIED |
| 4 | `Daemon::guide_the_busy` | loop step | the first draining round (**`guided_once`**) | board: a hosted run with `turns` non-empty; `sessions::takes` | steer only engines that take a steer | `session_policies::drain_guidance` → `SendMessage{Steer}` (`drain:<child>:<n>`); **`guided.insert(run, msg id)`** | VERIFIED |
| 5 | `take_the_plan(draining=true)` | loop step | same round | — | skip every `Start` and every `Deliver` except the guidance one (`Daemon::guides`); feeds go on | the guidance is delivered: `QueueTurn` (`send:drain:<child>:<n>`) → `MessagesJoined` → fed to the LLM | VERIFIED |
| 6 | `Daemon::end_the_idle` | loop step | each round | `hosted` minus `drained`; `guidance_pending` (pending-messages); board: `native_id` non-empty (bound) **and** no turn in flight | end the idle, bound children | **`drained.insert`**; `control.end(END_GRACE, None)`: "nothing recorded asks it" | see C5.1. VERIFIED |
| 7 | `Daemon::hand_over_the_overdue` (+ `stop_the_overdue_one_shots`) | loop step | once `clock - began >= hand_over_period` | `hosted` minus `drained`; `Board::live_runs(OneShot)` | cut the turns that are still busy | **`drained.insert`**; `control.end`; one-shots: `RequestStop` (`stop:<run>`, **`asked_to_stop`**) | VERIFIED |
| 8 | exit → pump → `Recorder` → `RecordRunExited`; then `hear` → `exited` → `end_cause` | runner + loop | observation, then round | `drained` | cause `drained` | `IncarnationEnded{drained}` (no notice); `hosted.remove` | C3.2 applies |
| 9 | `serve::run` exit test | loop | each pass | `launcher.hosting()==0`, `Staying::stays` (live frontends within period + `FRONTENDS_GRACE`), `terminals.hosting()` | leave | `end_all` (any hosted: `control.end`; one-shots: `RequestStop`), join the one-shot threads, close the store | VERIFIED |
| 10 | the next daemon: `start_up` → round → `plan::rehosts` | polling PM | the first round | `last_end == drained` for the current incarnation, `native_id` non-empty | re-host, not counted against the budget | `RehostSession{cause: drain}` (`rehost:<s>:<n+1>`) → `IncarnationOwed` → `Step::Start` with resume; pending messages are delivered then | VERIFIED |

A plain stop (`StopDaemon{even_if_live}`, a second SIGTERM): `end_all` at once, then the loop keeps ticking until `hosted` empties. Each child ends `runner-exit`, because no set holds it, so its owner gets a "runner-exit" notice and **no re-host**. VERIFIED (`serve::run`, `end_cause`)

**Crash points (drain)**
- C5.1 After `control.end` in step 6 or 7, before step 8: `drained` is lost and **nothing recorded says "drain"**. The next sweep ends the run `orphaned`. It is re-hosted with cause `rehost`, which **counts against `REHOST_BUDGET`**, and open turns are failed `RunnerLost`, which tells the owner. VERIFIED rules / INFERRED composite.
- C5.2 The drain guidance `drain:<child>:<n>` is a durable pending message. If the busy turn ended before it was queued, it is either delivered as a new turn while draining (`guides()` still lets it through; `end_the_idle` waits for it to be carried), or it is left pending for the resumed incarnation, which then starts on "ctxloom is being upgraded…". INFERRED from `guides` / `guidance_pending` / `deliver`.
- C5.3 A child never bound (`native_id` empty) is never ended "idle". It is cut at the period, and then **not re-hosted** (`rehosts` needs a native id). VERIFIED rules.
- C5.4 A daemon killed mid-drain: the frontends it told keep their `NotifyHolder` and `RequestStop` records. The next daemon adopts their runs. VERIFIED rules.

---

## 6. Audit claims (architecture-audit-2026-12-11, older rev db04ebe83): confirmed or refuted

| Audit claim | Verdict |
|---|---|
| §2.2: the plan is a level-triggered full recompute each round over `daemon-board` + `pending-messages` + `hosted` + `done ∪ refused` + the clock; `done` only grows, and its only removal is `unhold_the_refused` | **CONFIRMED.** `done` also gains `fed_key` in `feed.rs` `hand_entry`. `unhold_the_refused` is live only in runner mode, which is off in production, so in production `done` **never shrinks**. |
| §2.2: `notices` is O(every child ever × incarnations × ended turns), and `has_sent` is a linear scan | **CONFIRMED** (`plan::notices`, `Pending::has_sent`). |
| §2.2: the loop re-triggers itself on its own commits | **CONFIRMED** (`serve::run` arms `next_commit` before the round). |
| §2.6 / §3 #3: `end_cause` turns in-memory sets into a recorded cause, and "if the daemon dies between `control.end` and the exit, the decision is lost … re-hosted under a different cause" | **PARTLY REFUTED.** Close, stop and restart each have a recorded twin (`SessionClosed` + `StopRequested{closed}`, `StopRequested{stopped}`, `RestartOwed`), and `plan::rehosts` branches on those, so the re-host decision survives. Only **drain** has no record (`end_the_idle`: "nothing recorded asks it"), so a drained child becomes `rehost` and is counted against the budget. What does get lost in every case is the **cause recorded on `IncarnationEnded`**, and with it the owner's notice: `orphaned` is never noticed. The sets are redundant with records for 3 of 4 causes. |
| §2.5: `restarting` is in memory, and a restart is recovered from `RestartOwed` | **CONFIRMED.** |
| §2.7: the drain saga's state is all in memory | **CONFIRMED.** Add: `Shared` (`Mutex<Round>`) carries the request into the loop, and nothing records the drain itself. |
| §2.9: the lapsed follow-up reacts to `RunEnded{lease-expired}` by polling `Board::lapsed` | **CONFIRMED**, with a scope correction: it **never applies to daemon-hosted children**. `RunAggregate::lease_lapsed` ignores `daemon:` holders, and only `frontend:` (TUI) leases lapse. The lapse is recorded by the daemon's own `watch_leases` from the in-memory `Liveness`, not by the scheduler. The comment on `follow_up_lapsed` is stale. |
| §2.10 / §3 #6: the adopted runs re-read their whole stream from 0 every round | **CONFIRMED.** Scope correction: adoption is **only** for `frontend:`-held (TUI) runs. Orphaned daemon-hosted children are never adopted: the sweep ends them `orphaned`, and the plan re-hosts them. |
| §2.13: terminals | not re-traced here (deferred). |
| §2.18: the `given_back` hand-off from serving to the loop's `done` | **CONFIRMED** in the code, but **dormant in production** (`hosting_runners` is false outside test-support). |
| §5 open question: do turn and incarnation events carry the owner? | **ANSWERED: no.** `IncarnationEnded{incarnation, cause, notice_parent}` (`sessions::lifeline::ended`) and the run's `TurnCompletedRecorded`/`TurnFailedRecorded`/`TurnInterrupted` carry no owner ref. A stateless policy on them could not address the owner without enriching the events or holding PM state. |
| The plan "relies on DUPLICATE as the only durable dedupe" | **CONFIRMED**, with exceptions. `EnqueueRun` is not keyed (`Enqueuer::enqueue` uses `command_of`); its dedupe is the aggregate's `AlreadyEnqueued` refusal plus `plan::runs`' `run.is_none()` guard. `ClearHanded`, `TurnQueued` and `WakeIssued` use first-recording-only gates (`Recorded::answered`/`applied`), so a DUPLICATE *suppresses* the effect: at most once, not at least once. |

## 7. New findings, not in the audit

1. **The ended-run/open-incarnation wedge (C3.2, C4.2).** `IncarnationEnded` for a hosted child is written only by `Daemon::exited`, which depends on the in-memory `hosted`. A crash between the pump's `RunEnded` and the loop's `exited` leaves a session that no sweep, lapse, plan step or wake can move. INFERRED (exhaustive grep of the `incarnation_ended(` callers).
2. **An unbound child lost is a silent dead end (C1.3, C5.3).** `plan::rehosts` requires `native_id`; `notices` skips `orphaned`.
3. **Whole-stream reads inside the effects.** `stop_requested`, `restart_owed`, `clear`'s `page_of`, `exited`'s `run_page` and `Reaper::orphaned` all call `edge.events(cover, 0)` just to cite a page as the effect's `Cause`. VERIFIED
4. **A clear that gets `Again` does not hold back the next delivery** to the same run in the same round (C3.5). VERIFIED code
5. **Two stop keys for one run:** `stop:<session>:<n>` (from the API) and `stop:<run>` (from the daemon's close). `decide_stop` absorbs the second, so this is harmless. VERIFIED
