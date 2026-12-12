# Straw man: implementation slices (2026-12-11, for the overnight build)

**Goal.** The redesign WORKING by the morning of 2026-12-12, for **claude-code only**.
- Phase 1 is a walking skeleton: a primary run launched through the new path, `ctxloom run` → Session → Run aggregate → host runner projection → bidi runner stream → runner client → engine port to claude-code. It takes a turn, and it receives a message from another session.
- Breadth then lands in later waves, and each one lands working.

**Ground rules every slice follows.**
- **Re-home working code; do not rebuild it.** Engine interop is solved and is REUSED as it is, behind the engine port and the runner client. That covers:
  - launching claude-code;
  - hooks, MCP, PTY, the stream-json/JSONL bridge and settings;
  - the messaging-socket wake.

  The redesign is the domain: aggregates, keys, policies, and the runner projection and its stream.
- **claude-code only.** opencode and ACP stay on the old path tonight and must not be broken on purpose. A slice that would have to touch them leaves them on the old path and lists them under "Deferred to tomorrow".
- **The rulings are the architecture** (`RULINGS.md`, `run-target-two-part.md`). Anything they leave open is a STOP and appears under "Open questions for the owner". No slice decides one of them.
- **Expand, then contract.** Waves 1–9 ADD the new path beside the old one, and only the last waves delete the old one. Existing data is wiped at go-live, so no slice writes an upcaster for a shape it replaces.
- **angzarr is used at the current pin (82f01b8).** A slice that truly needs an angzarr change is marked BLOCKED-ON-ANGZARR.
- **TDD.** Each slice writes its acceptance tests first and watches them fail, then makes them pass.
- **Check the task log first.** Before writing code, each developer runs `taskloom list --term <crate|symbol>` for the target. The eight Deferred defects named in RULINGS.md are NOT to be acted on.
- **Narrow gates only.** A slice uses `just test-pkg <its crates>` and the `just lint` sub-legs named on it (`lint-arch`, `lint-one-writer`, `lint-projectors`, `lint-handoffs`, `lint-feed-pending`, `lint-feed-cited`, `lint-test-docs`).
  - Never `just build`, `just test`, `just install` or the bare `just lint`. The bare `just lint` runs a workspace clippy, so it is the integration lane's job.
  - Feature scenarios run as `just test-pkg --filter='<nextest filterset>' ctxloom`. `_tests` takes `--filter=` as its first argument (`gates/gates.just` `_tests`).
  - The developer confirms the test name that runs a given `.feature` file. The gherkin runner walks `features/` (`gherkin_common::feature_files`), and I did not trace how it is split into nextest test names.

**Measured.** `just test-pkg trust` was started at 22:45 in this worktree. It passed in **448 s**. Almost all of that was compiling, behind another session's `just build --release` and `just lint` on the same target. Plan slice time accordingly: a developer's first `just test-pkg` in a fresh tree costs minutes, and its later runs cost seconds.

**Note.** The brief says CLAUDE.md describes the crate layout. There is **no CLAUDE.md** in this worktree or in the main checkout: neither tracked nor on disk. The crate layout here was read from `Cargo.toml`, `arch-rules.toml` and the crate directories.

---

## How file ownership is kept disjoint

1. **One slice per domain crate per wave.** A domain's handlers all live in ONE `#[aggregate]` impl (`aggregate.rs`), and its proto is one file. So within a wave, a domain crate and its proto file belong to exactly one slice.
2. **Cross-domain policies live in one new crate, `ctxloom-policies` (`crates/core/domain/ctxloom-policies`).**
   - It depends on the domain crates. `core/domain` may depend on `core/domain`, and no domain depends back on it, so there is no cycle.
   - The scaffold (W0) creates EVERY module file the plan needs, each with an empty `register(&mut Registry)`. Its `lib.rs` already calls them all.
   - Each policy slice then owns exactly one module file plus its `.test.rs`, and never touches `lib.rs`.
3. **Shared files are written by the scaffold, or by the one integration slice of each wave.**
   - `Cargo.toml` `[workspace.dependencies]` and `arch-rules.toml` belong to W0.
   - `ctxloom-daemon/src/core_link.rs` and `serve.rs` belong to the integration slice of the wave that needs them.
   - `Cargo.lock` conflicts are resolved by regenerating the lock at merge. They are not semantic.
4. **Policies are registered once.** W0 adds `ctxloom_policies::register` to the daemon's registration list, beside `ALARM_CONSUMERS` (`core_link.rs`; a policy registers the way `runs_lease` does, `registry.policy(..)`).

---

## The contract every parallel slice codes against

These shapes are fixed HERE, so slices in the same wave can be built at the same time. A slice that finds one unworkable stops and reports it; it does not improvise a different shape.

**Fields added to existing protos (Phase 1).**

| Message (proto) | Added fields | Why |
|---|---|---|
| `sessions.MessageSent` | `uint32 run` (the open incarnation when it was decided; 0 when none was open); `Face face` (TERMINAL or DRIVEN, from `driven`/`owner`) | The policy sees only the event, so the addressee must ride on it (stress R3) |
| `runs.QueueTurn` / `TurnQueued` | `string session` (the addressee) | So turn events are addressed |
| `runs.RunEnqueued` | `Face face` | A terminal run's turns are observed, not gated (stress R10) |
| `runner.v1.Hello` | `uint64 resume_after` (the last run-stream sequence the client handled) | The remote runner resumes from the last sequence it handled (ruling) |
| `runner.v1.Feed` | `uint64 sequence` (the run-stream sequence of the `TurnQueued` it carries) | Client commands carry ids derived from the event they answer (ruling) |
| `daemon_api_contract` `RUNNER_FAMILY` | current revision + 1 | Version negotiation by integer per family (ruling, `revision.rs`) |

**Run identity is unchanged:** `runs::run_root(session, n)`, where `n` is the session's recorded incarnation counter. This already matches ruling K4's run key.

---

## Phase 1: the walking skeleton (waves 0–3)

### W0: scaffold (1 slice, about 1 h)

**W0-1 `scaffold`**
- **Goal:** the crates and registrations every later slice needs exist, are empty, and build.
- **Owns:**
  - new crate `crates/core/domain/ctxloom-policies` (`Cargo.toml`, `lib.rs`, and one stub module per policy in this plan: `message_turn`, `run_end`, `close_cascade`, `child_mint`, `owner_notice`, `run_stop`, `approval_expiry`, `view_open_close`, `tree_announce`, `viewers_fanout`, `title_answer`, `distill_answer`, `internal_close`);
  - new crate `crates/core/read-model/run-feed` (`lib.rs` stub);
  - empty stub crates for later waves, so no later slice edits `Cargo.toml`: `core/wire/tree-viewers-proto`, `core/domain/tree-viewers` and `core/domain/projects`;
  - `Cargo.toml` `[workspace.dependencies]` entries for all five crates;
  - `arch-rules.toml` (only if a rule is needed);
  - in `crates/root/daemon/ctxloom-daemon/src/core_link.rs`, the one line that registers `ctxloom_policies::register`.
- **Depends:** none.
- **Acceptance:**
  - a `ctxloom-policies` test that `register` adds no policy yet;
  - `just test-pkg ctxloom-policies run-feed ctxloom-daemon` passes;
  - `just lint-arch`, `lint-unused-deps` and `lint-test-docs` pass.
- **Reuses:** the trust crate's `Cargo.toml` shape (`crates/core/domain/trust`).

### W1: domain contract and protocol (4 slices in parallel)

**W1-1 `session-addresses-messages`**
- **Goal:** `MessageSent` carries the run and the face its policy needs.
- **Owns:** `proto/ctxloom/sessions/v1/sessions.proto` (MessageSent only); `crates/core/domain/sessions/src/{daemon.rs,daemon.test.rs}`.
- **Depends:** W0.
- **Acceptance (sessions tests, written first):**
  - a message to a session with incarnation 3 open records `run: 3`;
  - to an idle session it records `run: 0`, and `IncarnationOwed` as today;
  - a primary records `TERMINAL`, and a session with an owner records `DRIVEN`.
- **Gate:** `just test-pkg sessions-proto sessions`.
- **Reuses:** `daemon::message_sent`, unchanged otherwise.

**W1-2 `run-accepts-early-and-faces`**
- **Goal:** the run stream takes `QueueTurn` and `RequestStop` before its enqueue (adopted stress fix R1/R2); `EnqueueRun` refuses after a stop; the run records its face; turns carry the session.
- **Owns:** `proto/ctxloom/runs/v1/runs.proto` (QueueTurn, TurnQueued, RunEnqueued, plus a new refusal `stopped-before-enqueue`); `crates/core/domain/runs/src/{turns.rs,aggregate.rs,state.rs,rejection.rs}` and their tests.
- **Depends:** W0.
- **Acceptance (runs tests, written first):**
  - `QueueTurn` on an un-enqueued stream records `TurnQueued` (today it is refused `no-run`);
  - `RequestStop` before the enqueue records `StopRequested`, and a later `EnqueueRun` is refused;
  - on a TERMINAL run, a wake while a turn is in flight is still queued, not refused `turn-in-flight`, because its turns are observed;
  - DRIVEN behaviour is unchanged (the existing `turns.test.rs` stays green).
- **Gate:** `just test-pkg runs-proto runs`.
- **Reuses:** `decide_turn`, `decide_stop`, `decide_enqueue`.

**W1-3 `run-feed-projection`** (the host-side runner projection's fold)
- **Goal:** a pure projector over the `runs` domain that answers, per run, "what does its client owe after sequence s": `TurnQueued` not yet `TurnFed`, `StopRequested`, `RunEnded`.
- **Owns:** `crates/core/read-model/run-feed/**`.
- **Depends:** W0, and the W1-2 field names (it codes against the contract table).
- **Acceptance (unit tests, written first):**
  - `owed(run, after)` lists the turns queued after `after`, in order;
  - a `TurnFed` for a turn removes it;
  - `RunEnded` ends the list;
  - history folds, and nothing in it acts: the fold has no side effect (`just lint-projectors`).
- **Gate:** `just test-pkg run-feed`, `just lint-projectors lint-arch`.
- **Reuses:** `held-projection` (`Held`, `CatchUp`), and `pending-launches`' run-stage fold as the model.
- **Replaces:** the role of `daemon_api_grpc::runner_turn::Turns` and of the in-memory `Registry` offers (later, in W2-2).
- **Not blocked on angzarr.** The projection is rebuilt from 0 at daemon start, as every `Held` is today, and it never re-acts history:
  - what it says to a client is bounded by the client's own `resume_after`;
  - every fact the client answers is keyed by the event it answers.

  Durable positions for it come when angzarr ships inline-projector positions (an angzarr task, owned by the angzarr project's agent). Nothing tonight waits on that.

**W1-4 `runner-protocol-resume`**
- **Goal:** the runner protocol carries resume and answered-event sequences, and the family revision moves.
- **Owns:** `proto/ctxloom/runner/v1/runner.proto`; `crates/core/application/daemon-api-contract/src/{revision.rs,revision.test.rs}`.
- **Depends:** W0.
- **Acceptance:**
  - a revision test: a client at the old `RUNNER_FAMILY` is refused with the existing negotiation error, and one at the new revision is accepted;
  - a round-trip test of `Hello.resume_after` and `Feed.sequence`.
- **Gate:** `just test-pkg daemon-proto daemon-api-contract`.

### W2: policy, service and client (3 slices in parallel)

**W2-1 `policy-message-to-turn`**
- **Goal:** `MessageSent{face: TERMINAL, run: n > 0}` → `runs.QueueTurn` at `run_root(session, n)`, carrying the message ids, the delivery and the session.
  - DRIVEN messages are NOT routed in Phase 1: children stay on the daemon loop's `Step::Deliver` until W5.
  - A refusal (run ended) answers nothing. The message stays pending on the session, and the next prompt hook delivers it (today's fallback, `DeliverHookContext`).
- **Owns:** `crates/core/domain/ctxloom-policies/src/{message_turn.rs,message_turn.test.rs}`.
- **Depends:** W1-1, W1-2.
- **Acceptance (angzarr `testing::Harness` with the sessions and runs aggregates, written first):**
  - a message to an open terminal session queues exactly one turn on its run;
  - a resend of the same message id is DUPLICATE and queues nothing more;
  - a DRIVEN message queues nothing;
  - a message to a session with no open run queues nothing.
- **Gate:** `just test-pkg ctxloom-policies`.
- **Replaces (for primaries):** the MCP server's wake post (`mcp_server::wake`, `daemon_api_client::caller_wake`). It moves to the client in W2-3.

**W2-2 `runner-service-on-feed`** (the host runner's bidi stream)
- **Goal:** `RunnerService.Attach` and `Turn` serve a run's owed items from the `run-feed` projection, starting after `Hello.resume_after`. The client's `Took` is recorded as `RecordTurnFed`, keyed by `(run, Feed.sequence)`. `CreateRun{TERMINAL}` returns the run's attach credential.
- **Owns:**
  - `crates/adapters/serving/daemon-api-grpc/src/{runner.rs,runner_turn.rs,runner_writes.rs}` and their tests;
  - `crates/core/application/daemon-api/src/{terminal.rs,runner_attach.rs}` and their tests.
- **Depends:** W1-3, W1-4.
- **Acceptance (tests written first):**
  - a client attaching with `resume_after = 0` is fed every owed turn of its run, and one attaching at s is fed only what comes after s;
  - a second `Took` for the same sequence is DUPLICATE;
  - the gate refuses a client without the run's credential (`run_gate`, existing).
- **Gate:** `just test-pkg daemon-api-grpc daemon-api`, `just lint-handoffs lint-feed-cited`.
- **Reuses:**
  - `RunGate` / `RecordRunCredential` / `attach_digest` (per-run credential, adopted fix B3);
  - the projection's `changed` signal, as `approval_watch` does.
- **Retires:** the `Registry` offer table and `Turns` waiting-feeds: the in-memory hand-offs on `scripts/handoff-allow.txt`.

**W2-3 `terminal-runner-client`** (`ctxloom run` becomes the run client)
- **Goal:** a primary `ctxloom run` with claude-code:
  1. gets its prepared launch from `CreateRun{TERMINAL}` (unchanged) and also its attach credential;
  2. starts the TUI exactly as today;
  3. attaches over `RunnerService` with `resume_after` (held in the session's on-disk hold, beside today's fact hold);
  4. on each `Feed`, posts the message as a user line through claude's messaging socket, which injects a turn carrying the wake (ruling "Terminal primaries"), then answers `Took`.
- **Owns:**
  - `crates/root/compose/ctxloom-compose/src/{frontend.rs,frontend.test.rs}`;
  - `crates/root/compose/ctxloom-compose/src/runner/{link.rs,up.rs,up.test.rs}`;
  - `crates/core/application/run-control/src/{frontend.rs,frontend.test.rs}`.
- **Depends:** W1-4 (it codes against the protocol). Its integration with W2-2 comes in W3.
- **Acceptance (unit tests with a fake link and a fake messaging socket, written first):**
  - a `Feed` is posted once and answered `Took`;
  - a replayed `Feed` at or below `resume_after` is not posted;
  - a `Stop` ends the TUI as `WatchRun` stop does today.
- **Gate:** `just test-pkg ctxloom-compose run-control`.
- **Reuses AS IS:**
  - `engine_claude::messaging` (the NDJSON post);
  - the frontend's `Tty` launch, its lease and its report path;
  - `runner::link`'s dial and pinned TLS.
- **opencode is untouched.** A primary on opencode keeps today's frontend path; the client attaches only when the engine is claude-code.

### W3: skeleton wire-in and end to end (1 slice, plus a follow-on fix lane)

**W3-1 `skeleton-wire-in`**
- **Goal:** the daemon mounts `RunnerService` in production builds for terminal claude-code runs, registers the `run-feed` projection inline and the `message_turn` policy, and the MCP server stops its own wake post for a session whose run has a client attached. The path works end to end.
- **Owns:**
  - `crates/root/daemon/ctxloom-daemon/src/{core_link.rs,serve.rs,runner_hosting.rs}`;
  - `crates/adapters/driving/mcp-server/src/{wake.rs,wake.test.rs}`;
  - a new feature file `crates/root/bin/ctxloom/features/cli/run_client.feature` and its step file.
- **Depends:** all of W2.
- **Acceptance.** First, a NEW scenario, written first:
  - "A message to Alice's running claude session is fed by its run client and starts a turn, once".
  - It covers a second session sending, the daemon restarted mid-run, and the client re-attaching without re-posting.

  Then these EXISTING scenarios stay green and prove "working" for Phase 1:
  - `journeys/j002700_user_daemon.feature`:
    - "The first command Alice types starts her daemon, and the next ones use it";
    - "Two interactive sessions from two projects share one daemon";
    - "Alice's daemon prepares her session, and the command she typed only starts her assistant on her terminal";
    - "A daemon killed mid-session comes back on the next command, and nothing is lost".
  - `cli/mcp_serve.feature`: "message_send to parent wakes the session's owner, attributed to the sender".
  - `journeys/j001000_transcript_capture.feature`:
    - "The hooks an interactive engine fires become the session's transcript";
    - "An interactive session opened with a prompt records that prompt once".
  - `cli/leases.feature`: "An orderly end releases the lease before the run ends, so no lapse is ever recorded".
  - `cli/session.feature`: "Sending a running session a question returns at once, and its answer arrives later".
  - `cli/coordination_contract.feature`: "message_send advertises exactly the four deliveries, and defaults to wake".
- **Gate:**
  - `just test-pkg ctxloom-daemon mcp-server`;
  - `just test-pkg --filter=<the scenarios above> ctxloom`;
  - `just lint-one-writer lint-handoffs lint-feed-pending lint-feed-cited`;
  - this slice runs the bare `just lint` once, as the integration lane.
- **Phase 1 is DONE when W3-1 is green.** If W3-1 finds a defect in a W2 slice, the fix goes back to that slice's files as a follow-up slice. W3-1 does not patch around it.

---

## Phase 2: run lifecycle on the run stream (waves 4)

All four slices run in parallel; their files are disjoint.

**W4-1 `run-ends-addressed`** (runs crate)
- **Goal:**
  - `RunEnded` carries `session`, the stop cause the run recorded, and whether a native session was bound.
  - Capture facts are accepted on an ended run (adopted fix B2.3: observations are recorded, not gated on liveness).
  - The lapse is measured from `max(expiry, daemon start + TTL)`, with the daemon's start instant as evidence on `RecordLeaseLapsed`; an early lapse is refused (adopted lease fencing).
- **Owns:** `runs.proto` (RunEnded, RecordLeaseLapsed); `crates/core/domain/runs/src/{lease.rs,aggregate.rs,state.rs}` and their tests.
- **Acceptance:**
  - `RunEnded` names its session;
  - a lapse before daemon start + TTL is refused;
  - a turn fact after the end is recorded.
- **Gate:** `just test-pkg runs`.

**W4-2 `session-records-run-end`** (sessions crate)
- **Goal:** `RecordIncarnationEnded` takes the run's recorded cause. An UNBOUND child's loss starts it fresh: its first task is re-queued and counted against the budget, and the owner is told once the budget is spent (ruling "Unbound child loss").
- **Owns:** `crates/core/domain/sessions/src/{lifeline.rs,lifeline.test.rs}`; `sessions.proto` (IncarnationEnded gains owner and harp).
- **Acceptance:** lifeline tests for bound and unbound losses, and for a spent budget.
- **Gate:** `just test-pkg sessions`.
- **STOP on open question 6** (which budget) for the budget branch only. The other branches proceed.

**W4-3 `policy-run-end`**
- **Goal:** `RunEnded{session}` → `RecordIncarnationEnded` on the session. This replaces the imperative `runs_application::facts::Facts::incarnation_ended` callers.
- **Owns:** `ctxloom-policies/src/run_end.rs`, plus its test.
- **Depends:** W4-1 and W4-2.
- **Run order.** Its contract is fixed here, so it is written in W4, but it is merged after W4-1 and W4-2 land.
- **Acceptance (harness):**
  - a run end records the session's end exactly once;
  - an end for a run number that is not open records nothing (`open_incarnation == n`).
- **Gate:** `just test-pkg ctxloom-policies`.

**W4-4 `stable-daemon-identity`**
- **Goal:** the daemon's TLS identity is kept across restarts in the data directory, so a client that outlives the daemon re-attaches with its per-run credential (adopted fix B3).
- **Owns:** `crates/root/daemon/ctxloom-daemon/src/{key_files.rs,key_files.test.rs}`. The mint call site in `serve.rs` is handed over by W3-1, which owns `serve.rs`; W4-4 owns `serve.rs` in W4.
- **Acceptance:**
  - two daemon starts on one data directory publish the same certificate;
  - a corrupt or partial key file is re-minted, with a diagnostic.
- **Gate:** `just test-pkg ctxloom-daemon`.
- **Reuses:**
  - `local_record::TlsIdentity::new(public, key_pem)` (rust-support, already pinned), so no rust-support change is needed;
  - `local_tls::mint` for the first start.

**Wave 4 is working when:**
- `cli/leases.feature`: "A frontend that stopped renewing ends its run for runner loss though its session's lock is still held" and "A daemon that starts adopts the open lease…";
- `journeys/j001000_transcript_capture.feature`: "A hook that reports something new after its run has ended is recorded";
- the W3 scenarios stay green.

---

## Phase 3: children through runner clients (waves 5–6, claude-code only)

### W5: contract (3 parallel)

**W5-1 `session-children-contract`** (sessions crate)
- **Goal:**
  - `SessionClosed` carries `children` and the open run n;
  - `ChildAdmitted` carries what the name claim needs;
  - a `MintChild` command on the CHILD's stream mints from its own pre-mint `AgentLaunched` (stress N1);
  - owner notices carry `owner`;
  - `AdmitInternalChild` exists (no open-run requirement and no count), so internal sessions can use it in W9.
- **Owns:** `sessions.proto`; `crates/core/domain/sessions/src/{daemon.rs,launch.rs,aggregate.rs,state.rs}` and their tests.
- **Gate:** `just test-pkg sessions`.

**W5-2 `names-claim-event`** (session-names)
- **Goal:** `NameClaimed` carries the holder root, so the policy can address the mint.
- **Owns:** `proto/ctxloom/sessions/v1/names.proto`; `crates/core/domain/sessions/src/{names.rs,names.test.rs}`.
- **Gate:** `just test-pkg sessions`.
- **Shares a crate with W5-1, in different files.** `names.rs` holds its own aggregate, so the two slices touch disjoint files. They merge in either order.

**W5-3 `launch-runner-effect`** (the enqueue half of the host runner)
- **Goal:** a runner-shaped effect keyed by the run root (stress B5). It:
  1. folds `IncarnationOwed`;
  2. gathers the environment evidence `launchable` needs (credential, drivable engines, settings trust, library findings, the sealed `LaunchSpec`);
  3. sends `EnqueueRun` keyed by the run root;
  4. for a DRIVEN claude-code child, spawns `ctxloom runner` as its client.

  A refusal is recorded on the session as `RecordRunEnded{launch-refused}`.
- **Owns:**
  - `crates/core/application/run-application/src/{hosted.rs,hosted.test.rs}`;
  - `crates/root/compose/ctxloom-compose/src/daemon/{runner_hosts.rs,runner_spec.rs,runner_spec.test.rs}`.
- **Reuses:**
  - `runs_application::enqueue::Enqueuer`;
  - `runs::pre_launch_refusal`;
  - `ProcessHosts` (today test-only);
  - `runner_core::Runner` with `Face::Driven` for claude stream-json.
- **Acceptance:**
  - an owed run of a claude-code child is enqueued once and its runner spawned once;
  - a restart does not spawn it again (keyed `EnqueueRun`, plus the run's `already-enqueued` refusal);
  - an opencode child is left to the daemon loop.
- **Gate:** `just test-pkg run-application ctxloom-compose`.

### W6: policies and wire-in (5 parallel; each owns one module or one crate)

**W6-1 `policy-child-mint`** (`child_mint.rs`)
- **Goal:** `ChildAdmitted` → `ClaimName`; `NameClaimed` → `MintChild`. `ReactToRefusal` on a refused claim → `RecordChildLaunchFailed` on the owner.
- **Acceptance (harness):**
  - admit → claim → mint, each exactly once;
  - a taken name fails the launch on the owner, and nothing is dead-lettered.

**W6-2 `policy-close-cascade`** (`close_cascade.rs`)
- **Goal:** `SessionClosed{children}` → `CloseSession` per child.

**W6-3 `policy-run-stop`** (`run_stop.rs`)
- **Goal:** `SessionClosed{run n}` → `RequestStop` at `run_root(session, n)`. W1-2 made the run accept it before its enqueue.

**W6-4 `policy-owner-notice`** (`owner_notice.rs`)
- **Goal:** a child's addressed turn or run end → `SendMessage` to the owner.
- **Extends** `message_turn.rs` to route DRIVEN messages. W2-1's author owns that file; the change is handed to this slice in W6.

**W6-5 `children-wire-in`**
- **Goal:** register the new policies and the launch effect. The daemon loop's `Step::Launch`, `Step::Deliver`, `Step::Start` and the close/notice steps stop acting for claude-code children; opencode children keep them.
- **Owns:** `ctxloom-daemon/src/{core_link.rs,serve.rs,runner_hosting.rs}`; `crates/core/application/session-policies/src/plan.rs`, plus its test (engine filter only).

**Gate.**
- Policy slices: `just test-pkg ctxloom-policies`.
- W6-5: `just test-pkg ctxloom-daemon session-policies`, plus the scenarios below.

**Wave 6 is working when** these claude-code scenarios are green:
- `cli/session_children.feature`:
  - "A launch names the child, runs its task as its first turn, and lists it under its owner";
  - "A message to an idle child runs a turn whatever its delivery";
  - "An interrupt cuts the child's turn in flight and runs next";
  - "The same message id sent twice is one message";
  - "A message to a closed child is refused";
  - "A close ends the child's engine, deletes its hand-off, and is said once";
  - "Closing an owner closes the children it still holds";
  - "Closing a running interactive session stops its assistant on its terminal".
- `journeys/j002100_delegation.feature`:
  - "A message to a child returns at once, and the child's answer reaches the orchestrator when its turn ends";
  - "Closing Alice's session closes every child it still holds";
  - "Alice stops a child's run, and the child stays open for its next task".
- `journeys/j002700_user_daemon.feature`: "Alice launches a child of her session, sends it more work, and closes it".
- `cli/mcp_serve.feature`: the `child_launch` and `child_close` scenarios.

---

## Phase 4: approvals on the run (wave 7, 3 parallel)

**W7-1 `run-holds-asks`** (runs crate)
- **Goal:** the run holds a map of asks keyed by engine request id, using the existing `approvals` state machine logic (moved; option validation and settle-once).
  - The run arms its own expiry alarm.
  - `RunEnded` withdraws the waiting asks inside the same decision.
- **Owns:** `runs.proto` (ask messages, which import approvals' option types); `crates/core/domain/runs/src/{asks.rs,asks.test.rs}` (new) and `aggregate.rs`.
- **Reuses:** `approvals::{options, refusal}`, re-homed into runs.

**W7-2 `policy-approval-expiry`** (`approval_expiry.rs`)
- **Goal:** run ask → `ArmAlarm` / `CancelAlarm`. Delivery uses the existing `runs::DeliverToRuns`, which stops being vestigial.

**W7-3 `approvals-api-on-run`**
- **Goal:** `create_approval`, `answer_approval` and `withdraw` send run commands; `pending-approvals` folds the runs domain.
- **Owns:**
  - `crates/core/application/daemon-api/src/{approvals.rs,approval_watch.rs}` and their tests;
  - `crates/core/read-model/pending-approvals/**`.

**Gate:**
- W7-1: `just test-pkg runs`.
- W7-2: `just test-pkg ctxloom-policies`.
- W7-3: `just test-pkg daemon-api pending-approvals`.
- Then the scenarios below. W7-3 also owns the `core_link` registration line for this wave.

**Working when** these claude-code scenarios are green:
- `cli/session_approvals.feature`:
  - "The user's answer reaches the waiting tool";
  - "A second answer to one ask is refused";
  - "An ask nobody answers within its engine's approval_timeout is denied, and the engine is told so";
  - "A claude ask whose turn is interrupted is withdrawn at once, and an answer to it is refused";
  - "An ask whose session ends without withdrawing it is denied when its time runs out".
- `cli/mcp_serve.feature`: the three approval-prompt scenarios.
- `journeys/j002700_user_daemon.feature`: "Alice answers her child's permission ask from any terminal".
- `journeys/j002900_watching_children.feature`: "A child's ask appears in deck, and Alice answers it from another terminal".

---

## Phase 5: library per tree, tree-viewers and content-id loadouts (waves 8a–8b)

**Held on open question 1** (where the loadout is recorded) for W8a-2 and W8b-1. W8a-1 and W8a-3 proceed.

### W8a (3 parallel)

**W8a-1 `tree-viewers-domain`**
- **Goal:** a new domain `tree-viewers`, keyed by tree root and snapshotted. Its viewers are keyed `(session, run)`. Open and close are idempotent, and a close with no open is ignored.
  - `Announce{tree, seq, paths→content ids}` records `Announced{viewers:[..]}`, keeping only the viewers whose loaded paths the change touches.
- **Owns:** a new proto `proto/ctxloom/tree_viewers/v1/tree_viewers.proto`, and new crates `core/wire/tree-viewers-proto` and `core/domain/tree-viewers`.
  - W0 gave them their workspace entries.
  - Their crate bodies are W8a-1's.
- **Acceptance:**
  - an out-of-order close-then-open leaves no viewer;
  - an announcement lists only the viewers it touches;
  - a snapshot round-trip.

**W8a-2 `loadout-by-content-id`** (HELD on Q1)
- **Goal:** the loadout is recorded as path → `library_tree::content_id` with its trees. Clear and compaction re-record it within the run. The session's owes-decision compares content ids. This replaces `TreePosition` sequences, `owed_key` and `redelivery_key`.

**W8a-3 `library-announces`** (library-tree crate)
- **Goal:** `TreeObserved`, `StepApplied` and `TreeListed` carry changed paths → content ids, so a policy can announce from them. Trees are named by ruling K4: project harp from the committed marker, plus a home per data directory (K2).
- **Owns:** `library.proto`; `crates/core/domain/library-tree/src/{name.rs,aggregate.rs}`.
- **Depends:** W8c-1 (project K4) for the name.

### W8b (3 parallel policies, plus wire-in)

- **`view_open_close.rs`:** run loadout recorded or `RunEnded` → `tree-viewers` open or close.
- **`tree_announce.rs`:** library change → `Announce`.
- **`viewers_fanout.rs`:** `Announced{viewers}` → one session command per viewer.
- **Wire-in:**
  - registers the three policies;
  - deletes `daemon_application::owed::OwedContexts` from the loop;
  - re-homes hook delivery (`daemon_api::hook_context`, `reactions`) onto the session's owed record.

**Working when:**
- `cli/library_changes.feature`: "A hand edit is served at once, and recorded once", "A write's own change is attributed to its intent, and the next read records nothing" and "A git worktree of the project is a checkout of its own, with its own record";
- `cli/context_status.feature` and `cli/post_tool_hooks.feature`, both green.

### W8c: project identity (K4), in parallel with W8a

**W8c-1 `project-k4`**
- **Goal:** a project has one id, its harp, held in a committed `.ctxloom/project`, with `root = UUIDv5(projects/{harp})`. Clones and worktrees agree.
  - Split `ProjectAggregate` and `ProjectNameAggregate` out of the `sessions` crate into `core/domain/projects`. This is the near-free split the notes describe.
- **Owns:** `crates/core/domain/sessions/src/projects.rs` (moved out); `proto/ctxloom/sessions/v1/projects.proto` (moved); the new crate `projects`; `crates/core/application/sessions-application/src/projects*`.
- **Acceptance:**
  - two worktrees of one repository resolve to the same project;
  - a fork shares it until it is re-minted.
- **STOP on open question 3 (K1).** K1 says how "same repo" is decided is still open; K4 settles it by the committed marker.

---

## Phase 6: titler and distill as ordinary runs (wave 9, 4 parallel)

**W9-1 `run-answers-addressed`** (runs crate)
- **Goal:** a run's decision emits `TitleAnswered{target}` and `DistillAnswered{tree, path, base content id, etag}`.

**W9-2 `policy-title-answer`** (`title_answer.rs`)
- **Goal:** `TitleAnswered` → `SuggestTitle` on the target.
- **Also** `internal_close.rs`: `DistillWritten` → `CloseSession` on the distill session.

**W9-3 `policy-distill-answer`** (`distill_answer.rs`)
- **Goal:** `DistillAnswered` → `ReplaceFile` on the tree.
- **The filesystem write is HELD on open question 2.**

**W9-4 `internal-sessions`** (sessions crate + `run-application` `one_shot.rs`)
- **Goal:**
  - one titler session per titled session, admitted by `AdmitInternalChild`;
  - one distill session per request;
  - internal sessions are never titled, never counted and open no views;
  - each run starts a fresh conversation.

  This retires the `distill-run` domain, `OneShotHanded`, and the session's titler retry fields beyond `TitleFailed` and `ArmsTitleRetry`.
- **Name claims for internal sessions are HELD on open question 4.**

**Working when:**
- `cli/content_distill.feature`: "Distilling a fragment sends its content and stores the answer" and "An implausibly short answer is refused, and the good distillation survives";
- `cli/run.feature`: "While her session runs another terminal sees it live, titles it, and cannot remove it".

---

## Phase 7: smaller homes (can run in any wave after W3, each alone in its crate)

**W-us `user-settings-per-data-dir`**
- **Goal:** the `user-settings` stream is keyed per data directory (ruling "Homes"), and the change log rides the run as evidence.
- **Owns:** `crates/core/domain/user-settings/**`; `run-application/src/settings_log.rs`.
- **Gate:** `just test-pkg user-settings run-application`.

**W-rm `session-removal-on-session`** (behind `purge`)
- **Goal:** `RemoveSession` and its steps move from `projects` onto the Session aggregate, behind the `purge` feature in every crate they touch.
- **Depends:** W8c-1.
- **Acceptance:** `cli/session_remove.feature` green WITH `purge`; `scripts/plain-destroy-check.sh` holds the plain build to having no destroy verb.

---

## Phase 8: removal of the old paths (wave 10, after the claude-code paths are green)

The plain-build and `purge` checks must stay green. Each removal is its own slice, in its own crate:
- `session-policies::plan`'s claude-code steps, and `daemon_application::Daemon`'s hosted-child table for claude-code. The opencode branch stays (Deferred).
- the `approvals` and `approval-names` aggregates. They are deregistered, so their old data is wiped at go-live.
- `distill-runs` and `store-migrations` (wipe at go-live: no migrations needed).
- the session's wake/watch protocol (`wake.rs`, `WatchOpened`/`WatchClosed`) and `mcp_server::wake`. Replaced by the client's injection; opencode primaries keep them until tomorrow.
- the 21 capture handlers on the session, once they are recorded on the run (needs a W4-follow-up `capture-on-run` slice; listed under Deferred, see below).
- the in-memory hand-off entries in `scripts/handoff-allow.txt` that W2-2 retired.

**Done when:** `just test-pkg` passes on each touched crate, and the integration lane's bare `just lint` passes once.

---

## Wave list (one line per slice)

| Wave | Slice | Depends on |
|---|---|---|
| 0 | W0-1 scaffold (`ctxloom-policies`, `run-feed` crates, registration line) | none |
| 1 | W1-1 session-addresses-messages (sessions) | W0 |
| 1 | W1-2 run-accepts-early-and-faces (runs) | W0 |
| 1 | W1-3 run-feed-projection (read-model) | W0 |
| 1 | W1-4 runner-protocol-resume (runner proto, revision) | W0 |
| 2 | W2-1 policy-message-to-turn | W1-1, W1-2 |
| 2 | W2-2 runner-service-on-feed (daemon-api-grpc, daemon-api terminal) | W1-3, W1-4 |
| 2 | W2-3 terminal-runner-client (`ctxloom run`) | W1-4 |
| 3 | W3-1 skeleton-wire-in plus the end-to-end scenario: **skeleton working** | W2-* |
| 4 | W4-1 run-ends-addressed + lease fence (runs) | W3 |
| 4 | W4-2 session-records-run-end + unbound loss (sessions) | W3 |
| 4 | W4-3 policy-run-end (merged after W4-1 and W4-2) | W4-1, W4-2 |
| 4 | W4-4 stable-daemon-identity | W3 |
| 5 | W5-1 session-children-contract | W4 |
| 5 | W5-2 names-claim-event | W4 |
| 5 | W5-3 launch-runner-effect (hosted claude-code children via `ctxloom runner`) | W4 |
| 6 | W6-1 policy-child-mint | W5-1, W5-2 |
| 6 | W6-2 policy-close-cascade | W5-1 |
| 6 | W6-3 policy-run-stop | W5-1 |
| 6 | W6-4 policy-owner-notice (+ DRIVEN routing) | W5-1 |
| 6 | W6-5 children-wire-in | W5-3, W6-1..4 |
| 7 | W7-1 run-holds-asks | W6 |
| 7 | W7-2 policy-approval-expiry | W7-1 |
| 7 | W7-3 approvals-api-on-run (+ registration) | W7-1 |
| 8a | W8a-1 tree-viewers-domain | W3 |
| 8a | W8a-2 loadout-by-content-id: **HELD on Q1** | W3 |
| 8a | W8a-3 library-announces | W8c-1 |
| 8c | W8c-1 project-k4 (projects crate split) | W3 |
| 8b | view_open_close / tree_announce / viewers_fanout + wire-in | W8a-* |
| 9 | W9-1 run-answers-addressed | W6 |
| 9 | W9-2 policy-title-answer + internal_close | W9-1 |
| 9 | W9-3 policy-distill-answer: **fs write HELD on Q2** | W9-1 |
| 9 | W9-4 internal-sessions: **name claim HELD on Q4** | W6 |
| any ≥3 | W-us user-settings-per-data-dir | W3 |
| ≥8c | W-rm session-removal-on-session (purge) | W8c-1 |
| 10 | removals, one slice per crate | claude-code paths green |

**Parallelism.**
- W8a, W8c and W-us are independent of Phases 3–4, so they can run beside W5–W7 wherever the crates are disjoint. Check before starting: W8c-1 and W5-1/W5-2 all touch the `sessions` crate (projects move out of it), so W8c-1 must not run beside W5.
- At most one slice per domain crate per wave. W5-1 and W5-2 share the `sessions` crate but in disjoint files.

---

## BLOCKED-ON-ANGZARR

- **Durable positions for the `run-feed` projection** need angzarr's inline-projector positions (the angzarr task, relayed in RULINGS.md). Not needed tonight: W1-3 explains why the client's `resume_after` plus keyed facts make a from-zero refold safe.
- **The outbox hold moves to angzarr's outbox** (ruling "Homes"). `runs_application::hold` stays as it is until angzarr ships it. No slice tonight.
- **The scheduler moves into angzarr** (ruling). The ctxloom `scheduler` domain stays tonight. W7-2 uses it.
- **Separate bus-bound consumer processes** are blocked by `Misconfigured::RemoteSource`. Out of scope by ruling: every consumer stays in the daemon.

---

## Open questions for the owner (STOPS: not decided here)

1. **Where is a run's loadout recorded: on the session stream or on the run stream?**
   - RULINGS.md says the session "owns its library VIEW: loadout and owed-context decision stay on the session".
   - It also says views are "opened/closed by policies on **run** events" and that "clear/compaction re-records the loadout **within the run**".
   - Option A: the session records `LoadoutRecorded{run n, epoch, path→content id}`, and the view-open policy triggers on that session event.
   - Option B: the run records it, and the session holds only the owes decision, with the loadout given as evidence.
   - Blocks: W8a-2 and the `view_open_close` policy.
2. **Who performs the filesystem write for a policy-originated library write (the distill answer → `ReplaceFile`)?**
   - Today the daemon does it in the RPC handler (`daemon_api::distill`, `content_fs` CAS).
   - The rulings put tree SCANNING in the runners, but are silent on WRITES.
   - Option A: a daemon-side effect over `ChangeIntended` (as today, re-homed).
   - Option B: the runner client next to the checkout.
   - Blocks: W9-3's write half.
3. **K1 against K4: does K4's committed `.ctxloom/project` marker fully settle "a fresh clone of the same repo is the SAME project"?** K1 says how "same repo" is decided is still open. If something besides the marker should decide it (git root commit, remote URL), W8c-1 needs to know.
4. **Where do internal sessions' names live?**
   - Today every session claims a project-wide name in `session-names`.
   - The stress review (R5) warns that one titler per titled session plus one distill per request makes the project a growing serialisation point.
   - Options: claim under the parent's name; key by request id with no claim; or keep project-wide claims.
   - Blocks: W9-4's mint of internal sessions.
5. **Is the MCP server moving into the run client?**
   - The target design (run-target-two-part.md) says the run client "hosts an MCP server before launching the LLM" and "hooks call ctxloom commands that gRPC to the run".
   - Your note tonight says interop is solved and reused as is.
   - This plan keeps `ctxloom mcp serve` spawned by the engine over stdio, and hooks talking to the daemon, unchanged. A network MCP endpoint would need a new dependency feature: `rmcp` is pinned with "no HTTP" (`mcp-server/Cargo.toml`).
   - Confirm that the stdio MCP and hooks-to-daemon stay for now.
6. **Which budget does an unbound child's fresh start count against?** The ruling says "counted against the budget".
   - Is it the re-host budget (`REHOST_BUDGET` 60 per hour, `recent_rehosts`)?
   - Or a separate first-task retry budget, and what is its size?
   - Blocks: W4-2's budget branch only.
7. **Approval name claims (`projects/{harp}/approvals/{ask}`, the `approval-names` domain): keep them on the run's asks, or drop them?** The rulings move approvals onto the run but say nothing of the names that `session approvals answer <name>` uses. W7-3 keeps answering by name only if the claims stay.

---

## Deferred to tomorrow (opencode / ACP) and other deferrals

- **opencode primaries and children, and ACP:** they keep today's paths:
  - frontend exec, daemon-hosted ACP child, MCP wake;
  - `Step::Deliver` / `Step::Launch` for opencode;
  - the session wake/watch protocol.

  Revive: tomorrow's opencode/ACP waves, by adding a DRIVEN-ACP face to W5-3's effect and a wake injection for opencode's TUI.
- **`capture-on-run`:** moving the 21 capture facts from the session stream onto the run stream, snapshot-bounded (ruling "Capture"). It touches every capture writer (`runs_application::capture`, `runner_core::record`) and both transcript read models (`session-index`, `session-timeline`). Revive after W6, as its own two-slice wave: a runs-crate slice, then a read-model slice.
- **Containers (M10b):** the run client's placement in a container. Revive after W6.
- **Library aggregate slimming** (saga → PM, trash → alarm): listed as open in RULINGS.md, so not planned here.
- **Terminal-run re-host after a client is lost** (the OS session lock taken before a spawn). The lapse half of lease fencing is in W4-1. The re-host-under-lock half needs W5-3's effect and is not sliced tonight.

---

## Gate timing

`just test-pkg trust` (a small domain crate) in this worktree: **448 s, passed** (`ok test-pkg (trust) 447.9s`), started 22:45. Almost all of it was compilation under contention, not test time. Contention: two other sessions were running `just build --release` and `just lint` on this worktree's target.
