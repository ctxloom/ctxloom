---
id: finless-auction
sessions:
  - crushing-uncommon-coleslaw
---
# Elegant rewrite: plan (2026-12-08)

STATUS: COMPLETE. All 26 slices reported; their notes are Appendix A, verbatim.

Tree: local `main` at 314589320, working tree as found. Read-only: nothing built, run, edited or committed. This file is the only file written (two readers each wrote and at once deleted one scratch file under `/tmp`; nothing in the repository).

**Read this first: the tree this plan read is stale.** Local `main` is 112 commits behind `origin/main` (6363dba81; 212 files, about 10,000 lines), and eight branches have unmerged work on the same files this plan touches, including the `AgentLaunched` work itself (worktree `freezable-spotty-paver`, 13 commits ahead, six files uncommitted). Every `path:line` below is for 314589320. Decision 1 in section 4 is about this.

## How to read this

- **Method.** Every production `.rs` file under `crates/**`, every proto, the feature files and the docs were assigned to one of 26 slice readers, who read function bodies and reported in a fixed format (Appendix B is the brief). I then spot-checked the decisive sites of the highest-ranked items by grep and short reads.
- **Labels.**
  - **CHECKED**: a slice reader read every site end to end, and I re-checked the decisive site myself (a grep for callers or a read of the lines).
  - **BY-SLICE**: a slice reader read every site end to end; I did not re-check.
  - **INFERRED**: one step of the claim was not read; the item says which.
- **Ids.** `S07-1` is slice 7's item 1 in Appendix A. `T6`, `D8`, `L3`, `[13-F1]` are this morning's bug review (`.plan/fable-review-2026-12-08.md`). Ruling ids are as cited in code and commits; section 4, decision 14 says why those ids are themselves a problem.
- **Line counts** are the readers' estimates of production lines deleted, not measured. Items overlap, so the stage totals in section 3 are discounted and should be read as plus or minus a third.
- Nothing here was executed. Each item names the test that would prove its new shape.

## 1. The target architecture in one page

**The system is six concepts. Each has one owner and one way to do it.**

1. **A session is launched once, by one fact.** `AgentLaunched` on the launched session's own stream carries an optional owner and the plan inputs. "Child", "one-shot", "titler", "distiller" and "terminal" are values of that data, not kinds of code. A session's children are a query (`sessions where owner = X`), never stored on the owner.
2. **A run is one hosted engine process, and its stream says everything about its life.** One planner turns (config, agent, request, caller's environment) into one `LaunchPlan`; it is recorded once as the run's `LaunchSpec`; every host starts from the record. `RunEnqueued` carries its holder, so an enqueued run is always someone's. One `RunEnded`, written by one hosting scope on every exit. The session's "incarnation ended" follows from `RunEnded` by one reaction.
3. **An engine is a declaration plus a codec.** The adapter declares what it is (command, credentials it takes, deliveries, hook table, image layer, settings files, transcripts) and supplies a pure protocol codec (inputs to bytes, lines to observations). One child host owns pipes, threads, the delivery state machine and end-with-grace for every engine. There is one process model: a streaming conversation. A one-shot is a conversation fed one message and ended at its first turn end.
4. **The daemon is the one writer and the one decider.** A client sends intent and where it stands; the daemon resolves names, gathers evidence, stamps identity and builds the command. Every multi-step write (library, deps, init, clean, session removal) runs through one recorded-write engine whose record carries the answer, so a retry replays it. No client process writes what the daemon writes.
5. **A read model is a pure fold published as an immutable snapshot.** Models hold the domain's own folded state (`sessions::apply`, `runs::apply`) plus small named extras; nothing re-folds a domain by hand. A reader never excludes a fold and never does I/O under a lock. One `Tail` ("from position N, woken by commit") serves every watch. Liveness is one answer, derived from the run stream, and nothing reads it by taking a file lock.
6. **The daemon has one lifecycle and one loop.** One `Lifecycle` value (starting, serving, draining, stopping) hands out admission permits; "what do I host" is the set of live permits. The loop plans from projections alone (no in-memory "done" sets) and settles what is owed. Clients reach the daemon through one `reach(policy, deadline)` state machine.

**Which aggregate owns which fact** (target; today's home in brackets where it differs):

| Fact | Owner |
|---|---|
| Launch: owner, plan inputs, deliveries the engine takes | the launched **session** (`AgentLaunched`) [owner's stream `ChildLaunched`, child's `SessionMinted`, run's `LaunchSpec`] |
| Children of X | derived index [owner's `children`, four maintenance events] |
| Run owed (why) | **session**, as an enum intent |
| Run enqueued with holder, started, turns, stop, ended | **run** [lease is a second command; ends written at 9 sites] |
| Incarnation ended | **session**, written by one reaction to `RunEnded` [by hand, 9 sites] |
| Message sent | recipient **session** |
| Message delivered (by hook, feed or join) | recipient **session**, one fact [session for a primary, run for a child] |
| Turn queued and fed (the rule-6 buffer) | **run** |
| Titler and distill: handed, outcome, retry | the purpose **run** [session fields, a `distill-run` aggregate, run-stream `TitleWritten`] |
| Wake issued and disarmed | **session**, issued by the daemon [by a client-held state machine] |
| Hook transcript (capture) | its own **transcript** stream at the session's root [session stream] |
| Library tree listing, write intents, step ends, the write's answer | **library tree** [answer not recorded] |
| Session removal intent, roots, steps | **project**, through the same recorded-write engine [a second hand copy] |
| Trust verdict | **trust**, etag stamped by the daemon [both etags client-sent] |
| Name claims (session, project, ask) | one generic **claim** aggregate [three copies] |
| Once-markers (migration applied, gate handed) | one `Handed{gate, key}` shape on the stream that owns the effect [six facts, two one-bool aggregates] |

**Layers** (what changes):

- A new pure ring, `core/value`, that adapters may depend on, holds the rules now hiding in ports crates (mount plan, argv, env application, `RelPath`, listing and etag, references, config resolution). Ports crates hold traits and value types only.
- `core/read-model` holds only crates that fold events. `library`, `deps` and `pin-changes` move to `core/value` (config, content format, deps policy).
- Root crates (`ctxloom-daemon`, `ctxloom-compose`, `ctxloom-wiring`) hold constructors only. The lifecycle moves to `daemon-application`; adapters living in root crates move to adapter crates; the reach state machine moves to `daemon-api-client`.
- One API package. Stored shapes never embed API messages.

**What must not change** (rulings a consolidation keeps; S26 section C): the six message-flow rules and their gates; rule 6 (every feed into an LLM spends a `Recorded` token from a first recording; feed-then-record for the turn feed); upcast, don't break, for stored shapes; one plan recorded once and sealed; keyed idempotence; the client boundary ledger only shrinks; no concurrency-limit bandaids; the single store connection; typed errors end to end; two build flavours.

## 2. The cruft inventory

Fifty-three items in eight themes. Each gives evidence, target, deletes, rulings, stored-data impact, risk and the proving test. The slice ids point at the full site lists in Appendix A.

### Theme A. One launch (the exemplar and its siblings)

**A1. Launch is four events on the wrong stream; children are stored, not derived.** CHECKED (on `main` only `ChildLaunched` exists; `AgentLaunched` is in the `freezable-spotty-paver` worktree, uncommitted). S09-1, S24-1, S10-10, S03-3, S25-3.
- Evidence: `proto/ctxloom/sessions/v1/daemon.proto:141-199, 436-458` and `sessions/src/daemon.rs:194-363`. `LaunchChild`/`ChildLaunched` carry the child's harp, engine, prompt, agent, sealed environment and axes on the OWNER's stream; `SessionMinted` restates six of them. `ChildEnded`, `ChildForgotten`, `ChildLaunchFailed`, `EndChild`, `ForgetChild` and `RecordChildLaunchFailed` exist only to keep `children` true. The board finds a child's own launch inputs by walking to its owner (`daemon-board/src/lib.rs:387-401`). A closed child that is resumed is not put back in its owner's list (no `SessionReopened` arm), and the child's sealed environment stays on the owner's stream after the child is destroyed (both INFERRED: purge path unread).
- Target: `AgentLaunched` is the mint, on the launched session's stream, with an optional owner. Owner-side checks (open, has a run, containment, limit, trust) are one daemon admission step. Children are an index by owner.
- Deletes: 4 events, 3 commands, 1 fact, `Child`, `SessionState.children`, the K2 launch saga (`Step::Launch` and its compensation); about 260 domain lines, about 470 in daemon-application and session-policies, about 40 in the read models.
- Rulings: today's `AgentLaunched` ruling; D25, D26, K2, P3 (2026-11-25); OD-53 (`Record*` naming).
- Stored data: `ChildLaunched`, `SessionMinted` and the session snapshot change shape. An upcaster cannot move an event across streams (decision 6).
- Risk: high; this is the in-flight work, and re-host must still re-plan (T21).
- Test: fold `AgentLaunched{owner: A}` on B; the index says A's children are [B]. Close B, resume B: still [B]. Destroy B: A's stream holds no byte of B's environment.

**A2. Two launch planners on either side of `launch_of`; the plan is a view with nine hidden fields.** BY-SLICE. S01-1, S13-1, S13-2, S03-3, S05-10, S06-7.
- Evidence: one-shot path `one_shot.rs:1060-1127` (`order_for`) → `record.rs:310` (`spec_of`) → `RunEnqueued` → `record.rs:393` (`order_of`) → `launcher.rs:692-725`. Child path `daemon.rs:1718-1764` (`child_spec` builds an `Order` only to call `spec_of`) and `daemon.rs:2140-2257` (`spawn_child` rebuilds the request by hand). A third entry: `ctxloom-daemon/src/launch_plans.rs:36-114`. The same 15 fields are copied through seven structs. Confirmed divergences: owned env names, `Evidence.fatal` (empty for a one-shot), the child permissions document applied only in `plan_child`, enqueue-before-mint versus mint-before-enqueue, and the record says `runtime: "host"` while the child starts in a container. The plan itself is `library_application::DryRun`, a display view whose plan half is nine `#[serde(skip)]` fields (`views.rs:632-700`). `run.rs:91-106` (`axes`) reads a selector map as text, so an agent-less run always plans `host` [8a-F1].
- Target: `plan_launch(config, catalog, engines, LaunchRequest) -> Result<LaunchPlan, Refusal>`, a value type, called by every launch, by `run --dry-run`, by `agent show` and by doctor. `spec_of(plan)` records it; `request_of(spec, mode)` is the one reader every host calls. `Order` disappears because the spec is the order.
- Deletes: `order.rs`, `order_for`, `hosted.rs`, `child_spec`, most of `spawn_child`, `launch_plans.rs` logic, the `DryRun` plan half, `axes`, two `settings_of`; about 900 lines across five crates.
- Rulings: today's one-planner ruling; P3; T10; 73e-g (enqueue/mint order); 2026-12-02 (child deny list, decision 9); 57; 135/137.
- Stored data: `LaunchSpec` gains mode and owner and a truthful runtime (upcaster).
- Risk: medium-high; both planners move.
- Test: one table over (plan, mode): the `LaunchRequest` read back from the recorded spec equals the one the host starts, for one-shot, child and terminal; the recorded runtime of a contained child is the container's.

**A3. The `-p` turn-as-command model is still the whole one-shot path.** CHECKED (`drive_turn` and `finish_turn` each have one production caller: `run-launcher/src/launch.rs:376`, `launcher.rs:504`). S01-2, S02-2, S16-1, S25-2.
- Evidence: `launcher.rs:66-73` (`PROTOCOL = "turn-as-command"`), `:409-664`; `Engine::drive_turn`/`finish_turn` in both adapters; both `stream.rs` (a second parser of each engine's result); `RunnerLauncher::launch`, `Parks`, `BlockingParks`, `PendingEnd`; `TurnRequest` and `ChildSpec` are one struct twice. Module docs in `engine-claude/src/lib.rs:1-4`, `run-ports/src/engine.rs:3-11` and `launcher.rs:3-5` describe turn-as-command as how children run. `docs/config/permissions.md:158` documents the consequence ("an opencode one-shot has no way to ask").
- Target: one `Engine` port (declaration, `prepare`, `command(spec, Mode::{Conversation, Terminal})`, codec). A one-shot is a conversation fed one message.
- Deletes: about 300 lines of `launcher.rs`, about 330 in the engines, about 330 in run-ports, `BlockingParks`, and the scripted turn halves of the fakes; about 1,000 production lines, 600 test.
- Rulings: today's one-process-model ruling supersedes s4-Q8 and 2026-11-19 (parked wait); 114 (stop wins) and 51 must be re-expressed.
- Stored data: `RunnerAttached.protocol` retires; turn keys become message ids only.
- Risk: high (the answer path and stop semantics move; opencode failure classing must come from ACP).
- Test: a one-shot through the child host records `TurnStarted(message_ids = [m1])`, its answer and one `RunEnded`; an opencode one-shot whose permissions say "ask" lists an ask.

**A4. Three hosts of a run are one concept.** BY-SLICE. S05-1, S03-7, S01-3, S05-2, S05-3.
- Evidence: `hosted_oneshots.rs:83-135` and `hosted_terminals.rs:59-106` are the same thread spawn, `catch_unwind` and `Done`; `daemon-application` `OneShots`/`Terminals` are twins (`one_shot.rs:81-227`, `terminal.rs:114-272`); the child host is the third. `Unheld` is a no-op lock so a type fits. `Launcher::step` finds "my run" by holder string over a whole-store projection, to launch the run it enqueued one line earlier (T1, [13-F1]); `one_shot.rs:466` calls `launch()` and discards the result. A prepared terminal's launch is a second recorded description (`LaunchPrepared` holds API message bytes, with no upcast path).
- Target: `RunHost::host(owned_run, runner)`; enqueue returns `Owned(run)`; the host launches that run by root. One `RunFollower` over the one `Tail` (E3). The terminal reads its launch from the one launch fact.
- Deletes: about 120 lines in the root, about 250 in daemon-application, `step`/`ours`/the holder scan (about 120), `StoreLaunches` and `LaunchPrepared` (about 90); about 580.
- Rulings: U4/U5, s4-Q7/Q8, owner 2026-11-28 ("the launch is a record").
- Stored data: `LaunchPrepared` retires (short-lived).
- Risk: medium (thread and stack behaviour).
- Test: two launchers with one holder and two enqueued runs; each launches only its own. One table test hosts a scripted runner in each mode: a panic, a refused setup and a stop each give the same `Done` and the same run facts.

**A5. Enqueue and lease are two commands; the holder is a string prefix.** BY-SLICE. S01-5, S02-6.
- Evidence: `one_shot.rs:853-870`; `runs/src/aggregate.rs:977-979` exempts holders starting `daemon:` from the lease alarm, so a daemon-held run can be ended by nothing in the aggregate; holders are built by `format!` at three sites. [13-F2]: a run whose host died is renewed for ever.
- Target: `EnqueueRun{holder}` so enqueued implies held; `LeaseHolder{Daemon{start_id} | Frontend{id}}` as data; a daemon-held run ends when the daemon's start id changes.
- Deletes: about 50 lines and the exemption. Rulings: P5. Collides with `origin/main` `9612300f8` (lease liveness in memory): decision 2.
- Stored data: `RunEnqueued` gains the holder; `LeaseTaken.holder` upcasts from the string.
- Test: two daemon start ids; the second's start ends the first's daemon-held runs, and no alarm does.

**A6. "Run ended implies incarnation ended and resources released" is carried by hand.** BY-SLICE. S01-4, S03-2, S09-3, S24-8, D9.
- Evidence: run-end written at 8 sites and incarnation-end at 9 across `one_shot.rs`, `launcher.rs`, `daemon.rs`, `adopt.rs`, `lease.rs`; cause words are free strings matched by `rehosts` (`plan.rs:523-528`); four in-memory sets (`drained`, `stopping`, `closing`, `restarting`) hold what the stream already holds; exits with no end at `one_shot.rs:731, 732, 759, 1257, 1258` [13-F2]; `adopt.rs:69-85` re-reads a run stream from 0 per adopted run per tick.
- Target: (a) a hosting scope `hosted(owned_run, |run| ..) -> End` records exactly one end on every exit, panic included; (b) one reaction: board says "run ended, incarnation open" ⇒ `Settle`, cause an enum derived from the end; the release reads the workspace the run recorded.
- Deletes: 9 call sites, `adopt.rs` (251), `follow_up_lapsed`, the four sets, `PendingEnd`, `deferring_ends`, `RecordEnd`/`EndRecorded`; about 650.
- Rulings: 85, 93, 95, 100, 114, OD-19, owner 2026-11-14 (adoption).
- Stored data: `IncarnationEnded.cause` and `IncarnationOwed.reason` become enums (upcaster from the strings).
- Risk: medium.
- Test: for each of {child exits, frontend reports exit, lease lapses, daemon restarted mid-run, host closure panics}: one `RunEnded`, one `IncarnationEnded` with the expected cause, one release, and no application code names `RecordIncarnationEnded`.

**A7. The client builds domain commands and supplies the evidence; the daemon-side stamp exists and is unwired.** CHECKED (`RunGate::new` has no production caller; `run_service` is defined at `daemon-api-grpc/src/lib.rs:506` and called only by a test). S01-6, S08-1, S08-3, S24-3, S24-4, S02-5, L4.
- Evidence: the client builds 12 commands with their keys and covers (table in S08-1): `LaunchChild` with `trust` from its own read and `delegation_limit` from a client constant (`caller.rs:1272-1320`), `GrantTrust` with both etags, `RequestRestart` with a client-read incarnation, `SetSessionTitle`, wake issue and disarm. Four writes were already made RPCs (owner 2026-11-30); the rest go through the coordinator, which forces client-side refusal repair (`closed_refusal`, `known`, `NotHosted`) and a second outbox body kind. `requester` on the typed route is also client-asserted. `CreateHandOff` plans a launch, hands the plan to the client, and the client hands it back (`hand_off.rs:193-320`, on a fabricated `EnqueueRun`).
- Target: one write route. Every client write is an intent RPC naming resources and a place; the daemon stamps requester from the credential, plus trust, limits, keys and covers. The coordinator `Handle` stays for hook capture facts only. One gate parameterised by principal.
- Deletes: about 450 client lines, `hand_off.rs` (320) with `CreateHandOff`, `DELEGATION_LIMIT`, one outbox body kind, most of the user allowlist, about 15 request fields.
- Rulings: 2026-11-30 (four actions), D13 ("nothing stamps yet"), D25, 8.1/8.2, 53/73 (decision 4).
- Stored data: held commands on disk change body kind (a held-format step).
- Risk: medium; offline queueing must survive.
- Test: a `LaunchAgent` sent with forged trust and limit over the user bearer is recorded with the daemon's values; `GrantTrust` with a forged current etag after the settings changed is refused `PlanStale`.

**A8. Titler and distill state is spread over three streams and two one-bool aggregates.** BY-SLICE. S09-5, S07-7, S24-5, S02-4.
- Evidence: `OneShotHanded`, `TitleFailed`, `TitleRetryDue` and seven `title_*` fields on the session; `TitleWritten` and `DistillWritten` on the run; a `distill-runs` aggregate whose state is one bool; three keys per distill; a distill resend answers `run: ""`.
- Target: a purpose run keyed (session, purpose, attempt): its existence is "handed", its end is the outcome, its backoff lives on it. One `Handed{gate, key}` shape for every rule-6 gate.
- Deletes: the `distill-runs` crate, 3 events, 6 state fields, `ArmsTitleRetry`; about 350.
- Rulings: rule 6, D28 (2026-12-05), owner 2026-11-28. The once-before-feed guarantee is kept by a DUPLICATE `EnqueueRun`.
- Stored data: five event types upcast to one.
- Test: a daemon killed after the titler answered launches no second titler, proved by a duplicate enqueue alone.

### Theme B. Engines

**B1. One child host, one delivery machine, two codecs.** BY-SLICE (both `child.rs` and `conversation.rs` read end to end). S02-1, D8, T5.
- Evidence: verbatim copies between `engine-claude/src/child.rs:41-49, 231-233, 296-350, 391-435` and `engine-opencode/src/child.rs:76-84, 241-243, 568-622, 664-708` (constants, `watch`, `keep_stderr`, the end loop); the queue machines share `send`/`taken`/`queue`/`hold_*`. T5 (stdin written under the lock) exists in one copy only. The side-by-side table in S02-1 lists eleven delivery rules that differ between engines, against ruling D20 ("same delivery, same outcome on every engine").
- Target: `ChildHost<C: Codec>`; the machine emits abstract outputs and consumes abstract inputs; the differing rows become capability data or named exceptions.
- Deletes: about 350 production lines, about 750 test lines.
- Rulings: D12, D15, D20, D23, 51/58. Stored data: none.
- Risk: opencode ordering through the ACP crate. In flight: `c0996f0c4` (claude stdin writer thread) on `freezable-spotty-paver`.
- Test: one table suite over a scripted fake codec, (delivery × state) → (queued, output, held order), run against both real codecs with recorded transcripts.

**B2. "What an engine is" has no owner; engine knowledge sits in eleven crates.** BY-SLICE. S11-2, S22-1, S22-8, S02-8, S03-11, S05-11, S09-9c, S19-5, S20-9, S20-10, S06-6, S14-12, L6.
- Evidence: credential variable lists three times (`library/.../engines.rs:154, 167`, each commented "a mirror of what the adapters declare, until they declare it", and the adapters' own); `DEFAULT_ENGINE`, default command and default permissions in the config crate; delivery tables in `sessions/src/deliveries.rs`; claude tool names in `approvals/src/options.rs`; `engine_claude::launcher_environment` filters every engine's child environment (`launch_plans.rs:109`); claude's transcript path in `recorder.rs:63-66`; engine image layers in `container-application` and compose; claude's permission protocol in mcp-server; `<engine>.summary` keys read in session-cli; the 10,000 hook budget is claude's cap, defined twice; engines constructed in three places with different program names.
- Target: `DeclaredEngine { name, command, default_permissions, auth types (variables, optional, login kind), deliveries, hook table, hook budget, image layer, settings files, transcript_of, child support }`, supplied by the adapter, built once as one registry per (program, user home).
- Deletes: about 400 lines of tables and second copies across the eleven crates.
- Rulings: 2026-12-06 (frozen legacy token), 69/79, 133-139, 163/164, 2026-11-18 (client's program).
- Stored data: none. Risk: low-medium.
- Test: an opencode child with `OPENAI_API_KEY` exported keeps it; `Engines::get("claude-code")` is the same object for advise, launch and declare.

**B3. Turn identity is guessed at three layers.** BY-SLICE. S02-3, D2.
- Evidence: `runs/src/aggregate.rs:83-88` resolves a turn by `message_ids` only, `state.rs:188-199` frees the gate by ids and `joined`; the recorder always names turn 0; the lease-lapse path gives joined steers no end; the two engines report a join differently.
- Target: a turn has one key (its queued page's first message id); engines report `TurnEnded{key, answered_ids}`; one `open_turn(&RunState, ids)` used by decide and fold.
- Deletes: about 40 lines and the heuristics. Stored data: none if the `turn` field stays. In flight: `blooming-wrinkly-dagger`.
- Test: queue m1, join s1, cut naming s1 after an interrupt request → `TurnInterrupted` on m1's turn, gate free.

**B4. The run stream carries dead facts and other owners' facts.** BY-SLICE (no-producer claims by grep). S02-4, S24-8.
- Evidence: `RecordSummaryReported`/`RecordFinalReported` (only constructor is a sample list), `RecordRunnerAttached` (written with constants, read by nobody), four `EndCause` values no handler emits, `EnqueueRun.session_runtime` (empty at all four sites). `RecordRunnerLost` and `RecordLaunchOrphaned` differ only in a cause the aggregate already derives. End paths disagree: only the alarm path fails open turns, only `run_exited` releases the lease.
- Target: one `RecordRunAbandoned`; one `end()` that always closes open turns; purpose outcomes on the purpose's run (A8); frontend coordination (`RunNoticed`, `HolderNotified`) off the aggregate's state.
- Deletes: about 180 domain lines plus proto and `facts.rs` variants; with the fold and snapshot boilerplate (S02-7) about 480.
- Stored data: removed event types need a "retired types" drop list (H7).
- Test: every end cause leaves `turns` empty and no lease.

### Theme C. Messages and delivery

**C1. "Delivered" is recorded two ways and "pending" is defined three times.** BY-SLICE. S09-2, S24-3, S10-2, D1, D2.
- Evidence: `MessagesDelivered` on the session stream for a primary's hook; `TurnQueued`/`MessagesJoined`/`TurnFed` on the run stream for a hosted child; `SessionState.pending_messages` shrinks only on the first, so a child's grows for ever [7b-F4]. `pending-messages/src/lib.rs:290-292` sets `closed` and never clears it (D1): close a child, resume it, send it a message, and it is never fed. `Queued::Held` earns `TurnFed` though a held message is dropped when the engine exits (D2).
- Target: one `MessageDelivered{ids, by: hook|feed|join, run, turn}` on the recipient session; pending = sent minus delivered, computed in one place from the domain's fold; the run keeps only its feed buffer.
- Deletes: `woken`, `IssueWake.woken`, the second closed-ness; about 60 domain lines and about 150 in pending-messages.
- Rulings: rule 6, 2026-12-05 (turn feed: feed, then record), 2026-11-19.
- Stored data: `MessagesDelivered` and `TurnFed` upcast or dual-fold. Risk: at-least-once semantics must be preserved exactly. In flight: `blooming-wrinkly-dagger` (folds `SessionReopened`; records fed only once written).
- Test: a table over (primary, hosted) × (wake, steer): each ends with one `MessageDelivered` and an empty pending. Then closed, reopened, sent m2: pending is [m2].

**C2. The terminal wake is a second delivery state machine held in the client.** BY-SLICE (client side); daemon handlers INFERRED. S08-4, S20-1, T14.
- Evidence: `daemon-api-client/src/waker.rs` (153) keeps `armed`, `seen`, `woken_for`, `heard_once` to reconstruct what the session folds, and issues and disarms by client command with a 60 s timer in the MCP process (`mcp-server/src/wake.rs:42-130`, three dropped disarm errors). `seen` exists because "the daemon's signal can lag the issue". T14 (an orphaned wake is never re-issued) is this design failing.
- Target: the daemon owns the wake: the session records it when a wake message is pending, none is outstanding and a poster is attached; a scheduler alarm disarms it; the poster only posts and reports a failed post.
- Deletes: `waker.rs`, `wake.rs`, `caller_wake.rs`, the server plumbing; about 520 production lines, 700 test.
- Rulings: owner 2026-11-18 (terminal wake), rule 6 R3. `origin/main` has an engine-neutral terminal-wake port (`3b3f384c0`), unread here (decision 10).
- Stored data: `WakeIssued` gains a daemon origin; old events fold unchanged.
- Test: kill the poster between issue and post; a new watcher is told the same nonce once and no wake is stranded.

**C3. One hook RPC, three delivery disciplines, two budgets, and a retired RPC still served.** CHECKED (`acknowledge_hook_delivery` is still in the port, the client, the gRPC handler and `hook_context.rs:199`; the hook itself now records `DeliverMessages`). S06-6, S22-5, S08-2, S24-3.
- Evidence: inside `deliver_hook_context`, messages are at-least-once with no token, the outbox-clear line is gated by comparing a raw outcome, owed context spends a token through an identity function. `HOOK_CONTEXT_BUDGET` is defined in `run-launcher` and `setup-application` and both are used in one computation. A hook cannot tell "no answer" from "nothing waiting" from "deferred" (`hooks_wake.rs:87-105`), so a slow daemon blocks a wake prompt and the ack spends the wake [19-F3]. `RedeliverContext` is a subset of `DeliverHookContext` with one caller.
- Target: one `HookFeed::offer(parts) -> Offered | NothingWaiting | Deferred`, a transport miss being `NoAnswer`; one `Budget` from the engine's declaration; composer and constant beside the daemon handler.
- Deletes: `AcknowledgeHookDelivery` end to end, `RedeliverContext`, one constant, the client re-compose; about 200.
- Stored data: a hold written before 2026-12-05 may hold an ack request body.
- Test: with the daemon not answering a wake line, `block == false` and no ack is sent; composed length never exceeds the engine's budget.

**C4. The planner's `done` set stands in for "this owed thing was settled".** BY-SLICE. S03-1, T8.
- Evidence: `session-policies/src/plan.rs:253-263` rescans every session, incarnation and ended turn each round and filters by an in-memory `done` set that is never pruned (`daemon.rs:267-271, 1371-1378`); `notices` re-emits a send for every ended turn of every child for ever, so a restart re-sends all history as DUPLICATEs. T8 is the set failing: the key `send:<message_id>` carries no run.
- Target: every step's "owed" is a projection query that flips when the step's fact folds. No memo.
- Deletes: `done`, `complained`, `Step::key`, `Scene.done`, the `fed_key` memo; about 120.
- Rulings: D28 (keyed policies), rule 3. Stored data: notices may need a recorded "told" marker.
- Test: a fresh daemon over a 1,000-turn history plans zero sends.

**C5. `OwedContexts` is a process manager behind a projector with a private read model.** BY-SLICE. S03-6, L8.
- Evidence: `owed.rs:113-128` folds every session, each tree's path sequences and project harps (duplicating session-index and library-checkout), reads the disk inside a fold, and retries its head for ever.
- Target: a step of the one planner reading library-checkout and the board.
- Deletes: about 330 of 439 lines, `positions.rs`. Rulings: 2026-11-18, 2026-11-27, 2026-11-28. Stored data: none.
- Test: change then loadout, and loadout then change, each yield one `RecordLibraryChanged`; a failing session does not block another.

**C6. The outbox: two record shapes, two sink traits, four copies of "reach, deliver, else hold".** BY-SLICE. S17-5, S16-4, S19-2, S01-10, S18-7, S17-8.
- Evidence: `HeldFact` and `HeldCommand` are one thing with two shapes; `FactSink` and `CommandSink` are always bound together and three of five command sinks only return `Unavailable`; both are sync over async transports with three thread-plus-new-runtime bridges; `capture.rs:503-537`, `frontend.rs:420-476`, `:397-407` and `hook_library.rs:89-103` each reach before they spool (T16), so a killed hook loses its fact; `Capture` is a second delivery policy; the flush lock is released before its file is removed [20-F5].
- Target: one held record, one async `Outbox::deliver`, one `HookSession{env, stamp, deadline, spool}` that spools first then delivers, over one cached channel.
- Deletes: about 650 across fact-spool, the sinks, compose and `flush.rs`.
- Rulings: s4-Q14 H1-H3, H-Q5, OD-59, 2026-11-21 (`FLUSH_BOUND`).
- Stored data: the held record changes shape (a format step).
- Test: a hook whose reach blocks forever, killed at its bound: the spool holds the fact. Hold fact, command, fact: one sink delivers in order with no thread spawned.

### Theme D. Liveness, lifecycle and reach

**D1. Liveness is judged seven ways and read by taking a lock.** BY-SLICE. S06-4, S10-7, S17-6, S03-5, S22-4, S25-1, D3, T2, T4.
- Evidence: the lock-file probe takes the exclusive flock to answer (`liveness/src/lib.rs:85-100`), so it races every hold; `top.rs:27-31` (`SETTLE`) re-looks three times after every wake because a lock release folds nothing; `leave` creates an unheld lock file so "ended before anything ran" reads Ended; `lease.rs:200-227` manufactures lock files so a probe "reads it free". Other truths: board `open_incarnation`, `RunFold::live()`, timeline `is_working` (hook capture) versus board `agent()` (run stream), leases, watchers. `stop_session` decides "hosted" from `owner.is_empty()`. The features pin both the lock (`run.feature`, `session.feature`) and the lease (`leases.feature`: "nothing probes an advisory file lock").
- Target: one `Liveness{run phase, turn in flight, holder}` computed from `RunState`. The lock file remains only as a frontend's mutual exclusion, taken by its holder and never probed on a read path.
- Deletes: `SETTLE` and `Timer`, `SessionStates`, `probe`, `leave`, `Held::notify`, the `Owner`/`LockState` enums on read paths, `end_time` blanking; about 400.
- Rulings: 85, 86, 92 (state from the lock) are superseded by P5; decision 2 because `origin/main` moves lease liveness to memory. In flight: `unvalued-unfrosted-upswing`.
- Stored data: lock files become optional.
- Risk: medium-high; `session remove`'s "not proven dead" must be re-based.
- Test: fold `RunEnded` and the next `WatchTop` event says ENDED with no timer in the test; two concurrent state reads never refuse a launch.

**D2. The daemon's lifecycle has no owner and no single admission gate.** BY-SLICE. S04-1, S04-2, S04-3, S04-8, S03-8, S06-2, S06-10, L1, T6.
- Evidence: phase is held three times (`serve.rs:2125-2147` `Round`, `:1760-1763` loop locals, `daemon.rs:298` `handing_over`); the drain has three origins and three periods; "what do I host" is six different numbers; `open()` is a check with no hold and `stop_daemon` is check-then-act (`server.rs:1726-1786`); `ends_hosted` (`serve.rs:1729`) resolves the race by ending whatever got hosted; a failed store probe leaves the daemon STARTING for good; `warnings()` takes several model locks on every answer.
- Target: `Lifecycle` in daemon-application: one guarded enum; `admit(class) -> Permit` held for the call; hosted = the live permits; one absolute drain deadline; one published `Standing{phase, warnings}` snapshot; readiness derived from the phase.
- Deletes: `ends_hosted`, `drain_begins`, the `Round` fields, the loop booleans, `Daemon.handing_over` and its clock, `Period`, half of `Staying`, the hand tables of admission exceptions; about 600, and about 860 lines leave the root.
- Rulings: OD-52, OD-54, OD-55, OD-60, OD-62, 2026-11-15, 2026-11-16, 2026-12-03, 2026-12-04. Stored data: none.
- Risk: medium; the gherkin daemon suite pins log lines.
- Test: N threads loop `admit()` while one calls `stop(false)`: either the stop is refused `DaemonHosting` or every later admit is refused; `end_all` never runs with a live permit.

**D3. Reaching the daemon is nine entry points and thirteen predicates over one state machine.** BY-SLICE. S18-1, S18-2, S18-3, S18-9, T7, T16, D12.
- Evidence: `ctxloom-compose/src/daemon/mod.rs:767-821, 1547-1982`: three probes per reach, the third skipping reconcile; "who spawns" arbitrated two ways; probes take the exclusive instance flock; blocking bodies in `async fn`; exit class 48 used as "lost the lock", which at the supervised tier is unreachable and wrong (`supervise.rs:71-77`); `PATIENT_TRIES`; two pid files read as liveness; two wedge judges with equal graces; daemon state in five vocabularies.
- Target: `reach(Start|NeverStart, deadline) -> Daemon | Absent | Unanswered | Declined` in `daemon-api-client`, over ports (instance, probe, spawner, clock); one `observe()`; state from the lock, never an exit code; the server inherits the locked descriptor; the supervisor's pid in the instance record.
- Deletes: about 450 in compose, about 160 in wiring, the pid files.
- Rulings: M11, S16, D14c, OD-3, 2026-11-18 (wait cap). In flight: `gentile-sulphuric-bolt` (the server holds the instance lock).
- Stored data: pid files go; the discovery record gains a field.
- Test: script `[Absent, Starting×3, Ready]`: one spawn, `Daemon`. `Starting` forever: `Unanswered(Warming)` at the deadline with the future yielding.

**D4. Home, caller environment and project are each resolved by parallel rules.** BY-SLICE. S18-5, S19-6, S05-9, S04-12, D6.
- Evidence: the client's home rule (`ctxloom-compose/src/lib.rs:266-276`) differs from the daemon's (`daemon/mod.rs:303-311`); doctor uses a third; nine root structs each rebuild a "caller site" with the same six lines and the ports take it in five shapes; `EnvSnapshot` is rebuilt four ways; the project id is minted in the client and again in the daemon; `ConfigFilesFs` has four builders.
- Target: one `Homes{data_dir, account_dir}` resolver both programs call; one `CallerSite{cwd, env, temp, user_home}` value on every port; the daemon mints project ids.
- Deletes: about 400. Rulings: M4, 112 (withdrawn for HOME on `origin/main`, `d3d9cf734`), 2026-11-13, 2026-11-14.
- Stored data: none. Risk: medium.
- Test: with HOME moved and no `CTXLOOM_DATA_DIR`, client and daemon agree on the home; a dry run in an unnamed project creates no file.

**D5. The heartbeat is a proxy signal with a CPU reader behind it.** BY-SLICE. S04-5, S23-9, T18.
- Evidence: `heartbeat.rs` (309) judges progress from the loop thread's CPU time through the `thread-cpu` crate, with five tuning constants; a round's work happens on other threads or in child waits.
- Target: after E1 and E4, liveness is "the loop answered a no-op within T", and a long fold beats per batch.
- Deletes: `heartbeat.rs`, the `thread-cpu` crate (212), about 70 lines of `serve.rs`; about 590 production, 480 test.
- Stored data: none. Risk: the supervisor's wedge kill reads this signal; needs O(history) rounds gone first.
- Test: park the loop: NOT_SERVING within T. A 60 s fold: SERVING throughout, no flapping.

### Theme E. The read side and the runtime

**E1. `Held` is driven twice and locked; every model repeats the wrapper and the fold loop.** BY-SLICE. S03-4, S04-9, S10-3, S10-4, S04-7, T3, T9.
- Evidence: `held-projection/src/lib.rs` justifies a second driver (`CatchUp`) by "what another process committed", but the daemon is the one writer; about 230 lines of gap-fill and "behind" bookkeeping serve the double drive and about 90 the mutex and nesting check; nine models each repeat a 45-60 line wrapper and the same skip-meta, tombstone, decode, apply loop; four models take state out, `?`, and reinsert only on success, so one bad event drops the stream (T9); `Projectors` fields are `Option`, defaulted at 21 sites, for a "CLI core" mode that no longer exists.
- Target: `Model` contract: `const SOURCES`, typed `Event`, infallible `apply`; `Held` decodes the whole book first, owns tombstones and positions, builds the next value and swaps an `Arc<M>` on a watch channel. Replay once at start, inline after.
- Deletes: about 400 in held-projection, about 400 of wrappers, about 300 of loops and helper copies, about 140 in `core_link.rs`/`serve.rs`; about 1,200.
- Rulings: S32/T16 (both drivers), 2026-11-29 (one lock at a time), 2026-11-30 (the behind warning) are superseded: decision 3. Projector D1-D11 (persistence, bus) is the ruled direction and this contract is what it needs.
- Stored data: none. In flight: `scarce-uninvited-negative` (locks on the blocking side only).
- Risk: clone cost; whether angzarr's inline dispatch can be the only driver (INFERRED).
- Test: a reader holds a snapshot across a slow await while 100 books fold: all folds complete, the snapshot is unchanged. Per model, `[good, good, undecodable]` dispatched twice leaves the model equal to its prior state.

**E2. The session stream is folded five times and the run stream at least nine, mostly by hand.** BY-SLICE. S10-1, S10-2, S10-5, S01-7, S05-4, S06-8, S07-2, D4.
- Evidence: five models decode every session commit; `pending-launches` is entirely a hand re-fold of `RunState` and `SessionState` and has drifted (`LeaseGraced` not folded); hand folds by type-URL suffix at `one_shot.rs:1479`, `launcher.rs:1103`, `hold.rs:411`, `adopt.rs:69`, `hosted_terminals.rs:365` (whose `closed` never clears), `run_log.rs:167`, `approvals.rs:206`, `destroy.rs:171`; the transcript is folded and stored twice with two `seq` authorities; the board holds a title-retry planner.
- Target: one `Streams` model holding `SessionState` and `RunState` per stream through the domain applies, plus named extras (feed buffer, transcript, launch spec); the rest are query functions; the domains export `fold(pages)` with the tombstone rule inside. Rule 2 allows reusing pure folds.
- Deletes: about 450 of pending-launches, about 150 of pending-messages, about 250 of session-timeline, about 300 of hand folds outside the models, the board/index double state; about 1,300.
- Rulings: rule 2, P3 (`launchable` is a condition on folded state), 87a. Stored data: none; `top`'s resume cursor changes meaning.
- Test: fold `RunEnqueued` before `SessionMinted` and `LoadoutRecorded` in every interleaving: `launchable()` is the same. The session in `WatchTop`'s snapshot equals `GetSession`'s, field for field.

**E3. "Tail from position N, woken by commit" has five pump shapes, two polls and a whole-stream read.** BY-SLICE. S06-3, S05-3, S05-8, S03-7, T12.
- Evidence: the read-then-`changed` idiom is hand-written at `run_log.rs:67`, `reactions.rs:71`, `watch.rs:68`, `approvals.rs:369`, `top.rs:590`, each with its own adapter pump; `terminal.rs:47` polls at 100 ms on a parked thread for a TUI's whole life; `Edge::events` reads from 0 and filters (10 of 13 callers pass 0); `run_log.rs:46` turns a store error into a silent hang.
- Target: one `Tail<S: Source>`, one `any_changed`, one adapter pump with a shutdown token; `read(cover, from)` reaching the store.
- Deletes: about 150 in daemon-api, about 120 in the adapter, `POLL`, `Waits`, `FrontendReports`, `Timer`; about 450.
- Rulings: owner 2026-11-18 (no polling), s4-Q7. Needs an upstream angzarr `events_from`.
- Test: one generic contract test (nothing lost between read and wait; resume at N yields N.. once; drop cancels) run for all five sources; a prepared terminal idle for one second performs zero stream reads.

**E4. Sync ports under async use cases, bridged by hand; three entries to the kernel.** BY-SLICE. S04-4, S05-3, S05-8, S07-9, S23-12, T3, T19.
- Evidence: `Served::answer` is `spawn_blocking(|| block_on(use_case))` with every use case an `async fn` doing blocking work; four spawn-plus-mpsc bridges in the root; `MIN_WORKERS = 4`; `serve_sync` and the scheduler's `fire` reach the kernel bare while `handle` goes through the wrapper; nested `spawn_blocking` in deps because the forge client owns a runtime; four exit timeouts for holders nobody tracks.
- Target: use cases are synchronous over ports with the edge the one async boundary; one kernel entry; a `Holders` registry that exit joins; the forge adapter runtime-free. The full "kernel as one actor" model is the larger step (decision 3).
- Deletes: about 400 (bridges, `Pumps`, `either`, `joined`, three timeouts, the second kernel entries).
- Rulings: 131, 140, 114, 2026-11-19, M10. Stored data: none. Risk: high; this is the spine.
- Test: on a one-worker runtime, a use case blocked on a latch does not stop `GetDaemon`, a hook commit or a scheduler tick.

**E5. The scheduler loop is a second loop.** BY-SLICE. S03-9, S10-8.
- Evidence: `scheduler-loop/src/lib.rs:224-250` calls the kernel directly with a hand-built book, with its own catch-up, task and wake; `scheduler-due` has two holders (`DueModel` for tests, `DueFold` in the root).
- Target: "alarms due at now" is a step of the one loop, sent through the edge.
- Deletes: about 150 of 304 lines, the root task, `DueModel`; about 300. Stored data: none.
- Test: arm an alarm at t; `tick(now = t)` yields one `RecordAlarmDue` through the edge fake.

**E6. Three "read models" fold nothing, and ports crates hold 3,700 lines of rules.** BY-SLICE. S10-9, S11 (concept map), S12-5, S10-6, S16-3, L2, L3.
- Evidence: `read-model/library` (12,164 lines) is config schema and resolver, content format, composition and write-text planners; `deps` and `pin-changes` are policy and file formats; session-index holds presentation and a destroy rule (about 750 lines); run-ports is about 1,850 lines of rules of 5,236, isolation-ports about 1,500 of 2,465; run-ports re-exports two domain crates so adapters can use them past the lint.
- Target: a `core/value` ring (pure data and functions, no trait an adapter implements, no I/O) that adapters may depend on; the three crates and the ports' rules move there.
- Deletes: almost nothing; about 20,000 lines move. The gain is that the ring names tell the truth and the lint dodges go.
- Rulings: rule 5 unaffected; the arch-rules change is decision 13. Stored data: none.
- Test: `lint-arch` refuses a `core/read-model` crate with no `impl Model`; `engine-claude -> env-template` passes and `engine-claude -> sessions` fails.

### Theme F. Recorded writes, the library, config and containers

**F1. The recorded multi-step write is hand-copied six times and has drifted.** BY-SLICE. S07-1, S07-2, S07-6, S14-4, D7, T21.
- Evidence: library writes, deps writes, foreign, init, clean and destroy each implement intent, step, done, resume and retry; the side-by-side table in S07-1 shows them differing on request-id canonicalisation, when a malformed id is refused, `End::Done`, `End::Superseded`, `End::Failed` (clean re-executes), failure recording and base checks. A retried write fabricates its answer from the request in 28 `None` arms (`served_writes.rs`). Destroy removes worktrees before its intent exists and purges the session root before the run roots (T21).
- Target: one `RecordedWrite` engine over one `Change{request_id, verb, steps, done, end, answer}` shared by the tree and project aggregates. The `Done` record carries the answer, so a retry replays it. Each caller supplies `(site, verb, base etag, plan)`.
- Deletes: about 940 in daemon-api for an engine of about 250, about 150 of `None` arms, about 120 of init saga; net about 950.
- Rulings: T28, O2, AIP-155, AIP-154, U13, G12, D2's exception, 94/94b/98.
- Stored data: `ChangeIntended`/`StepApplied` gain an answer (additive); `SessionRemovalIntended` gains roots and typed steps (upcaster).
- Risk: medium; destructive paths.
- Test: one table over (kill point × End × caller plan): the retry's answer equals the first byte for byte and no step runs twice. A `Purges` fake failing on call k, for every k: the retry purges every root.

**F2. A write is restated in six vocabularies and its plan is recovered by recording an imperative run.** BY-SLICE. S14-1, S14-2, S14-3, S12-5, S21-1, S23-1.
- Evidence: `Change` → `Planned` (with merge rules, `recording.rs:27-66`) → `Shape` → `Intended`/`Step` → `Operation` (built twice) → expectation. `shape()` infers intent from file lists (a `.distilled.md` suffix, "several writes with no bases means a new skill"). The recorder's base is the last read while use cases decide on the first [8a-F2]. Preview is a `yes: bool` threaded through every removal; the daemon runs the use case twice and fakes an edit (appends a newline) to learn a path. Deps repeats the pattern: a recording `DepsFiles` fake (226 lines) captures an imperative pull, then the root re-asks git for each tree id.
- Target: a use case returns `Planned{step, answer, preview}` computed from one snapshot per request; `Operation` and the expectation are each one function of the step; preview is "return the plan"; apply is "execute this plan". `deps::plan(ask, lock, registry, closure) -> DepsPlan`, pure.
- Deletes: about 350 of `recording.rs`, about 450 of `writes.rs`, about 250 of preview plumbing, about 650 in the deps layers, about 230 of direct writers in the adapters; about 1,900 production, 1,100 test.
- Rulings: T28, T29, U3, U8, step 10c U4, 2026-11-18 evening (swap confirm).
- Stored data: none if `Step`'s wire shape is kept (a proto `oneof` is wire-compatible for the existing singular fields, S11-6).
- Risk: medium-high; 28 verbs.
- Test: for each verb, `plan(..)` returns a step equal to today's `shape(recorder.take())` (a golden table), then the right-hand side is deleted. Content that changes between first and second read yields a base equal to the first read's id.

**F3. Client processes write what the daemon writes.** BY-SLICE. S14-8, S15-6, S21-2, S21-5, S19-6, L5, T11.
- Evidence: `profile import/export`, `skill import/export`, `set_statusline` (production-dead), `util config-write`, bare `agent default`, init's pull and `bind_project` run in the CLI with no intent, base check or record; `lock.yaml` and `cache/bundles` have three writers, two bypassing the daemon's sequence (run start `hosted_oneshots.rs:179, 195`; CLI init `setup-cli/src/lib.rs:839`); the project id is minted client-side. The per-path sidecar lock (`operations.rs:583`) does not exclude a directory move from a child replace (S23-3).
- Target: read ports are read-only; `Operations` through the tree's sequence is the only writer; seven more served rows; run start submits `plan(PullMissing)`.
- Deletes: about 230 in library-cli, `in_process.rs`, `Pulling`/`InitPulls`/`DepsPuller`, `Mode::Missing`'s second writer, the sidecar lock directory; about 500.
- Rulings: rule 4, ruling 146, D2's exception. Stored data: imports gain a tree intent; `state/locks/` goes.
- Test: `ContentRepo` has no write method; two hosted runs start after `project clean` and exactly one sequence installs each tree.

**F4. The library-tree aggregate still carries its git-era half and decides on evidence it cannot check.** CHECKED (`observation_book` and the `RecordTreeObserved` handler have only test callers; production records `RecordTreeListed`). S11-3, S11-4, S11-5, S11-6, S11-7, S14-7, S07-3, T17.
- Evidence: `listed` (`aggregate.rs:842-863`) converts a listing into an observation with empty head and tree, so the `moved`, `Renamed`, `External` and `baseline` branches are dead in production; `HomeRepositoryMade` is applied as nothing; `dirty` and `resources` are one listing folded twice; `Step` is five `Option`s; two etag functions, one of which does not sort [20-F1]; a stale listing can overwrite a write's result (T17); `PurgeTrash.age_days` is the caller's clock; `FOREIGN_WRITERS` is a table of CLI verb strings. library-checkout returns early on `TreeInstalled` with "nothing records one yet", but `deps_writes.rs:717` records it, so a pull's intent stays `Pending` in the read model (S07-3).
- Target: one observation fact (the listing) with the `base_cause` it was scanned against, and the aggregate drops a stale one; a `Listing` value (sorted by construction, `under`, `etag`, `diff`) in `core/value`; `Step` as a sum; slot age from recorded times.
- Deletes: about 190 (dead observation path) + 150 (double fold and marshallers) + 60 (`Step`) + 80 (`Checks`/`judge`) + 120 (observer); about 600 production, and a large share of `aggregate.test.rs` (1,789).
- Rulings: git-free (2026-11-18), 2026-11-25 (the stream holds the content), L14 (decided on evidence; decision 4).
- Stored data: `TreeObserved` loses fields (reserve them); git-era streams need an upcaster or a re-baseline; `HomeRepositoryMade` joins the retired-types list.
- Test: baseline X=A; replace A→B; then a listing with the old base cause and X=A records no event. Trash of a directory holding `a/x` and `a-b/y` with exact bases is `Done`.

**F5. One configuration, four resolvers; doctor answers different questions than a run.** CHECKED (`from_texts` has exactly one caller, `auth-application/src/lib.rs:176`). S11-1, S13-3, S13-4, S13-5, S22-1, S22-2, S19-11, D5, D5b.
- Evidence: the run's loader (`library-application/src/config.rs:67-257`) applies the trust strip, home-only keys, env and `--config-set`; `from_texts` applies none and feeds doctor's credential check and AuthStatus; the daemon's `home_config.rs` passes an empty environment; `isolation.rs` re-parses the home text and swallows errors. `load` is called with seven different (environ, degraded, trusted) combinations and evaluates the graph three times. Doctor reads config four ways, is assembled on the client from three RPCs with rows spliced in by name, accepts `engine` only as a scalar (so the canonical map form counts as unbound), and parses claude's hook JSON itself. `agent show` resolves different profiles and a different MCP catalog than `run --agent`.
- Target: `resolve(Inputs{home, project, environ, config_set, project_trusted, degraded}, declared) -> Resolved{evaluated, held_back, notices}` in the config value crate, called by everyone. The rule: a doctor row is the run's own check called with the run's own loaded config; the daemon returns the whole report; `agent show` is `plan_launch(agent)` rendered.
- Deletes: about 330 of config loading, about 190 of auth-application, about 500 of doctor assembly and mirrors, about 60 of `agent show` paths; about 1,050.
- Rulings: 46, 142, 53, 64, 69, 79, D15, 2026-11-15, 2026-11-17. In flight: `affecting-gigantic-brunt` (credential verdict resolves env as a run does).
- Stored data: none. Risk: doctor output changes where it was wrong.
- Test: a table over (layers, trusted, env, agent): doctor's `ready` equals "the run's credential check passes"; `doctor.fail_rows().is_empty()` equals "`run --dry-run` is not refused".

**F6. A reference is a string re-parsed everywhere; "item kind" has nine tables; fragment and command are twins.** BY-SLICE. S12-1, S12-2, S12-3, S13-9, S13-10, S14-5, S14-6, S15-2, S15-5, S24-9, D10, D13.
- Evidence: eight hand splits at `#` in the library crate; two fetch-address parsers that already differ on `.git`; five resource-name parsers in library-api (the weak ones drop a remote's prefix, so an edit of `…/remotes/origin/bundles/demo/…` can hit the local bundle); fourteen more in library-cli; `parent_of` five times. One item schema is walked by three walkers with two strictness regimes; SKILL.md is parsed twice with different failure behaviour. Profile content is combined three times with three variable-precedence rules. Fragment and command verbs are written twice in library-application, library-api (about 270 lines of twins), library-cli (about 380 of 832 lines of `item.rs`) and the proto (10 RPCs that are 5).
- Target: typed `Reference`/`ResourceName` parsed once at the boundary; one `ItemKind` value (directory, collection, noun, proto enum); one `ItemSchema` per kind with `Mode{Refuse, Skip}`; one `Selection::combine` (later wins); verbs generic over kind.
- Deletes: about 320 + 280 + 90 (library crate), about 240 (library-application), about 760 (library-api), about 670 (library-cli); about 2,300 production. Unifying the proto messages removes about 2,000 proto lines per package (decision 5 scope).
- Rulings: OQ-4/5/6/9/16, T22, T27, owner 2026-11-28 (loadout tolerance), D12.
- Stored data: profiles on disk using legacy spellings and `bundle_items` need a config-generation step; variable precedence among sibling parents flips (decision 12).
- Test: for every accepted spelling, `parse(s).to_string()` is canonical and round-trips; one parameterised test per verb over `[fragment, command]`; `resolve(child with parents [a, b]) == combine(combine(a, b), own)`.

**F7. "Which container runtime and image" is decided six ways; half the mount planner is unwired; the env-arrival path is dead on the write side.** CHECKED (`ProjectMaps::of(Vec::new())` at `container_launcher.rs:148`; `check_source` has no caller; `hook_environment` has no caller). S22-3, S19-8, S16-2, S19-4, S16-5, S19-3.
- Evidence: launch gate, check, build, prune, release and probe each choose a runtime by their own rule, and ownership disagrees (podman at uid 0); image settings come from two input sets, so `container build` can build an image the child start does not look for; init offers `container-rootful` and docker-only setups that every launch refuses. `isolation.maps` is parsed and silently ignored at launch; `sources.rs` (187 lines, the refusal of system roots and engine sockets) is uncalled [15-F1]. `run-ports/src/hook.rs` keeps `hook_environment`, `Dial`, `parse_endpoint`, `BindPlan` and `CertNames` "for M10b"; the container launcher landed without them, but hooks still honour `CTXLOOM_ENDPOINT` on the read side.
- Target: one `container_host(machine, project, engine)` probed once per call; `MountPlan::of(input, rules, tree)` with the source check inside (or the map half deleted: decision 8); one hook transport.
- Deletes: about 160 (runtime choice), and either about 600 (maps deleted) or 0 (maps wired); about 330 + 150 (env arrival) subject to decision 7.
- Rulings: G8b, G10, OD-13, s4-Q3, container-children ruling 5 (a per-run socket and token, in flight on `headed-coconut`, which may want the arrival code back).
- Stored data: the `isolation.maps` config key.
- Test: with fake runtimes {docker answers, podman absent}, check, init's offered runtimes, build and the launch gate say the same word. `plan` with a map of `/run/user/1000` refuses `mount-exposes-engine-socket`.

**F8. Init is three layers with rules in the CLI; removal acts outside its own protocol.** BY-SLICE. S21-4, S22-6, S22-4, S07-2.
- Evidence: the CLI validates the engine, rewrites the daemon's runtime question, names remotes, binds the project and patches `pull` into the daemon's answer (`setup-cli/src/lib.rs:446-590, 831-842`). `reclaim-application/src/remove.rs:55-82` deletes worktrees before the destroy is accepted, then `destroy.rs:551-558` runs the `Worktrees` step only `if resumed`; one sweep row reads liveness three ways; a `--yes` purge classifies worktrees three times.
- Target: every init question is a need from the daemon's preview and the apply validates; removal is plan, aggregate accepts, then steps under F1's engine with worktrees first.
- Deletes: about 380 (init, CLI and `CliFault` variants), about 270 (removal).
- Rulings: 146, 128, 2026-11-19, 2026-11-12 (safe order), 98, 104. Stored data: removal step semantics.
- Test: off a terminal, `init --dry-run` lists every question the terminal flow would ask. A resume takes the lock between plan and apply: nothing on disk changed.

### Theme G. The API and its clients

**G1. The whole API exists twice.** CHECKED (`proto/ctxloom/v2/*.proto` is 9,329 lines against v1's 9,208 for the same four files). S17-1, S24-2.
- Evidence: v2 differs from v1 by enum prefixes, the service name and `Get*Response` wrappers; `daemon-proto/build.rs:309-489`, `bridge.rs` and `lifting.rs` re-encode every message on both ends and rewrite refusal type URLs; v1 is compiled twice and one output is unused. API messages are also stored: a held command's `Any` request, `PreparedLaunch.launch`, `DistillWritten.end`.
- Target: one API package. Stored shapes never embed API messages.
- Deletes: about 9,300 proto lines, about 600 Rust.
- Rulings: 2026-12-05 D23 ("v2 beside an unchanged v1", the `buf breaking` gate): decision 5.
- Stored data: held files need a format step; `LaunchPrepared` goes with A4.
- Test: a descriptor test asserting one `ctxloom.v*` service; a refusal round trip whose type URL is never rewritten.

**G2. Every RPC is written by hand in five places; `Api` is a partially constructible object.** BY-SLICE. S06-1, S08-7, S17-4, S15-8, S18-6, S04-13, S07-4, S07-5, L10.
- Evidence: `Calls` (one production implementor) has 42 hand-written `not_served` defaults and 66 wrappers, about 45 of them `Box::pin(async move { self.open()?; Api::x(self, request).await })`; `Api` has 22 `Option` ports and 19 builders, all set in production, with about 20 "this daemon has no X" arms; 30 hand gRPC handlers beside the macro that already does it; 38 RPCs hand-written in both `daemon-ports` and `daemon-client`; two `Served` tables in the CLIs with mirror macros in wiring; three enum-ask/enum-answer ports forcing 17 unreachable arms; admission, run scope and as-of are three hand tables keyed by RPC name in three crates, one already wrong.
- Target: one RPC table generated from the descriptors (method, request, response, admission class, deadline class, run-scoped, reads) producing the server dispatch, the port, the client and the fakes; `Api` built whole from non-optional ports.
- Deletes: about 900 (daemon-api), about 550 (grpc and client mirrors), about 750 (ports and client), about 250 (CLI tables), about 350 (wiring), about 280 (enum asks); about 3,000.
- Rulings: none pin the boilerplate. Stored data: none. Risk: low; test fakes are rewritten.
- Test: a compile-time table test that every RPC in the proto has exactly one row with an admission class and a deadline class; an `Api` built without a port does not compile.

**G3. Every refusal is written five to seven times and almost none is ever matched.** BY-SLICE. S08-5, S09-6, S02-5, S17-10, D11.
- Evidence: 26 `ApiRejection` variants each written five times (about 470 lines) and 41 library variants three times (about 620); outside the contract only six are matched. In the domains each refusal is a proto message, a rejection variant, a code arm, an args arm, a sample, a `TryFrom` arm and a `refuse!` arm: about 1,220 lines across five domains, plus about 300 in runs. Diagnostics cross the wire as flattened string pairs re-typed by guessing, in two drifted copies.
- Target: a refusal is a coded diagnostic on the wire (`ErrorInfo`: code plus typed args), produced generically; typed messages only for the handful a client branches on; domain rejections derived from the generated refusal message.
- Deletes: about 900 (contract), about 1,000 (domains), about 300 (runs), about 90 (flatteners), about 70 proto messages; about 2,300.
- Rulings: E5 (owner 2026-11-17, one typed message per decline): decision 5. 152, S11.
- Stored data: none (wire only); `Run.end_code` arg pairs keep their shape or upcast.
- Test: for every `Diagnostic` sample in the workspace, server-encode then client-decode yields the same code, args and exit class with no per-type table.

**G4. Two clients, three answer mappings, and no "unanswered".** BY-SLICE. S08-8, S17-2, S17-3.
- Evidence: `DaemonClient` and `GrpcSink` dial one listener with the same credentials; their answer-to-`Delivery` mappings differ on UNAUTHENTICATED (one keeps the record held, the other sets it aside for good) and one can never produce `Parked`; `RpcStatus` is defined four times; `Called::Unreachable` means dial failed, client timeout, transport error and server UNAVAILABLE, so a slow daemon is retried as absent (T14). `Client` and `Caller` each have their own retry, name resolver and project rule.
- Target: one client crate, one channel constructor, one `Status -> Answer` decoder, one `Answer -> Delivery`; `Unreachable` (nothing sent) versus `Unanswered` (sent, outcome unknown, retry only keyed calls).
- Deletes: about 300 of hook-sink-grpc, about 150 of mappings, about 300 of the second client; about 750.
- Rulings: rulings 35-37, 2026-11-08 item 9, OD-55. Stored data: none.
- Test: one table over (code, reason, typed refusal) → `Delivery` run by the fact path and the command path; a fake server that sleeps past the deadline sees exactly one request.

**G5. The frontends re-implement the daemon: a view round trip, five confirm flows, three surfaces per verb.** BY-SLICE. S15-1, S13-8, S15-3, S15-4, S15-7, S20-2, S20-3, S20-4, S20-5, S20-6, S20-7, S20-8, S06-5, D14b.
- Evidence: `library-cli/src/read_back.rs` (1,112 lines) rebuilds pre-daemon view structs from proto messages so the old renderer can run, filling unshipped fields with constants; `library-application/src/views.rs` keeps 32 `Serialize` derives nothing serializes. Preview/confirm/apply is written five ways; the editor round trip seven times, and it loses the edited text on a refused apply [17-F3]. "A close that takes children must be confirmed" is computed client-side from N reads in three frontends. `child_repurpose` is a three-command saga in the client. Each session verb is about 14 hand-written sites across clap, the TUI and MCP, with outcome sentences typed twice. The delivery word is parsed at five sites; names are resolved four ways; `top` re-implements the daemon's filter; `v1::Session` is joined by hand in two builders with different fields, and `TitlingOff` builds a library from disk inside reads.
- Target: text is a function of the served message; one client driver `apply_with_needs`; `CloseSession{validate_only}` answers needs and an etag as `DeleteSession` does; one verb table from which clap, the MCP tool list, the TUI effect and outcome message ids derive; one `SessionView` (a query over E2's model).
- Deletes: about 900 (read-back) + 300 (views) + 260 (confirm and editor) + 200 (client-decided rules) + 350 (verb boilerplate) + 270 (resolvers, delivery word, top) + 250 (session view); about 2,500.
- Rulings: 2026-11-17 (text prints short references), D10, D16, 153, 146.
- Stored data: none. Risk: CLI text is pinned line for line by tests; MCP output shape changes for agents.
- Test: golden text per noun from a proto fixture with no library-application type imported; preview a close of A (child B), launch C under B, apply with the old etag is refused.

**G6. "May this client use this daemon" is decided six ways.** BY-SLICE. S08-9, S18-4.
- Evidence: per-call offer negotiation; stamp equality in `reconcile` (though commit `0b1f6d981` says "stamp equality deleted"); `reconcile_session`; the hold's `newer(stamp)`; the give-up record's stamp; the discovery format. Hooks do none of the client-side checks.
- Target: `admit(daemon, offer, own_stamp) -> Use | ReplaceIfIdle | Refuse`, called once inside reach.
- Deletes: about 220. Rulings: M3, OD-3, OD-61/62, O3/O4, A1-A5. Stored data: `HeldCommand.stamp` unused.
- Test: a table over (stamps, offer, accepts, hosting): CLI, MCP, hook and flush get the same verdict.

**G7. Six tower wrappers and eight constructors for one admission pipeline.** BY-SLICE. S08-6. One `Front<S>` with `admit(headers, path)` and `decorate(response)`; deletes about 250 of 420 lines. Test: a table of (bearer, offer, path) → (status, echoed headers) run for both services and the coordinator.

### Theme H. Mechanical

**H1. 123 hand-written `Diagnostic` impls; no derive exists.** CHECKED (`grep 'impl.*Diagnostic for'` in non-test files: 123; `error.rs` files total 6,944 lines). S13-6, S12-4, S23-7, S16-9, S22-11, S20-11, S21-7, S19-10, S06-9, S01-12.
- Evidence: every variant is written four times (definition, `code()` arm, `args()` arm, sample); the code is always the kebab-case variant name and the arg name the field name. Irregularities a derive needs attributes for: a code chosen by a field, a computed `near` arg, the `detail` → `ext_err_txt` rename, nested causes, integer widening. `library-application::Notice` is also the system's notice bag: 21 variants are constructed only in other crates.
- Target: `#[derive(Diagnostic)]` in rust-support's `coded-diagnostic` with `#[code]`, `#[arg(rename)]`, `#[nested]`, `#[sample]`; each crate owns its own notices; a notice on the wire is a `Report`.
- Deletes: about 5,500 lines across about 45 crates (readers' counts: 750 + 750 + 740 + 900 + 660 + 840 + 1,100 less overlaps, plus the unlisted crates).
- Rulings: typed errors (D18). Stored data: none if codes and args stay byte-equal.
- Risk: low; the catalog test is the net.
- Test: a snapshot of `(code, args)` for every sample before and after; the existing catalog test unchanged.

**H2. Filesystem helpers, relative paths, walkers and etags are written per adapter with different semantics.** BY-SLICE. S23-2, S23-8, S21-8, S16-6, S17-9, D14c.
- Evidence (tables in S23-2): "read, or say absent" at 14 sites, three of which swallow permission errors; six plain-relative-path predicates, one accepting the empty path (so `cache-files` could remove the whole app directory [20-F8]); six walkers that differ on following links; two etag functions that differ on sorting; remove-and-prune written three times with three copies of the regression suite.
- Target: `Fs::read_opt`/`kind_opt` in rust-support; `RelPath` and `Segment` newtypes; one `tree_files` walker beside the one `Listing` (F4); `Fs::remove_file_pruning`, `Fs::put`.
- Deletes: about 500 production, 300 test. Stored data: none. Risk: the strict path rule rejects names lax ones accept.
- Test: one table-driven `RelPath::parse` test replaces six.

**H3. Ids, covers, keys and fact books are built by convention.** BY-SLICE. S01-8, S01-9, S05-13, S09-8, S03-10, D15.
- Evidence: session ids as `String` in half the types (with a `Skipped` path for the impossible state); nine copies of uuid-to-text; about 40 hand-built `Cover{domain, root, edition: None}`; idempotency keys by `format!` at each site (`RequestStop` in three key formats); the fact-book builder about twelve times; five identical "answered or dead-lettered" matches; other domains depend on `sessions` only for `root_of`.
- Target: a `stream-names` value crate (typed ids with `.cover()`, roots, keyed command and fact books); a `KeyedFact` trait beside each fact.
- Deletes: about 700. Stored data: none; keys must stay byte-identical (a golden test).

**H4. Test support is copied, not shared.** BY-SLICE (structure). Review section 4, S25-9, S16-8, S13-13, S22-12, S04-6, S05-12, S20-11.
- Evidence: about 60% of substantial duplication groups are test fixtures (3,887 duplicated test-support lines by the scan); `runs_scripts` 22 copies, `message_vars` 9; `Edge` has nine hand fakes; `DaemonApi` four in mcp-server alone; six `World` structs and eight deadline-and-sleep polls in the acceptance tests; fakes live in production source trees (`library-application/src/fakes.rs` 826, `run-ports/src/scripted.rs` 229); `setup-application`'s fake is `cfg(test)`-private, which is why surface-cli copies it; 43 `cfg(test-support)` gates woven through `serve.rs`; three event-to-JSON dumpers.
- Target: `domain-test-support`, a held-projection test-support feature, one `MemoryEdge`, one in-memory `DaemonApi`, one `acceptance-support` crate, one `Faults` port with a no-op production impl.
- Deletes: about 700 production (test switches and dumpers), about 5,000-7,000 test lines.

**H5. Dead code.** BY-SLICE (caller counts by grep over non-test files). Each slice's section 3 lists symbols; the larger ones:
- `runs-application`: `feeds.rs` whole, `ModelFact`, `Role`, `run_gate.rs`/`stamp.rs` (unless A7 wires them).
- `ctxloom-store-sqlite`: `SqliteStores` and the `ProjectStores` port serve only the test seed (about 130).
- `core_link.rs`: the "CLI command's core" mode (`Resume`, `CoreStores`, the `Option` projectors; about 170).
- `library-cli/src/lib.rs:495-559` (`SERVED_VERBS` tables, 65).
- `isolation-axes` `decide`/`Demand`/`Facts`/`Plan`; `daemon-proto` `with_unresolved_names`; `tasks_ports::Tasks::deferred`; the `credentials` crate (21 lines, one concrete caller); `auth-application` `status`/`Row`; `cache-files` `remove`; `config/evaluated.rs` `Effective`, `override_layers`.
- Total about 1,500 production lines not counted elsewhere.

**H6. Docs, comments and features describe superseded designs.** BY-SLICE. Each slice's section 4; S25-5, S25-6, S25-7, S26.
- Evidence: about 150 stale comments listed, clustered on turn-as-command, lock-based liveness, "another process commits", the hand-off file, the git-era library and Go provenance. Three whole feature files plus nine probe files (1,326 lines) are `@pending` Go-parity records that never run; about 20 scenarios pin the absence of a retired thing; aliases the features' own rule forbids (`--all`, `rm`/`ls`). `docs/architecture.md` states the `become_ready`-runs-once trap as design and cites `CRASH_WINDOW` that the code no longer uses. The numbered rulings have no definition list in the tree: root `CLAUDE.md` (6,922 lines, 211 ruling cites) was deleted by `ac7cdca52` and the planned `docs/decisions/rulings.md` was never written; the `D` ids collide across five families.
- Target: comments say what the code does; a ruling register restored from `git show ac7cdca52^:CLAUDE.md` with one id space; features state what ctxloom does.
- Deletes: about 1,700 feature lines and their steps (decision 11).

**H7. Upcasters: nothing stamps a version, registries are listed by hand, retired events are live variants.** BY-SLICE. S09-7, S24-10, S17-7, S04-10, S03-10.
- Evidence: `sessions/src/upcast.rs:36-40` treats every payload as version 0, so each step runs on every read for ever; the session upcaster is registered at four sites ("a new upcaster belongs in both"); `StopOrdered`, `SessionEnded` and `HomeRepositoryMade` are kept as enum variants with appliers; the hold's frozen types transform nothing (their revisions are wire subsets); snapshots are purged by a build-stamp side file; `migrate_feed_buffer` runs from application start-up.
- Target: a version stamp on the page; one registry constructor per domain; one "retired types" drop list; a snapshot carries its fold's version (ruled 2026-12-08: the proto package in the `Any`'s type URL).
- Deletes: about 330 (sessions), about 110 (snapshot purge), about 150 (hold; decision-free only if the owner agrees the frozen types exercise nothing). This item is the precondition for every stored-shape change above: runs, approvals, trust, library, projects and scheduler have no upcaster registry yet, so A1, A6, A8, B4, C1, F1 and F4 each need the first one of their domain.

**H8. Composition crates hold adapters, state machines and rules.** BY-SLICE. S18-8, S19-7, S05-10, S04-1, L1.
- Evidence: `ctxloom-wiring` is a driving adapter (`daemon/cli.rs` 781), an application state machine (`supervise.rs` 429) and rules; `ctxloom-compose` holds eight adapters (about 2,400 lines: `container_launcher.rs`, `frontend.rs`, `capture.rs`, `host_tree.rs`, …) and speaks in strings on the container lane; `ctxloom-daemon` holds a 220-line scanner adapter, the deps write plan and `failure_kind`.
- Target: root crates keep constructors. About 4,500 lines move; about 300 go.
- Test: an arch rule that root crates contain no `impl <port trait> for`.

**H9. Value types and observations are duplicated across proto packages.** BY-SLICE. S24-6, S24-7, S09-4.
- Evidence: `SessionRef`/`Requester`, four sealed-value shapes, four code-plus-args shapes, `PlanStale` three times; capture has 23 `RecordX`/`X` pairs with identical fields plus 20 `Log*` arms, handled by 20 near-identical handlers and 20 appliers that fold nothing (`sessions/src/aggregate.rs:607-945, 1168-1322`).
- Target: a `ctxloom.common.v1` package; one `Observed{oneof kind, extra}` used as fact, event and log entry, on a transcript stream of its own.
- Deletes: about 500 Rust and 800 proto for capture, about 20 messages of value types.
- Stored data: 23 event types upcast; moving the transcript off the session stream is a cross-stream change (decision 6). Risk: replay cost; defer the stream move.

## 3. The sequenced refactor plan

Ten stages. Each leaves `main` building and green behind the existing gates (`just lint`, the catalog test, the gherkin suites). Deleted-line figures are production Rust unless said, discounted for overlap between items, and good to plus or minus a third.

| Stage | What | Items | Deletes | Depends on | Risk |
|---|---|---|---|---|---|
| 0 | Sync and decide: fast-forward `main`, land or rebase the in-flight branches, restore the rulings register, take the decisions in section 4 | H6 (register) | 0 | nothing | none |
| 1 | Mechanical sweeps, no behaviour change | H1, H2, H3, H4, H5, H6, H7 (stamps and registries only) | about 8,500, plus 5,000-7,000 test lines and 1,700 feature lines | 0 | low |
| 2 | One API package | G1 | about 9,300 proto, 600 Rust | 0, decision 5 | medium (wire) |
| 3 | The engine core | B1, B2, B3, then A3 | about 1,800 | 1 | high (A3) |
| 4 | One launch | A1, A2, A4, A5, A6, A7, A8, B4 | about 3,800 | 3 for A3-dependent parts; 5a for A6 | high |
| 5 | The read side: (a) E1, E2; (b) E3, D1, E5, E6 | E1, E2, E3, D1, E5, E6 | about 3,000 (about 20,000 move in E6) | 1, decisions 2, 3, 13 | medium-high |
| 6 | Lifecycle, runtime and reach | D2, E4, D3, D4, D5, G6, G7 | about 2,600 | 5a | high (E4) |
| 7 | Delivery | C1, C2, C3, C4, C5, C6, G4 | about 2,400 | 4, 5a | medium-high |
| 8 | Recorded writes, library, config, containers | F1, F2, F3, F4, F5, F6, F7, F8 | about 7,000 | 1; F5 uses B2's declaration | medium-high |
| 9 | The API surface and thin frontends | G2, G3, G5, H8, H9 | about 7,000, plus 2,000-4,000 proto | 4 (A7), 8 | medium |

**Total:** about 37,000 of roughly 200,000 production Rust lines (about 18%), about 9,300 to 14,000 proto lines, and 10,000 to 15,000 test lines. About 25,000 more lines move to a truer home (E6, H8) without being deleted.

### Order within stages, and why

- **Stage 1 first, H1 first within it.** The derive touches every crate's error file; doing it before anything else removes the most lines for the least risk and ends a source of merge conflicts for every later stage. H7's version stamp and per-domain registry are groundwork: no later stored-shape change can land without them.
- **Stage 2 early and alone.** Every later stage edits protos; collapsing the mirror first halves that work. It touches every consumer of `daemon-proto`, so nothing else should be mid-flight.
- **Stage 3 before 4.** A3 (one-shots stream) needs B1's child host; A2's planner needs B2's engine declaration.
- **Stage 5a before A6, C4 and D2.** "Owed" as a projection query and "run ended, incarnation open" as a board answer need the one `Streams` model and snapshots.
- **Stage 8 is independent of 3-7** except that doctor (F5) wants B2's declared credentials.
- **Stage 9 last.** The RPC table and thin frontends are cheapest once the daemon owns the rules (A7, F3) and the write engine exists (F1).

### What can run in parallel

After stages 0-2, three tracks touch mostly different crates:

| Track | Stages | Crates |
|---|---|---|
| X (agents) | 3 → 4 → 7 | `engine-*`, `run-ports`, `run-launcher`, `run-application`, `runs`, `sessions`, `session-policies`, `daemon-application` (launch and feed), `mcp-server` |
| Y (daemon core) | 5 → 6 | `held-projection`, every read model, `daemon-api` (server, top, watch), `daemon-api-grpc`, `ctxloom-daemon`, `ctxloom-compose/src/daemon`, `ctxloom-wiring/src/daemon`, `liveness` |
| Z (library) | 8 | `library*`, `deps*`, `content-fs`, `config-files`, `setup-*`, `doctor-checks`, `auth-application`, `container-*`, `isolation-*`, `library-cli`, `deps-cli`, `setup-cli` |

Conflict points between tracks, and the rule for each:

- **X and Y both edit `daemon-application/src/daemon.rs` and `daemon-board`.** Y lands 5a (E1, E2) first; X's A1-A5 may proceed in parallel with it because they change launch code, not the fold contract; X's A6, C4 and C5 wait for 5a.
- **X and Y both touch liveness** (A5's holder, D1's one answer). Decision 2 settles the model before either starts; D1 lands in Y, A5 in X against that model.
- **Z's F3 (run start pulls through the daemon's sequence) touches `hosted_oneshots.rs`**, which X's A4 rewrites. F3's run-start part waits for A4.
- **Inside stage 1** every item is parallel with every other except H1, which goes first.
- **Stage 9's G2** (RPC table) conflicts with everything that adds or removes an RPC; it runs when X, Y and Z are quiet.

### Stage gates (what "green" means at each)

- Stage 1: the before-and-after snapshot of every diagnostic's `(code, args)` is identical; no test changes meaning.
- Stage 2: one served package; a held file written before the stage still flushes.
- Stages 3-4: the launch table test (A2), the host table test (A4), the end table test (A6) and an old store that holds `ChildLaunched` events loads and lists its children.
- Stage 5: the per-model `[good, good, undecodable]` test; no `SETTLE`, no `POLL`, no lock probe on a read path.
- Stage 6: the admit-versus-stop test (D2) and the one-worker-runtime test (E4).
- Stage 7: the delivery table (C1); a 1,000-turn history plans zero sends (C4).
- Stage 8: the write-engine kill-point table (F1); doctor equals dry-run (F5).
- Stage 9: every RPC has one table row; frontends build without `library-application`, `setup-application` or `deps-application`.

## 4. Owner decisions the plan needs

Each stands alone. The recommendation is mine; none has been put to the owner.

**1. Which tree does the refactor start from?**
- Situation: this plan read local `main` at 314589320. `origin/main` is 112 commits ahead (daemon-wedge fixes, lease liveness in memory, container host ports, an engine-neutral terminal-wake port, resume as the engine's word, HOME is the real HOME). Eight branches hold unmerged work on the plan's collision surface: `freezable-spotty-paver` (`AgentLaunched`, ownerless hosting, claude stdin writer, `launch_run` by root), `scarce-uninvited-negative` (read-model locks), `blooming-wrinkly-dagger` (delivery keyed by run, `SessionReopened` in pending-messages), `unvalued-unfrosted-upswing` (session standing from recorded facts), `gentile-sulphuric-bolt` (the server holds the instance lock), `headed-coconut` (per-run socket and token), `affecting-gigantic-brunt` (credential verdict), `stainable-bondless-kennel` (`top` renamed `deck`).
- Options: (a) land or close each in-flight branch, fast-forward, then start stage 1 and re-verify cited sites as each stage begins; (b) start stage 1 now on local `main` and rebase; (c) freeze the branches and fold their intent into this plan's stages.
- Costs: (a) delays the start by however long the branches take, but several of them are this plan's items already half done (A1, A4, B1, C1, D1, D3); (b) guarantees conflicts in H1, which touches every crate; (c) throws away tested work.
- Recommendation: (a). Treat `freezable-spotty-paver` as the first slice of stage 4, `blooming-wrinkly-dagger` as the first of stage 7, `unvalued-unfrosted-upswing` and `scarce-uninvited-negative` as input to stage 5, `gentile-sulphuric-bolt` as the first of D3. Stage 1 can start as soon as `main` is fast-forwarded.

**2. What is the one liveness truth?**
- Situation: liveness is read seven ways. Rulings 85/86/92 say state comes from the session lock. P5 (2026-11-27) made leases facts on the run stream. `origin/main` `9612300f8` (2026-12-07) makes lease liveness in-memory state, never an event. The aggregate exempts `daemon:` holders from the lease alarm, so a daemon-held run whose host died is never ended. The features pin both the lock and the lease.
- Options: (a) the run stream is the truth: a run is live while it is enqueued and not ended; a frontend's renewals stay in memory (as `9612300f8` has it) and only their lapse is recorded, as `RunEnded`; a daemon-held run is ended by one "daemon started, start id N" fact; the lock file is a frontend's mutual exclusion only and no read path probes it. (b) Keep lease events as facts (P5 as written). (c) Keep the lock as the read-side truth and fix the probe to be shared-mode.
- Costs: (a) a frontend killed with SIGKILL reads live until its lease period passes, and P5's lease events become retired stored shapes; (b) keeps renewals in the store for ever, which `9612300f8` just removed; (c) is the bandaid the review names, and keeps `SETTLE`.
- Recommendation: (a).

**3. May `Held` become a single-driver snapshot, and how far does the runtime change go?**
- Situation: three rulings pin today's shape: S32/T16 (the kernel and `CatchUp` both drive a model), 2026-11-29 (one lock at a time), 2026-11-30 (the "behind" warning). Their stated reason, commits by another process, does not exist under rule 4. Projector persistence D1-D11 (ruled, not built) moves projectors to bus-served subscriptions and deletes the gap fill. The bug review's T3, T4, T9 and T16 all sit here.
- Options: (a) in-memory snapshot swap now, with the `Model` contract (const sources, infallible two-phase apply) designed to be the one D1-D11 will persist; use cases become synchronous over ports; one kernel entry. (b) Go straight to D1-D11 on the bus. (c) The larger "kernel as one actor with an inbox" model (S04-4). (d) Keep the locks and finish `scarce-uninvited-negative`.
- Costs: (a) needs angzarr's inline dispatch to be the only driver (unverified) and costs a clone per fold; (b) is the biggest change and blocks stage 5 on angzarr work; (c) is the cleanest end state and the highest risk; (d) leaves a reader able to stall a fold.
- Recommendation: (a) now, with (b) as its successor and (c) reconsidered after D1-D11.

**4. Does the aggregate keep judging on evidence, and who gathers it?**
- Situation: rulings 53 and 73a-h pin "pre-launch checks are judged by the run's enqueue on evidence, in a fixed refusal order"; L14 pins the same for library-tree. In practice the evidence is client-built (L4): `LaunchChild.trust` and `delegation_limit`, `GrantTrust`'s two etags, `RemoveSession.evidence`, `PurgeTrash.age_days`, `EnqueueRun`'s seven evidence fields. `launchable` reads no aggregate state, and the daemon-side stamp (`RunGate`) is built and unwired.
- Options: (a) keep "judged by decide", but only the daemon's planner and stamp may fill evidence; delete every client-supplied evidence field. (b) Move pre-launch validation into the planner and leave the aggregate refusing only what depends on its own state. (c) Leave as is.
- Costs: (a) keeps the rulings' letter and their refusal order with the smallest change; (b) deletes about 300 more lines in `runs` and removes a triple-written refusal vocabulary, but reverses the rulings; (c) keeps a forgeable trust decision.
- Recommendation: (a) for launch and trust; (b) for library-tree's `plan_rejection` and `tree_reads`, which are pass-through codes the aggregate cannot check at all.

**5. One API package, and refusals as coded diagnostics?**
- Situation: 2026-12-05 (D23) ruled that a break lands as `ctxloom.v2` beside an unchanged v1, under a `buf breaking` gate. The result is a 9,329-line hand-kept mirror plus a bridge that re-encodes every message. Separately, E5 (2026-11-17) rules one typed message per decline; the contract holds 67 refusal variants written three to five times each and six are ever matched.
- Options for the package: (a) collapse to one package (v2's names), keep `buf breaking` from that point; (b) keep both but generate v2 from a rename table; (c) keep the mirror. For refusals: (i) `ErrorInfo` code plus typed args for all, typed messages only for the six a client branches on; (ii) keep E5.
- Costs: (a) breaks any v1-only client (the editor client offers v1 only) and needs a held-file format step; (b) keeps two packages on the wire for no reader; (i) reverses E5 and needs a package bump, which (a) already is.
- Recommendation: (a) and (i), in the same stage, since prototype mode governs APIs and both are one wire break.

**6. How do stored shapes move across streams?**
- Situation: the 2026-12-04 ruling requires an upcaster for every broken stored shape. A tidemark upcaster lifts one event in place; it cannot move `ChildLaunched` from the owner's stream to the child's, the hook transcript off the session stream, or title state onto a purpose run. Only sessions has an upcaster registry; six domains would need their first.
- Options: (a) dual fold: the new model also folds the legacy event where it lies (a legacy `ChildLaunched` on an owner feeds the children index and serves as the launch record for children minted before the change), with the code path deleted before release as the ruling expects; (b) a one-time store migration under the `store-migrations` marker that rewrites streams; (c) accept loss for these shapes.
- Costs: (a) keeps a small legacy reader per moved fact and needs a test over an old store; (b) is a rewrite of the event store, against the sequence-gated design; (c) breaks the ruling.
- Recommendation: (a), and defer the transcript's stream move (H9) until snapshots make its replay cost moot. Also decide whether the hold's frozen types (S17-7), which transform nothing, are worth keeping as a tidemark exercise; I would keep the format byte and drop the types.

**7. The run-scoped gate and the env-named hook arrival: wire or delete?**
- Situation: the run-scoped service (`RunScope`, `RunGated`, `run_service`, `RunGate`) is built and tested and has no production caller. The env-named arrival (`hook_environment`, `Dial`, `BindPlan`, `CertNames`) is dead on the write side but hooks still honour `CTXLOOM_ENDPOINT`. Container-children ruling 5 (2026-12-05) brings back a per-run socket and token for every run, and `headed-coconut` is building it (5 commits, 106 behind).
- Options: (a) fold the run gate into one `Front` parameterised by principal and wire it as part of `headed-coconut`; delete the old arrival code and let `headed-coconut` add what it needs against `local-record`; (b) delete both now; (c) leave both.
- Costs: (a) depends on `headed-coconut` landing; (b) loses the stamp set A7 needs; (c) keeps about 600 lines nobody runs.
- Recommendation: (a).

**8. User mount maps: wire or delete?**
- Situation: `isolation.maps` is parsed and never reaches a launch; the launcher passes an empty map list. The source refusal (`check_source`: system roots, engine sockets) is uncalled, so wiring maps today would let a map expose the container engine's socket. `docs/config/project-data.md` quotes the owner: "if the user wants to use an ex-repo containerfile/dockerfile or mapping, they can".
- Options: (a) wire maps through one `MountPlan::of` that runs the source check on every source; (b) delete the map half (about 600 lines) until the feature is wanted.
- Costs: (a) is small but ships a security-relevant path that needs its test first; (b) drops a documented config key.
- Recommendation: (a), test first.

**9. Does an ownerless one-shot get the child deny list, and does an agent-less run honour `runtime.use`?**
- Situation: the 2026-12-02 ruling denied a hosted child its engine's own SendMessage, Agent and task tools, and said terminals and one-shots keep them. Today's ruling says one-shots use the same launch code as children, and names the skipped deny list as the defect. Separately, an agent-less run always plans runtime `host` because `axes` misreads the config (S13-2); fixing it changes behaviour.
- Options: deny list by data (a) for every daemon-hosted conversation, one-shots included; (b) only when the session has an owner. Runtime: (c) agent-less runs honour `runtime.use`; (d) keep `host`.
- Costs: (a) changes what a one-shot's engine can do; (b) keeps a mode switch in the one planner; (c) makes agent-less runs contained where the config says so.
- Recommendation: (a) and (c).

**10. Does the daemon own the terminal wake?**
- Situation: the 2026-11-18 ruling has the session's MCP server post the wake. That made the MCP process a delivery state machine (`Waker`), which T14 shows can strand a wake for good. `origin/main` adds an engine-neutral terminal-wake port (`3b3f384c0`), which this plan did not read.
- Options: (a) the daemon decides and records the wake and times its disarm; the poster only posts; (b) keep the client machine and add the reconcile-on-every-signal fix from T14.
- Costs: (a) needs the daemon to reach the poster (it already holds the watch stream) and changes the issuer of `WakeIssued`; (b) keeps 520 lines and a second fold of session state.
- Recommendation: (a), designed against `3b3f384c0`.

**11. What is a feature file for?**
- Situation: `docs/plans/ctxloom-features.md` says a spec states what ctxloom does and no spec asserts a retired name is gone. The tree has 1,326 lines of `@pending` Go-parity features that never run, about 20 scenarios pinning the absence of retired things, about 900 comment lines citing rulings and Go symbols, and aliases (`--all`, `rm`/`ls`) the features' own rule forbids. A lint (`gherkin_lint.test.rs`, 559 lines) keeps the pending text byte-equal to Go's.
- Options: (a) delete the pending features, the absence scenarios and the aliases; move pending intent to the task log; (b) keep them as the parity record.
- Costs: (a) loses the Go parity record (Go was retired 2026-11-30); (b) keeps a spec that contradicts itself.
- Recommendation: (a).

**12. Canonical reference spellings and one precedence rule?**
- Situation: profiles on disk may use legacy reference spellings (`ctxloom:local@bundles/x`, `:fragments/`, a fetch address as a reference) and the `bundle_items` key. Profile variables resolve first-parent-wins in one combiner and later-wins in the other two. Config generations still read from generation 7.
- Options: (a) one canonical spelling, a config-generation step that rewrites the legacy ones at read, later-wins everywhere, and raise the oldest generation read; (b) keep parsing every spelling.
- Costs: (a) is a visible behaviour change for sibling-parent variables and needs the rewrite step; (b) keeps three grammars and the bug where a remote's prefix is dropped.
- Recommendation: (a).

**13. A `core/value` ring in `arch-rules.toml`?**
- Situation: adapters may see only ports, so about 3,700 lines of pure rules live in ports crates, two domain crates are re-exported through `run-ports` to pass the lint, and three rule libraries sit in the read-model ring.
- Options: (a) add `core/value` (pure data and functions; no trait an adapter implements; no I/O), allowed to every ring including adapters; (b) a named allow-list class without moving crates; (c) leave.
- Costs: (a) moves about 20,000 lines and renames crates; (b) fixes the lint dodge and leaves the ring names untrue.
- Recommendation: (a), done as pure moves in stage 5b.

**14. Restore the rulings register?**
- Situation: code comments cite about 250 ruling ids. The numbered rulings and the OD family have no definition in the tree: they were in root `CLAUDE.md`, deleted by `ac7cdca52` on 2026-12-03; the planned `docs/decisions/rulings.md` was never written. The `D` prefix is used by five families, so `D28`, `D26` and `D10` each mean two or three things. At least twelve rulings conflict with later ones or with code (S26 section B).
- Options: (a) rebuild `docs/decisions/rulings.md` from `git show ac7cdca52^:CLAUDE.md` and the `.plan` files, one id space, each marked live, narrowed or superseded; then strip superseded ids from comments in stage 1; (b) drop ruling ids from code and keep only the six rules.
- Costs: (a) is a day of editorial work and makes every later "does this keep ruling N" question answerable; (b) loses why shapes exist.
- Recommendation: (a), in stage 0. This plan's "rulings touched" lines are only as good as the comments they were read from.

## 5. The coverage ledger

**Production Rust: every file of every crate was assigned and reported read in full**, except as listed under "Not read" below. Slices and their line counts (production lines, as each reader reported):

| Slice | Crates or files | Lines | Status |
|---|---|---|---|
| S01 | run-application, run-launcher, runs-application | about 9,400 | read in full; `run-launcher/src/fakes.rs` (1,181) read with lines cut at 150 columns |
| S02 | engine-claude, engine-opencode, engine-mock, host-launcher, engine-test-support, agent-feed-port, runs | about 9,000 | read in full; `engine-opencode/src/plugin.js` (306, JavaScript) not read |
| S03 | daemon-application, session-policies, sessions-application, scheduler-loop, held-projection | about 8,500 | read in full |
| S04 | ctxloom-daemon: serve, lib, heartbeat, scheduling, snapshots, edge_dispatch, probes; compose `daemon/runtime.rs` | 4,168 | read in full |
| S05 | ctxloom-daemon (the rest), embedded-edge, ctxloom-store-sqlite | 5,578 | read in full |
| S06 | daemon-api, serving half (20 files) | 6,405 | read in full |
| S07 | daemon-api, write half (16 files) | about 6,000 | read in full |
| S08 | daemon-api-grpc, hook-listener, daemon-api-client, daemon-api-contract, run-control, hook-relay, client-args | about 9,300 | read in full |
| S09 | core/domain except runs and library-tree | about 9,500 | read in full; four refusal/rejection files read with comments stripped; `env-template` with lines cut at 150 columns |
| S10 | read models except library and held-projection | about 8,200 | read in full |
| S11 | read-model/library config half; library-tree | about 7,700 | read in full |
| S12 | read-model/library content half and `write/` | 6,736 | read in full |
| S13 | library-application, non-write files | 8,984 | read in full |
| S14 | library-application `write/` (18 files), library-api | about 11,400 | read in full; `write/views.rs` code lines only |
| S15 | library-cli, deps-cli | about 9,300 | read in full |
| S16 | run-ports, isolation-ports, deps-, scheduler-, session-, surface-, tasks-ports | about 9,700 | read in full |
| S17 | daemon-client, hook-sink-grpc, fact-spool, liveness, session-files, core/wire, daemon-ports, ctxloom-ports | about 7,100 | read in full |
| S18 | compose `daemon/`, ctxloom-wiring | 8,421 | read in full |
| S19 | compose outside `daemon/`, bin/ctxloom, bin/stub-companion | about 6,800 | read in full; `store_verb.rs` (88, test-support) lines 1-39 from a preview |
| S20 | session-cli, mcp-server, hook-cli, run-cli, ctxloom-cli, ctxloom-presentation | about 10,000 | read in full |
| S21 | setup-cli, key-cli, container-cli, surface-cli, deps-application, deps-files | about 8,760 | read in full; `deps-application/src/fakes.rs` (937, test-support) outline only |
| S22 | setup-, doctor-, init-, auth-, reclaim-, container-, isolation-, sealing-application; setup-api, surface-api, isolation-api; container-runtime | about 10,200 | read in full; `setup-application/src/fakes.rs` (466, `cfg(test)`) first 60 lines |
| S23 | content-fs, surface-files, remote-git, worktree-git, forge-github, config-files, ctxloom-sealing, taskloom-cli-client, cache-files, editor-process, thread-cpu, companion-probe, credentials, git-cli | about 9,000 | read in full; `editor-process/src/error.rs` lines 72-90 (samples list) not read |

**Protos (S24):** every file under `proto/ctxloom/{sessions,runs,approvals,trust,settings,library}/v1` and `proto/ctxloom/v1/{daemon,needs,launch,held,discovery,give_up}.proto` and `proto/io/angzarr/**` read in full. **Not read end to end:** `proto/ctxloom/v1/library.proto` (5,546 lines: header read, the rest surveyed by message list and by diffs of eight twin pairs); `proto/ctxloom/v2/*` (9,329 lines: read as a diff against v1 only).

**Docs:** `docs/architecture.md` and `docs/clients.md` read in full (S24); `README.md`, `docs/cli-output.md`, `docs/config/project-data.md`, `docs/reviews/2026-11-06-vocabulary.md` read in full (S25); the other docs skimmed by headings and targeted sections; `docs/decisions/daemon-night-20261110.md` by every entry's heading and first 330 characters. There is no root `CLAUDE.md` in the tree (deleted 2026-12-03; `CLAUDE.md.bak` was not read).

**Features (S25):** the tree is 20,125 lines, not the 13,000 first counted. Prose, comments, Rule and Scenario titles were read for about 35 files; description and titles only for about 20; first lines and titles only for about 25 (deps, search, remote, command, fragment, skill, the probes, eleven journeys). **No step body or table was read line by line.** Items resting on feature text say so.

**Rulings (S26):** all 1,192 commit subjects on local `main` read; bodies in full for commits 1-450, cut at 13 lines for 451-670 and at 9 lines for 671-1192. Ruling meanings marked "(sampled)" in Appendix A rest on one or two code comments each. The deleted root `CLAUDE.md` was read by headings and counts only.

**Not read, said plainly:**

- **Tests.** The brief asked for tests to be read where they reveal intent. In practice almost no `*.test.rs` body was read by any slice; test files were consulted by name, size and grep. Claims of the form "no production caller" and "tests only" rest on grep over non-test files, not on a build. The acceptance-test code (55,460 lines) was surveyed by structure only.
- **`origin/main`'s 112 commits** past 314589320, and every in-flight branch, beyond S26's commit-subject survey of them.
- **angzarr and rust-support**, except short excerpts (`app.rs`, `sqlite.rs`, `local-instance`). Every claim that leans on the kernel's inline dispatch, `CatchUp` or `Edge::handle` internals is INFERRED.
- **The duplication scan** (`reprise-2026-12-08.json`) was queried by me for totals by role and by a few readers for their crates; group ids in this plan are mostly taken from the morning review's triage, not re-derived.
- **`.plan/*.design.md` and `.plan/*.plan.md`** beyond targeted excerpts by S26.
- **My own re-checks** were greps and short reads at the sites marked CHECKED in section 2 (launch facts on `main`, `drive_turn` callers, `RunGate` and `run_service` callers, `from_texts` callers, `hook_environment`, `ProjectMaps::of`, `check_source`, `ends_hosted`, the `TreeInstalled` early return, the acknowledge path, `SETTLE`/`POLL`/`MIN_WORKERS`, the v1/v2 proto sizes, the `Diagnostic` impl count, and `main` versus `origin/main`). I did not re-read function bodies behind the BY-SLICE items.

## Appendix B. Reader brief (the instructions every slice reader was given)

You are one of about 26 parallel slice readers for a planned ELEGANT REWRITE of ctxloom, a working Rust system (hexagonal, CQRS/event-sourced on the angzarr framework) at `/home/babbitt/workspace/ctxloom/ctxloom/main`. The owner says: "we're largely working, but there's probably cruft in here." The goal is a target design that is smaller, has ONE way to do each thing, and makes the current classes of bug impossible by construction. Your slice is named in your prompt.

### Hard rules

- READ-ONLY. Edit, create and delete NO files (no notes files either: your final message is your report). Commit nothing.
- Run NO `ctxloom` or `ctxloom-daemon` binary, no `cargo`, no `just`, no builds, no tests. git (read commands), grep, wc, cat, sed -n, jq are fine.
- Read every production `.rs` file of your slice END TO END, function bodies included (tests live in `*.test.rs` / `*_test*.rs` files and `tests/` directories; production is everything else). Do not conclude from signatures, names or grep hits. Read a slice's tests where they reveal intent, a workaround or a pinned oddity (skim the rest). Where a finding's path leaves your slice, follow it far enough to be sure, and say which part you did not read.
- Do not delegate; you are the reader.

### Inputs to build on, not re-derive

- `.plan/fable-review-2026-12-08.md`: this morning's bug review. Read its sections 2, 3 and 5 (lines 280-387) and the Appendix A slice notes for your crates (`grep -n '^### Slice' .plan/fable-review-2026-12-08.md`). Cite its ids (T6, D8, L3, [13-F1] ...) instead of restating them; ADD what it missed, and say where its finding points at a missing concept.
- `.plan/concurrency-limits-inventory-2026-12-08.md`: limits, sleeps and retries that only lower the odds.
- `ctxloom/crushing-uncommon-coleslaw/reprise-2026-12-08.json` (duplication scan; query with jq for your crates if useful).
- `docs/architecture.md` (the six message-flow rules, rule 6 and the AgentFeed port, the outbox, lifecycle, admission, typed errors).
- Owner rulings: comments and commit bodies cite "ruling N", "owner ruling", "D14c", "rule 6" and the like. Note every ruling your code cites and what shape it pins; `git log --format='%h %s%n%b' -- <path>` shows why a shape exists.

### The exemplar of what to find (from today)

Two launch facts did the same job and diverged. `ChildLaunched` sat on the OWNER's stream, carrying the child's launch inputs; its apply pushed onto the owner's children list. An ownerless one-shot then needed `OwnLaunched` on its own stream, a wrapper to avoid becoming its own child. Underneath, one-shots and hosted children had two separate launch planners (run-application `one_shot.rs` + engine-claude `drive.rs` `drive_turn`, versus daemon-application `plan_child` + engine-claude `child.rs` `ChildEngine`), so one-shots silently skipped the child deny list (`CHILD_DENIED`). Claude was driven two ways (a long-lived stream-json child versus a `-p` turn-as-command with `--resume`), and a stale module doc still described the other one. The owner's ruling: ONE `AgentLaunched` fact on the launched session's own stream, with data (an optional owner, the plan inputs) saying child versus one-shot; ONE launch planner; ONE process model (streaming); the owner's children list is DERIVED.

Find every other instance of that pattern in your slice:

- two things that are really one (duplicated facts, commands, messages, types, state machines, planners, resolvers, parsers, key builders);
- facts recorded on the wrong aggregate, or data living on the wrong stream or wrong layer, and the special cases that exist because of it;
- workarounds that encode a missing concept (wrappers, flags, re-checks, "unless", "legacy", "for now", `Option` fields that mean "the other mode");
- parallel resolvers (config, credential and env, home and path, liveness, delivery, approvals; the CLI and the daemon each implementing a rule);
- engine-specific knowledge outside the engine adapters, and engine-neutral plumbing duplicated inside them;
- read models that are not read models; ports crates holding rules; root/composition crates holding state machines or adapters; the client supplying evidence the aggregate decides on;
- concurrency dodges that point at a structural flaw (blocking-pool coupling, std Mutex held across I/O, O(history) catch-up, lost wake-ups covered by re-checks, sleeps and polls);
- dead code, retired paths still present, features or flags or enum variants or trait methods with one caller or none, `#[allow(dead_code)]`, compatibility shims;
- error and diagnostic boilerplate a macro or derive would cover (count the lines);
- test fixtures duplicated where a shared test-support crate is missing;
- stale docs and comments that describe a superseded design.

### Report format (your final message; at most about 2,500 words; dense, no preamble)

1. **Concept map** (10 lines at most): the few real concepts in this slice, and for domain or proto slices which aggregate/stream owns which fact.
2. **Cruft items**, ranked by value, each as:
   - `ID` (your slice number, then a counter, e.g. `S07-3`), a one-line title, and VERIFIED (you read every site end to end) or INFERRED (name the unread step).
   - Evidence: sites as `path:line` (path from the repository root), and the lesson or workaround the code encodes.
   - Target shape: the one concept, stated plainly.
   - Deletes: what goes, with an estimated production line count (and test lines if notable).
   - Rulings touched (as cited in code or commits), stored-data impact (which events, proto messages, files on disk change shape; "none" if none), risk, and a one-or-two-line design-by-test sketch of the test that would prove the new shape.
3. **Dead code and one-caller list**: terse `path:line symbol: why`.
4. **Stale docs/comments**: terse `path:line: says X, code does Y`.
5. **Rulings cited** in this slice: `ruling id or date: what it pins: where cited`.
6. **Coverage ledger**: every production file you read in full with its line count; any file skimmed or not reached, said plainly.

Be concrete and honest: a short list of real items beats a long list of maybes. Say "nothing found" for a category that has nothing.

## Appendix A. Slice reader notes (verbatim, as reported; the plan above cites them by id)


---

### S04 report: daemon composition root, first half

#### 1. Concept map

- **Lifecycle**: Starting, Serving, Draining, Stopping, plus admission. It has no owner; it is spread over `Round` booleans, `run()` locals, `Staying`, the launcher's hand-over fields and daemon-api's `open`/`stop_daemon`.
- **Round loop** (`run`): poll or wake, then `Daemon::tick`. It is the only driver of launches, feeding, lease renewal and catch-up.
- **Exit sequence** (`serve` 243-291): a hand-ordered release of every store holder (ruling 131), with four timeouts.
- **Composition**: about 25 small adapters and closures binding ports to `fs`/`home`/`temp`/`env`.
- **Liveness**: heartbeat plus the loop thread's CPU time, judged on a side thread. **Readiness**: the health service status, the probes, the `up` flag and the start-up warning.
- **Scheduler**: a second loop with its own wake and poll over the `scheduler-due` fold.
- **Snapshot purge**: a build-stamp file beside the store, standing in for a fold version.
- **Test switches**: 43 `cfg(test-support)` gates woven through `serve.rs`.
- No aggregate lives here; nothing in this slice is a stored fact except the `snapshot_build` file and the discovery file.

#### 2. Cruft items

##### S04-1. One `Lifecycle` with one admission gate (extends T6, L1, 1-F1, 1-F5). VERIFIED in `serve.rs`; daemon-api and daemon-application sides read in excerpts.

Every non-construction piece of state or rule in `serve.rs` (paths below are `crates/root/daemon/ctxloom-daemon/src/serve.rs` unless said):

| State or rule | Site | Belongs in |
|---|---|---|
| Phase, from `Round.{up, drain, leaving}` | 2125-2147, 2384-2396 | `Lifecycle` enum in daemon-application |
| The same again as `run()` locals `stopping`, `handing_over`, `leaving`, `staying.plain` | 1760-1763 | deleted: they are the phase |
| The same a third time: `Daemon.handing_over` | `daemon-application/src/daemon.rs:298, 770, 1304` | deleted |
| Admission: `open()` checks only `draining()`; `creating()` adds `home_gone`; `stop_daemon` is check-then-act | `daemon-api/src/server.rs:1726-1786` | `Lifecycle::admit()` returning a guard |
| Stop request `Round.stop: Option<bool>`, `take_stop` | 2132, 2258, 2358-2366 | a `Lifecycle` transition |
| `ends_hosted` (the admitted bandaid) | 1729-1731, 1786 | deleted |
| `drain_begins` | 1735 | deleted (a transition is idempotent) |
| Drain deadline: `drain_at`/`drain_ends`/`Period`/`drain_period`/`hand_over_left` | 2141-2158, 2265-2313 | `Lifecycle::Draining { asked, ends }` |
| Stay policy: `Staying`, `stays_for`, `FRONTENDS_GRACE` | 1705-1715, 1937-2065 | `Lifecycle` policy; the telling and stopping of frontends stays with the launcher |
| Idle policy: `quiet_since`, `keeps_running`, the `live_run_count` re-arm | 1756, 1720, 1868-1887 | `Lifecycle` |
| `why_it_exits`/`Advertised`: three file polls per round | 2501-2541 | a driven port `Standing::lost() -> Option<Why>`, adapter over `DaemonFiles` |
| `Readiness` (closure wrapper), `become_ready`, `begin_leaving` | 370-423, 1126-1153, 2251 | a driven port `Announce(Phase)`; the health adapter maps phase to status |
| `started_up_again`, `start_up` warning mutex | 1167-1186, 2111 | `Lifecycle::Serving { degraded }` |
| `projections_behind` | 2115, 2416-2421 | not lifecycle: a read over `Projectors`, bolted onto `Hosting` |
| `Hosting::hosted()`: a join of round snapshot, board and index | 2321-2346 | a daemon-api query |
| `Locks` (lock-state probing) | 2439-2470 | T2/D3: session state is a folded fact; the adapter goes |
| Exit sequence and joins | 243-291, 560-602 | a `Holders` registry in the root: each spawn registers a joinable; exit is "close admission, join all, close store" |
| `Pumps` | 2727-2762 | S04-4 |

- **Lesson encoded.** Each layer re-derives "are we leaving" from the layer below one round late. The loop syncs them by polling (`period != launcher.hand_over_period()`, 1979), and readiness is flipped by a once-flag (1825).
- **Target.** `Lifecycle` in daemon-application: one mutex-guarded enum. `admit()` returns an RAII `Admitted` that counts in-flight creates. `stop(plain)` is refused under the same lock while admitted or hosted is non-zero. `drain(within)` sets the phase and an absolute deadline. Idle exit is a transition taken under the same lock. The loop reads only `lifecycle.phase()`.
- **Deletes.** `ends_hosted`, `drain_begins`, `Round.{stop, drain, up, leaving, children, frontends, quiet_since}`, the `run()` booleans, `Daemon.{handing_over, hand_over_began, hand_over_period, clock}` with four methods, and half of `Staying`. About 300 production lines net; about 860 lines leave the root. Tests `a_stop_taken_while_runs_are_hosted_ends_them...` and `a_run_hosted_when_a_plain_stop_is_taken...` invert.
- **Rulings.** OD-54, 2026-11-15, 2026-11-16, 2026-12-03 ("unsafe-pelvis": a later drain never lengthens), 2026-12-04, OD-52, OD-60. Stored data: none. Risk: medium; the gherkin daemon suite pins the log lines.
- **Test.** N threads loop `admit()` while one calls `stop(false)`: either the stop is refused `DaemonHosting`, or every later `admit` is refused; `end_all` is never reached with a live guard.

##### S04-2. The drain has three origins and three periods (extends 1-F4). VERIFIED.

- **Evidence.** Origins: `Round.drain_at` (2142), `Staying.began` (1815, falling back to "now"), `Daemon.hand_over_began` on `ProcessClock` (`daemon.rs:772`). Periods: `drain_ends`/`Period`, `Staying.told`, `Daemon.hand_over_period`. `Staying::start()` (1962) returns `now` when unset, so `drain_period(staying.start())` at 1843 computes against a moving origin on a plain stop. The "left" rounding is written twice (1980, 2005).
- **Target.** One absolute `deadline: Instant` on the lifecycle; the launcher is passed `deadline` in `tick`; the config is re-read only while no request named a deadline.
- **Deletes.** About 80 lines, the `Monotonic` port and `ProcessClock`. Rulings: OD-54, 2026-11-15, 2026-12-03. Stored data: none. Risk: low.
- **Test.** Drain asked at t0 with a 10 s period, loop first sees it at t0+3: children are cut at t0+10, not t0+13.

##### S04-3. "What do I host" is six different numbers. VERIFIED here; board and pending-launches folds unread.

- **Evidence.**
  - `launcher.hosting()`: children map plus unfinished one-shot threads (`daemon.rs:776`).
  - `launcher.hosted_runs()`: children only.
  - `hosted_one_shots()`: the board's live runs.
  - `Shared::hosted()`: last round's children plus the board's one-shots (2321).
  - `terminals.hosting()`: unfinished threads.
  - `live_run_count()`: pending-launches' `started()`.
- **Where they are used.** The stop refusal uses the board-based one; `ends_hosted` and the drain exit use the thread-based one; the idle exit uses three of them. `take_threads` (262) empties the list, so a one-shot admitted after it is never joined (T6's interleaving B).
- **Target.** Hosted is the set of live `Admitted` guards, each carrying session, run, kind and a joinable. Status, stop, drain, idle and the exit join all read that one set.
- **Deletes.** About 120 lines across root and daemon-application, plus `Round.children`/`frontends` and `Shared::tell`. Rulings: M9, U4, U5, "askew-glitter" (2090). Stored data: none.
- **Test.** A hosted terminal and a one-shot both appear in `GetDaemon.runs` and both block a plain stop.

##### S04-4. Sync/async bridges; target is a single-writer kernel actor. VERIFIED in slice; `hosted_*.rs` and `daemon-api-grpc` by excerpt.

Bridges that exist only to cross a thread or colour boundary:

- `Served::answer`: `spawn_blocking(|| runtime.block_on(use_case))` (`crates/adapters/serving/daemon-api-grpc/src/lib.rs:756`). The use cases are `async fn`s that do blocking file system, git and library-build work and take std mutexes.
- `Pumps::listen` (2743-2761): a bare thread per child, `runtime.block_on(record)`, then `wake.notify_one()`. Unnamed, unjoined, 2 MiB stack (1-F2).
- `watching_health`'s publish (467): `Handle::block_on` from the health thread.
- `one_shots_over`, `terminals_over`, `EdgeRunRecord` and `project_sealing`'s `Announcing` (875, 909, 920, 1250): a runtime `Handle` smuggled into adapters so their own threads can `block_on`.
- `BlockingParks` (`crates/root/compose/ctxloom-compose/src/daemon/runtime.rs:45-62`): a blocking `Running::finish` parked on the pool; one caller, `oneshot.rs:239`.
- `lib.rs:212`: a 16 MiB thread around `serve`. `DAEMON_STACK` on every worker and pool thread, because deep sync plans run there.
- `MIN_WORKERS = 4` (`runtime.rs:12`): inventory item 1; hides T3/T4.
- `joined()` (587): a 10 ms sleep-poll of `is_finished`.
- `either` (2076): a hand-rolled select. `cut()` (563): abort and await so a task drops its store handle.
- `RUNTIME_END`, `SCHEDULER_END`, `ONE_SHOT_END_WAIT`, `STORE_REST`: four exit timeouts for holders nobody tracks.

Target runtime model, stated once: the kernel (store plus inline folds) is one actor with a command inbox and oneshot replies, and read models are published as immutable snapshots. Then:

- Use cases are plain sync functions on the blocking pool; no nested `block_on`.
- Engine children are async processes; an observation is an inbox message, so `Pumps`, `Ears` and the `wake` Notify go.
- No adapter holds a runtime `Handle`.
- No std mutex is shared between a fold and a reader, so T3, T4 and T16 are gone by construction and the worker count is irrelevant.
- Exit is "close the inbox, join the actor".

The owner's ruling of one streaming process model already retires `Parks`/`BlockingParks`.

- **Deletes.** In this slice about 250 lines (`Pumps`, `BlockingParks` and `workers_for`, `either`, `joined`, `cut`, the `Handle` plumbing, three of the four timeouts). Rulings: 2026-11-19 (park turns on the blocking pool; `DAEMON_STACK`), M10, ruling 131, ruling 114. Stored data: none. Risk: high; this is the rewrite's spine.
- **Test.** On a current-thread runtime with one worker, a use case blocked on a latch does not stop `GetDaemon`, a hook commit, or a scheduler tick.

##### S04-5. Heartbeat is a proxy for "the loop is alive" (extends 1-F3). VERIFIED.

- **Evidence.** `heartbeat.rs` (309 lines), `thread_cpu`, five tuning constants, plus `watching_health`/`stale_bound` (432-500). It beats only at round start and end (2204, 2212). The round awaits child I/O, and `block_on`'s thread sleeps while workers run the work, so "Busy versus Stuck" reads the wrong thread. Liveness also says nothing of the scheduler task (1-F7), the pumps or the API pool.
- **Target.** With S04-4, liveness is "the kernel actor answered a no-op within T", asked through the same inbox as every command. A wedged kernel fails it and a long fold delays it honestly.
- **Deletes.** `heartbeat.rs`, about 70 lines in `serve.rs`, the `thread-cpu` adapter for this use, 481 test lines. Rulings: none cited (commit c3fd31892). Stored data: none. Risk: the supervisor's 10 s kill reads this signal.
- **Test.** Park the kernel actor: liveness goes NOT_SERVING within T. A 60 s fold: SERVING after it completes, never flapping.

##### S04-6. Test-support switches are woven through the root. VERIFIED.

- **Evidence.** 43 cfg gates; about 440 lines: `stale_bound`, `scheduler_clock`/`HeldAlarms`, `deaf_to_stop`, `wedge_loop`, `Lifeline` (661-785), `started_up` twice, `api_served` twice, `coordinated`/`Dying`, `dies_at_steps`, `write_kills`, `command_of`, `step_of` (a hand list of 20 command names, 1572-1596), `held_at`, `idle_limit`, `said_idle_passed`, `rounds`. Each rule has a shipped twin and a test twin, and `DaemonFiles` carries 12 switch readers.
- **Target.** One `Faults` port with a no-op production impl, injected once; the kill-at-step table derives from the proto descriptor (or a `step` option), not a string list.
- **Deletes.** About 200 lines (the twins). Rulings: "the race rule" (forced, never waited), U6, OD-55. Stored data: none. Risk: low.
- **Test.** The production build has no `cfg(feature = "test-support")` in `serve.rs`; `Faults::none()` is the only shipped impl.

##### S04-7. `Projectors` fields are `Option`, defaulted at 21 sites. VERIFIED (`core_link.rs:169-230` read).

- **Evidence.** `kept.X.clone().unwrap_or_default()` 21 times in production (for example 521, 609, 959-961, 1663-1670). `filled()` always sets `Some`. A `None` would silently hand the API a fold that is not registered in the kernel and stays empty forever. The `Option` exists for "a core a CLI command runs registers none", a mode that lib.rs's own header says no longer exists.
- **Target.** `Projectors` has plain fields; `InProcessCore::start` returns them.
- **Deletes.** About 60 lines here and in `core_link::register`/`behindness`. Stored data: none. Risk: none.
- **Test.** Compile-time only.

##### S04-8. Start-up failure and probe failure are handled asymmetrically. VERIFIED.

- **Evidence.** A failed catch-up or sweep serves anyway and is retried each round (OD-52, 1114-1117, 1167). A failed store probe leaves the daemon STARTING and NOT_SERVING for good: "the probes run once" (1125, 1149). The loop then runs and idle-exits while clients wait. `probes.rs` is 87 lines for one `store.health()` call (`Probe` has one variant; `computed()` is a constant).
- **Also.** `Readiness::of` is built twice (230, 1003), `warming()` and `leaving()` are identical (412, 420), and readiness is represented four ways (health status, `Round.up`, `Round.probes`, the `start_up` warning).
- **Target.** `Starting { probes }` is a lifecycle state whose exit condition is re-evaluated each round, or else fails the start. Readiness is derived from the phase.
- **Deletes.** About 90 lines. Rulings: OD-52, 2026-12-03 (one readiness signal). Stored data: none; `ReadinessProbe` proto unchanged.
- **Test.** A store whose `health` fails twice then passes becomes SERVING on the third round.

##### S04-9. The poll "for other processes' commits" survives under ONE WRITER. INFERRED: I did not verify that no production client opens the store; test-support `store_tests` commands do.

- **Evidence.** The header (13-15) and 1888-1891 keep `pace.poll` "since another process's commit reaches no in-process signal (S-N4)". `scheduling.rs:6-8` and `Daemon::tick`'s `step_if_changed` catch the folds up "for what other processes commit". But `lib.rs:1-5` says the daemon is the store's one writer and the wiring opens no store, and `#[expect(disallowed_methods, reason = "the daemon is the one writer")]` sits at 295.
- **Target.** If that is true in production, inline folds are complete. Then the round's catch-up, `started_up_again`, the OD-52 warning, `projections_behind`, the as-of notices and the scheduler's `every` become start-up-only replay. The loop wakes on events alone; the poll remains only for timers.
- **Deletes.** Not estimated here; most of it is in held-projection and daemon-application. Rulings: S-N4, S-N2, S32, T14. Stored data: none. Risk: the test-support writers must go through the daemon.
- **Test.** With the poll set to one hour, every acceptance scenario still passes.

##### S04-10. Snapshot purge: a side file stands in for a fold version. VERIFIED.

- **Evidence.** `snapshots.rs` 38-55 and `serve.rs:300-325`. The build stamp lives in a file in the daemon's directory, not in the store, so a store copied or restored without the file, or the file deleted, changes behaviour. Purge and record are two steps (purge twice is safe, as documented). Alternating two builds purges on every start. The stamp is the whole version string, so any rebuild discards every snapshot. On `Stores::open` failure nothing is said in the log, while a purge failure is (321).
- **Target.** A snapshot carries the fold's own version (angzarr's rules version, set per aggregate from a hash or const). An incompatible snapshot is ignored at read, with no start-up step.
- **Deletes.** `snapshots.rs`, `opened_for_this_build`, two `DaemonFiles` methods; about 110 production lines and 112 test lines. Ruling: commit 82c03536c; ruling 131 (close on failure). Stored data: the `snapshot_build` file goes; the snapshot rows gain or use a version. Risk: needs angzarr support.
- **Test.** A snapshot written under fold version 1 is not used by a fold at version 2, with no purge call.

##### S04-11. Five clocks in one root (extends 1-F8). VERIFIED.

- **Evidence.** `ProcessClock` (Monotonic, 622), `serve::SystemClock` (WallClock, 2623), `core_link::SystemClock` (scheduler Clock), `seconds_now` with `trash_clock` (library Clock closure with a test offset, 851), `HeldAlarms` (test), `start_id` millis (1618), `Heartbeat.origin`. Two unrelated test-time mechanisms exist: `CTXLOOM_TEST_CLOCK_OFFSET` and `test-hold-alarms`.
- **Target.** One `Clock` port (wall plus monotonic), one adapter, one test clock.
- **Deletes.** About 70 lines and three port traits. Rulings: OD-54, G12. Stored data: none.
- **Test.** One fake clock advanced once moves trash age, the alarms and the drain deadline together.

##### S04-12. "The caller's environment" and engines in `lib.rs` (extends 1-F6, L6). VERIFIED.

- **Evidence.**
  - `launch_engines_for` (334), `child_git_user` (363), `child_library` (467) and `Workspaces::of` (`serve.rs:2694`) each rebuild an `EnvSnapshot` with different rules for HOME, cwd and temp.
  - `hosted_engines` (115-166) hard-codes claude and opencode with a `claude_side: bool` closure and `transcripts: engine_claude::transcripts_of` versus `|_| None`.
  - `for_launch` is `Option`, always `Some`.
  - `EngineDeliveries` (1077) is a second by-name engine registry beside `Daemon::engine`.
  - `child_plan`/`child_plan_typed` are an error-flattening pair.
- **Target.** One `CallerEnv::of(launch_inputs)` value and one `EngineRegistry` supplied by the engine adapters, each declaring its transcripts capability.
- **Deletes.** About 120 lines. Rulings: T21, M4, ruling 112, 2026-11-18, S6/S7. Stored data: none.
- **Test.** The four consumers given one `CallerEnv` see identical HOME, cwd and temp.

##### S04-13. Builder chains with optional ports. VERIFIED at call sites; the `Option`-ness of the `Api` fields is INFERRED (the `Daemon` fields at `daemon.rs:286-330` were read).

- **Evidence.** `Api` gets 19 single-use `.xxx()` builders (957-993, 1290-1357) and `Daemon` gets 12 (1006-1022, 1676-1697), each backed by an `Option` whose `None` silently disables a feature ("Without one no child starts"). Tuple parameters such as `(files, own, held)` dodge an argument-count lint (commit "keeps serve under the line limit").
- **Target.** Required fields in one `Ports` struct each; tests pass fakes.
- **Deletes.** About 150 lines of builders and `None` branches outside the slice. Stored data: none.

#### 3. Dead code and one-caller list

- `crates/root/compose/ctxloom-compose/src/daemon/drain.rs:21` `epoch_seconds`: no production caller.
- `serve.rs:2746` `_run`: `Ears::listen`'s `run` argument is unused by its only impl.
- `serve.rs:412`/`420` `warming`/`leaving`: identical bodies.
- `serve.rs:2103` `Shared.started` and `2404` `rounds()`: test-support only; shipped `Daemon.rounds` is always 0.
- `serve.rs:841` `timed`: one caller. `Daemon::clocked`, `handing_over_within` and `hand_over_period()` have one production caller each, and the last exists only for the loop's change detection.
- `serve.rs:2076` `either`: hand-rolled select; one caller.
- `serve.rs:2473` `FreshHarps`, `2486` `FreshAskNames`, `2591` `DistillWrites`, `2608` `TitleHostings`, `73` `DaemonSays`: one-method structs over a function or an `Arc<Calls>`.
- `serve.rs:2591`/`2608`: the launcher calls back into the API (`Calls`), a cycle resolved by cloning `calls` twice (1000-1001).
- `lib.rs:393` `child_plan`: wrapper with one caller (`Plans::preview`).
- `probes.rs:23` `Probe`: a one-variant enum; `Probes::computed` is a constant.
- `scheduling.rs:113` `Woken::draw` returns 0.0 (trait-forced). `121` `Reading` and the `watch` channel (176, 188 `drop(ticked)`): test instrumentation on the production path.
- `runtime.rs:16` `workers_for`: one caller. `45` `BlockingParks`: one caller (`oneshot.rs:239`).
- `heartbeat.rs:61` `Heartbeat::new` beside `Default`.
- `files.rs:292`/`298` `home_gone`/`gone_home`: one look, two methods; consulted by both the loop and `Api::creating`.

#### 4. Stale docs and comments

- `serve.rs:5`: says "composition alone (T18)"; it holds the lifecycle (L1).
- `serve.rs:13-15`, `1888-1891`, `scheduling.rs:6-8`: say other processes commit; `lib.rs:1-5` says one writer (S04-9).
- `daemon-api-grpc/src/lib.rs:19-21`: says "the two async workers"; the runtime has `max(cpus, 4)`.
- `runtime.rs:1-3`: says a turn is waited on by parking a blocking thread; that is true only of one-shots, and the streaming ruling retires it.
- `probes.rs:2-4`: says the list is "computed from the daemon's runtime, configuration and build"; it is a constant.
- `serve.rs:1757-1759` and `daemon-api/src/server.rs:59`: call a plain stop a "drain"; `1830` `let draining = stopping`.
- `serve.rs:2098-2102`: describes rounds as something a read might wait on; nothing reads them outside tests.
- `serve.rs:147-148`: "swept (not ready until then)" omits that a failed sweep still becomes ready (OD-52).
- `docs/architecture.md:241-250`: "`become_ready` runs them once" documents the S04-8 trap as the design.

#### 5. Rulings cited

- **Ruling 131**: the store is closed, not dropped; every holder is let go first. `serve.rs:216, 251, 280, 299, 572`; `scheduling.rs:14`.
- **Ruling 114**: stop ends each engine; the runtime is let go within a bound. `serve.rs:289, 790`.
- **Ruling 112**: the child's git identity is asked in the user's environment. `lib.rs:360`.
- **OD-52**: a failed start-up is served, loudly, and retried. `serve.rs:1091, 1164`.
- **OD-54**: drain and hand-over on a monotonic clock. `serve.rs:621, 840, 1802`.
- **OD-55**: warnings ride on every answer. `serve.rs:1369`.
- **OD-59(2)**: the start flush is the one hold the daemon reads. `serve.rs:1020`.
- **OD-60, 2026-11-17**: home gone means exit; never advertise or write in home again. `serve.rs:1743, 2116, 2512`.
- **OD-19**: checkouts are swept. `serve.rs:1088, 1686`.
- **2026-11-15**: SIGTERM is a drain, a second is a stop; `drain_timeout` is re-read each round. `serve.rs:233, 630, 787, 1967`.
- **2026-11-16**: a draining daemon stays for live frontends. `serve.rs:1707, 1831`.
- **2026-11-18**: the launcher's program leads. `lib.rs:134`.
- **2026-11-19**: parks on the blocking pool; the daemon's own stack thread. `runtime.rs:1`, `lib.rs:209`.
- **2026-11-27**: a seal key per project. `serve.rs:191`.
- **2026-11-28**: the distill write goes through the API. `serve.rs:2590`.
- **2026-12-03**: one readiness signal; the earliest drain deadline wins. `serve.rs:366, 1968, 2144, 2292`.
- **2026-12-04**: NOT_SERVING on drain. `serve.rs:363, 1822`.
- **2026-12-05**: an unreadable home config blocks the start. `serve.rs:94, 105`.
- **Design ids**: T14, D18, S-e, T18, S32 (1-12, 176); S-N2, S-N4 (15, 1852, 1891); M9 (18, 1873); M3, M4, M10; T10, T12, T21; S12, S17; U4, U5, U6; G12; s4-Q4, s4-Q11; "the race rule" (1433, 1499).

#### 6. Coverage ledger

Read in full (production; 4,168 lines, which is the brief's "about 4,200" for the whole slice, since `runtime.rs` itself is 67 lines):

| File | Lines |
|---|---|
| `crates/root/daemon/ctxloom-daemon/src/serve.rs` | 2,774 |
| `crates/root/daemon/ctxloom-daemon/src/lib.rs` | 492 |
| `crates/root/daemon/ctxloom-daemon/src/heartbeat.rs` | 309 |
| `crates/root/daemon/ctxloom-daemon/src/scheduling.rs` | 329 |
| `crates/root/daemon/ctxloom-daemon/src/snapshots.rs` | 59 |
| `crates/root/daemon/ctxloom-daemon/src/edge_dispatch.rs` | 51 |
| `crates/root/daemon/ctxloom-daemon/src/probes.rs` | 87 |
| `crates/root/compose/ctxloom-compose/src/daemon/runtime.rs` | 67 |

Followed out of slice, excerpts only:

- `daemon-api/src/server.rs` 47-122, 1670-1800.
- `daemon-api-grpc/src/lib.rs` 1-45, 700-765.
- `daemon-application/src/daemon.rs` 286-330, 690-842, 1125-1205, 1296-1345, 2395-2410; `ports.rs` 234-254; the `hosting` and `take_threads` functions of `one_shot.rs` and `terminal.rs`.
- `core_link.rs` 66-81, 160-260.
- `compose/daemon/drain.rs` 1-33; `compose/daemon/files.rs` signatures only.
- `docs/architecture.md` 225-262.

Tests: test names of `serve.test.rs`, `serve_run.test.rs`, `heartbeat.test.rs`, `snapshots.test.rs`, `probes.test.rs` and `runtime.test.rs`; two bodies read (the `ends_hosted` pins). `scheduling.test.rs` (1,083 lines) and `lib.test.rs` were not read.

Not done: the reprise JSON was not queried; `git log` was read for subjects only, not bodies.


---

#### S05 report: daemon composition root (second half), embedded-edge, ctxloom-store-sqlite

##### 1. Concept map

- **Core**: one kernel `App` over one SQLite store, plus the registry (13 aggregates, 3 alarm policies, 9 read models) and the exposure map (`core_link.rs`).
- **Edge**: the port the application reaches the core through (`embedded-edge`): apply a book, read a stream.
- **Run host**: "plan and drive one run on a thread of its own, in its client's wiring, over the shared core". It exists three times: one-shot, terminal, and the daemon-application child.
- **Caller site**: `(dir, env, flags)` resolved to a `Wiring`, "as a process there would". Nine root structs each rebuild it.
- **Recording plan**: run a use case whole over a recording store, then hand the daemon the writes (`deps.rs`, `foreign.rs`).
- **Edge-state caches**: `TreeScanner` memo and `Cached` key sets.
- **Test-support back door**: seed, record, library-events open the store directly.
- Stream ownership seen here: the run stream holds `LaunchPrepared`, `RunNoticed`, `StopRequested`; the session stream holds `TitleFailed`; the project stream holds `SealKeySeen`.

##### 2. Cruft items, ranked

**S05-1. Three run hosts are one concept.** VERIFIED for the two root hosts; INFERRED for the child host (`daemon-application/src/daemon.rs` `spawn_child`/`plan_child` not read).
- Evidence: `crates/root/daemon/ctxloom-daemon/src/hosted_oneshots.rs:83-135` and `hosted_terminals.rs:59-106` are the same thread spawn, `catch_unwind`, panicked `Done` and no-thread `Done`. Both call `hosted_setup` (`hosted_oneshots.rs:173-231`) and `runs_over`. They differ only in the runner (`Driven::here` versus `Frontended`), the lock (`Unheld`, `hosted_terminals.rs:108-115`, a no-op lock so the type fits), and how each follows its run. `Told` and `TerminalTold` are parallel rendezvous types. A one-shot learns of its stop from the run log tail (`hosted_oneshots.rs:279-298`); a terminal polls two streams every 100 ms (2-F1, 2-F2).
- Target: one `RunHost::host(HostRequest, Runner, Told)`; "one-shot, terminal or child" is the runner value, and "who holds the session lock" is data on the request. One `RunFollower` gives every host the folded run state.
- Deletes: about 120 lines here (duplicate spawn, `Unheld`, `Waited`, the two `Core` impls), plus a `Told` pair in daemon-application.
- Rulings: U4/U5, s4-Q8, S7, "the launch is a record" (owner 2026-11-28). Stored data: none. Risk: medium (thread and stack-size behaviour).
- Test: one table test hosting a scripted runner in each mode; a panic, a refused setup and a stop each produce the same `Done` and the same run-stream facts.

**S05-2. Two recorded launch descriptions on the run stream.** INFERRED (did not read the `LaunchSpec` and `v1::Launch` definitions).
- Evidence: `hosted_terminals.rs:230-266` stores `RecordLaunchPrepared { launch: <encoded daemon_proto::v1::Launch bytes>, env: sealed }`, the RPC wire message as opaque bytes inside a domain event, converted by `daemon_api_contract::launch::to_wire` in the root. `RunEnqueued.spec` (`LaunchSpec`, env sealed too; `record.rs:138-163`) already describes the launch on the same stream. The two seal under different field names (`launch-env:{name}`, `hosted_terminals.rs:219`).
- Lesson: this is the exemplar again. A hosted child's launch and a prepared terminal's launch are two facts for one job, and the second has no upcast path because its schema is the API's.
- Target: the one `AgentLaunched`/spec fact carries what any runner needs; a frontend reads it through the API.
- Deletes: `StoreLaunches` (about 90 lines), `PreparedLaunches`, `launch_of`, the `LaunchPrepared` event.
- Stored data: `LaunchPrepared` retires (short-lived). Risk: medium.
- Test: prepare a terminal, read its launch back from the run's one launch fact, and compare with what a child of the same plan records.

**S05-3. Sync ports under an async use case, bridged four times by hand.** VERIFIED.
- Evidence: spawn + `std::sync::mpsc` + blocking `recv` at `run_record.rs:30-37`, `hosted_terminals.rs:258-265`, `:272-278`, `:343-354`; a fire-and-forget spawn at `project_secrets.rs:135-140`. Each runs on a thread already inside `runtime.block_on(host_terminal(..))` (`hosted_terminals.rs:77`).
- `StoreReports::seen` holds its std `Mutex` across the bridged read (`hosted_terminals.rs:332-358`). `Waited::wait` is `thread::sleep` (`:201-203`).
- Results are discarded: `run_record.rs:34-36` (2-F4); `Announcing` has no join (2-F5). No test runs these against a real runtime (slice 2's noted test gap).
- Lesson: `RunnerLauncher`/`Running::finish`, `FrontendReports`, `PreparedLaunches`, `RunRecord`, `KeysSeen` are sync ports whose only implementations do async store I/O.
- Target: make those ports async, or one `Bridge::call(future)` owned by the host thread; following is a subscription woken by commit, not POLL.
- Deletes: about 70 lines here, plus `Waits`, `POLL` and the poll loops in `terminal.rs`.
- Stored data: none. Risk: medium.
- Test: on a multi-thread runtime, a terminal host sees `RunnerStarted` with zero stream reads between commits (count reads on a counting edge).

**S05-4. `seen_in` is another hand fold of the run and session streams, and its `closed` never clears.** Fold VERIFIED; the bug is INFERRED (did not trace whether a closed-then-reopened session can be hosted as a terminal; `sessions/src/lifeline.rs:46` returns `Option<SessionReopened>` from a resume, which suggests it can).
- Evidence: `hosted_terminals.rs:365-392`. `closed` is `any type_url.ends_with(".SessionClosed")`, read from sequence 0, with no `SessionReopened` arm. `Frontend::finish` (`daemon-application/src/terminal.rs:409-411`) then records `stop("closed")` as soon as the frontend starts. This is D1's sibling; the review lists the site under D4 only.
- Also: a `RunEnded` before any start is always `LaunchFailure { deterministic: true }` (`:380-385`), whatever its cause (a lease expiry is not deterministic).
- Target: `runs::apply` and `sessions::apply` folded once (D4); hosts read `RunState` and `SessionState`.
- Deletes: about 60 lines. Stored data: none. Risk: low.
- Test: fold SessionClosed, SessionReopened, RunEnqueued, RunnerStarted; the terminal's view says not closed and no stop is recorded.

**S05-5. The "CLI command's core" mode is retired but still shapes the core.** VERIFIED.
- Evidence: `InProcessCore::start` (`core_link.rs:422-424`) has one caller, the test-support seed (`seed.rs:114`). For it exist: `Resume` (`:135-141`), `CoreStores` as an own copy of `OneStore` with the `at_start` branch (`:128-161`), nine `Option` fields in `Projectors` with nine `if let Some` registrations (`:169-284`), and `serve.rs:179-181`'s default-then-fill.
- `SharedCore` and `InProcessCore` hold the same three fields (`:349-356`, `:610-617`) with two verbatim `Core` impls (`hosted_oneshots.rs:25-57`).
- Adding a read model touches five places (field, `filled`, `behindness`, `register`, serve).
- `StoreFill` holds a second copy of the sessions upcaster "because the catalog cannot be reached during resume" (`:292-308`), and `sessions_application::registry()` holds a third (2-F7).
- Target: one cloneable `Core` handle; the read models are a list of `ReadModel { SOURCES, filled(fill) }`; the upcaster set is built once and handed to both the registry and the fill.
- Deletes: about 170 lines. Rulings: owner ruling 2026-11-16 (the daemon alone resumes and commits triggers), S32/T16. Stored data: none. Risk: low.
- Test: a registration test iterating the one list asserts every model is registered, filled and reported by `behindness`.

**S05-6. Store close: holders are counted at close, not joined; the WAL is then polled.** `close` VERIFIED; `at_rest` cause VERIFIED on the angzarr side only.
- Evidence: `core_link.rs:400-408` uses `Arc::try_unwrap` and returns `StillHeld` (1-F2, 2-F5). `ctxloom-store-sqlite/src/lib.rs:79-92` `at_rest` sleeps 5 ms in a loop; `:94-167` `why_not_at_rest` scans `/proc/*/fd`, about 75 lines of diagnostics for the poll.
- At the pinned angzarr `ea648ec`, `SqliteRead::drop` closes its own connection and waits (`angzarr-store-sqlite/src/sqlite.rs:1622-1636`). So `at_rest`'s stated cause ("every read unit opens a connection of its own that is dropped, not closed") is superseded; 2-F9 is confirmed on that half. I did not verify that no other path leaves a WAL.
- Target: every task holding the edge is spawned in a scope the core owns; `close` joins the scope, then closes. No poll, no /proc scan.
- Deletes: about 95 lines in the store crate, plus the serve.rs caller. Rulings: 131, 140. Stored data: none. Risk: medium (exit path).
- Test: spawn a task holding the edge and close the core; the close waits for the task and the `-wal` is absent on return, with no sleep.

**S05-7. `SqliteStores` and the `ProjectStores` port serve only the test seed.** VERIFIED by grep across the repository.
- Evidence: the sole user is `seed.rs:94-95, 311` and its test; `clippy.toml:99-100` disallows the port's methods. The crate keeps the `Held { writable }` read-to-write reopen state machine (`lib.rs:229-332`, about 105 lines) and the port keeps a `purge` feature split (`session-ports/src/lib.rs:26-50`).
- `list_project` creates `<home>/projects/<id>` as a side effect of opening "as the project's own store once did" (`lib.rs:195-217`), so taskloom finds the project.
- Target: the crate is `FILE_NAME` plus open/open_existing; the project is listed where it is registered.
- Deletes: about 130 production lines, plus the port. Stored data: none. Risk: low.
- Test: registering a project makes its directory; opening the store makes nothing under `projects/`.

**S05-8. The Edge has three write entries; reads are always whole-stream.** VERIFIED.
- Evidence: `serve`, `handle` and `serve_sync` (`embedded-edge/src/lib.rs:223-307`). `serve_sync` bypasses `App::serve`, so it re-implements exposure (`hidden`, `:209-220`) from a second copy of the map (`core_link.rs:553-560`). It has one production caller (`runs-application/src/hook_commands.rs:188`).
- `events` reads from 0 and filters (`:309-315`; angzarr `app.rs:599` `store.read(stream, 0, None)`). Of 13 production callers, 10 pass `0` and fold by hand; only `StoreReports` uses `from`.
- A fourth and fifth entry: `core.kernel()` for the scheduler, and `Kernel::new(&registry).handle` on a bare store in `seed.rs:341, 564` and `record.rs:295`.
- `committed_despite` (`:71-85`) answers a commit whose named projector failed as success with an empty book.
- Three `OnceLock` observers (`:96-166`); `hearing` and `telling` are set only by the test-support kill switch (`serve.rs:1500-1510`).
- Target: `apply(book, arrival, await_projectors)` and `read(cover, from)` with `from` reaching the store (an angzarr `events_from`), plus a typed `state::<A>(cover)` so callers stop folding.
- Deletes: about 80 lines here; the callers' folds belong to D4. Rulings: T16, "no transport". Stored data: none. Risk: medium (needs an upstream angzarr change).
- Test: a counting store shows `read(cover, 40)` asks the store for sequence 40 or later; an Ip arrival to a loopback domain is hidden with and without projectors, by the same code.

**S05-9. Nine "caller site" structs.** VERIFIED.
- Evidence: `ContainerWorkers`, `ForeignWriters`, `DepsWriters`, `ProjectLibraries`, `ProjectTrusts`, `ProjectPlaces`, `ProjectScratches`, `SetupReaders`, `ApiLaunchPlans` each hold `(home, temp)`. Six open with the same "empty dir means home; pairs; `caller_wiring`" lines: `container_work.rs:45-54`, `foreign.rs:54-62`, `deps.rs:74-82`, `places.rs:311-316`, `:328-333`, `setup_reads.rs:34-42`.
- The ports take the site in different shapes: `(&str, &[(String, String)])`, a tuple, `ContainerSite`, `HostRequest`, and a `BTreeMap` in `HandingOff`.
- Errors of the same build map three ways: `ApiError::diagnosed`, `ApiError::Failed { detail: code }` (which loses args and text; `places.rs:250-252, 308-310, 334-336, 356-358`) and `setup_error`.
- `Scratches::worktrees` and `Places::worktrees` are the same method on two traits (`places.rs:73-94, 119-131`). `Places::now` is a wall clock on a places port with a second Timestamp conversion (`:153-161` versus `core_link.rs:49-57`).
- Target: one `CallerSite` value type on every port and one `Sites::wiring(&CallerSite)` in the root; one error mapping.
- Deletes: about 110 lines. Rulings: S7, D1, "container verbs run in the daemon" (owner 2026-12-03), owner ruling 2026-11-12 Q1 (worktrees under home). Stored data: none. Risk: low.
- Test: each port, given an empty dir, resolves to home through the same function (one parameterised test replacing six).

**S05-10. Adapters and application logic in the root.** VERIFIED (extends 2-F6, L1).
- `places.rs:412-630` `TreeScanner`: a 220-line driven adapter for `ctxloom_ports::LibraryScanner` with its own walker (a fourth beside D14c's three) and a link rule. It belongs in content-fs, on the one walker.
- `places.rs:386-410` `LibraryTrees` builds `projects/{p}/checkouts/{c}/library` by `format!` while `library_events.rs:197` uses `crate::checkout_tree` (2-F7).
- `deps.rs:357-435` `planned` is the deps write plan (bases, content ids, tree ids). `deps.rs:237-315` `called` ends in an arm that cannot be reached by construction (`:303-313`): `DepsAsk` is two enums, reads and writes. `deps.rs:51-64, 221-225` builds a presentation `Catalog` per pull to render strings in the daemon (L7).
- `hosted_oneshots.rs:318-340` `failure_kind` is a retry class over `RunError` variants; it belongs on the enum.
- `record_title_failure` is called at two exits (`:255, :309`) but not on the panic or no-thread paths (`:112-131`). A titler that panics records nothing and "stays owed"; whether that loops is INFERRED.
- `launch_plans.rs:36-114` picks the default engine, selects credentials and copies `hosted_child`'s evidence field by field into `daemon_api::Planned` (`:85-106`). This is a second planner entry beside `plan_child`.
- `project_secrets.rs:68-102` `Cached` is a cache adapter.
- Target: the root keeps constructors; the title failure is a policy on `RunEnded` (its purpose rides the launch fact), so it cannot be skipped.
- Deletes from root: about 520 lines moved, about 90 net gone. Stored data: none. Risk: low.
- Test: a titler's run ended by a panic leaves `TitleFailed { Retryable }` on its session.

**S05-11. `engine_claude::launcher_environment` filters every engine's child environment** (L6). VERIFIED.
- Evidence: `launch_plans.rs:109`; `engine-claude/src/child.rs:184-203` calls `drive::child_may_have(&Claude::new(), ..)`. The `HostedEngine` for the chosen engine is already in hand at `launch_plans.rs:78-84`.
- Target: `EngineDriver::child_environment(settings, caller)` on the engine port, with the engine-neutral part (carriers, hook variables) in one place.
- Stored data: none. Risk: low.
- Test: an opencode hand-off with `OPENAI_API_KEY` exported keeps it.

**S05-12. Test-support dumpers and seeders: three event-to-JSON tables and a parallel write path.** VERIFIED.
- Evidence: `seed.rs:164-264` (`session-events`), `record.rs:38-163` (`record`) and `library_events.rs:32-160` each hand-map events to JSON rows; `MessageSent`, `IncarnationEnded` and `RunEnded` are printed by two of them in different shapes.
- The open, read, close, then-propagate dance appears six times, each on a fresh current-thread runtime.
- Seeding goes around the daemon: direct `Kernel::handle` with a back-dated `Sampled.now`. Fact books are hand-rolled (`seed.rs:484-539`, `record.rs:302-322`) though `sessions::fact_book` is used at `seed.rs:157`. The `incarnation-ended:{session}:{n}` key is copied from the run's teller.
- The seed states the start instant twice (`MintSession.started_at` and `Sampled.now`, `seed.rs:361-382`) and hard-codes `engine: "claude-code"`.
- Target: one `test record [--stream]` printing events by a generic proto-to-JSON; seeding as commands through the core with an injected clock.
- Deletes: about 500 of 1,302 lines. Rulings: 87a, 131, 2026-11-04 (a bind is a fact), 89/106. Stored data: none. Risk: acceptance steps key on today's row names.
- Test: one golden over a store holding one of each event type.

**S05-13. Covers and idempotency keys by convention** (D15, g78). VERIFIED.
- Evidence: `cover()` twice (`run_record.rs:13-20`, `hosted_terminals.rs:320-327`), plus inline `Cover {..}` at `project_secrets.rs:119-123`, `seed.rs:195-204, 330-334`, `library_events.rs:223-227`.
- Keys by `format!`: `noticed:{run}`, `stop:{run}`, `prepared:{run}`, `sealkey:{id}:{key}:{current}`, `hook:prompt:{id}:seed`.
- Target: each domain exports `stream(id)` and typed key constructors.
- Deletes: about 40 lines. Stored data: none.

##### 3. Dead code and one-caller list

- `core_link.rs:422 InProcessCore::start`: only the test-support seed.
- `core_link.rs:579 store_handle`: no production caller found.
- `hosted_oneshots.rs:25-40 impl Core for InProcessCore`: `runs_over` is given `SharedCore`; no production user seen (INFERRED).
- `run-application/src/one_shot.rs:390 Runs::into_core`: no caller; cited only by `core_link.rs:390`'s doc.
- `sessions-application/src/registry.rs:10 registry()`: three callers, all test-support (`seed.rs:329, 563`, `record.rs:283`).
- `ctxloom-store-sqlite/src/lib.rs:238 SqliteStores` and the `ProjectStores` port: seed only.
- `ctxloom-store-sqlite/src/lib.rs:171 check_project`: `pub`, used by `admit` alone.
- `embedded-edge/src/lib.rs:148, 156 telling, hearing`: set only under `test-support`.
- `Edge::serve_sync`: one caller.
- `core_link.rs:69 SystemClock` and `serve.rs:2623 SystemClock`: two types of one name for two clock ports.
- `setup_reads.rs:73 SetupRead::InitPrompt => unreachable!`: the enum is split by an early return.
- `containers.rs:86-92 container_releases`: a one-line pass-through.

##### 4. Stale docs and comments

- `seed.rs:9-11`: says it mints without the name claim; `claim_name` (`:551-589`) claims it first.
- `ctxloom-store-sqlite/src/lib.rs:237`, `error.rs:4-5`, `store_tests.rs:86-87`: say a project with a store of its own is refused (T17); no such check or variant exists.
- `ctxloom-store-sqlite/src/lib.rs:73-76`: says read connections are dropped, not closed; the pinned angzarr closes them in `Drop`.
- `embedded-edge/src/lib.rs:4`: says the whole-path test is ctxloom-wiring's `core_link`; it is in ctxloom-daemon.
- `embedded-edge/src/lib.rs:87-91` and `run-ports/src/edge.rs:52-54`: say `App::serve_in`/`handle_in`/`events_in`; the code calls `serve`/`handle`/`events`. "A read from a sequence" is a whole read.
- `hosted_terminals.rs:206-211`: the doc for `StoreReports` is fused onto `StoreLaunches`.
- `core_link.rs:126-127, 138-139, 166-167, 415-421`: describe "a CLI command's core", which no CLI command runs.
- `core_link.rs:389-390`: names `Runs::into_core` as how edges are let go; nothing calls it.
- `launch_plans.rs:8-14`: presents the claude allowlist as "its engine's allowlist".
- `seed.rs:1-5, 45, 432-433`: describe Go fixtures and sidecars.
- `places.rs:1-8`: the module doc describes the destroy only; the file also holds library reads, trusts, harps and the scanner.

##### 5. Rulings cited

- **131** (a store is closed, never dropped; holders let go first): `core_link.rs:9-11, 385, 578, 584, 599`; store `lib.rs:20-26, 236, 259`; `seed.rs:296`; `store_tests.rs:100`.
- **140** (the listener's stop returns once every edge copy is released): `core_link.rs:9, 391`.
- **Owner ruling 2026-11-16** (the daemon commits every trigger; a CLI core registers no policy and never resumes): `core_link.rs:84, 127, 420`.
- **Owner ruling 2026-12-05** (once-markers of store migrations, own stream): `core_link.rs:507`.
- **Owner ruling 2026-11-12** (the store is its owner's alone, 0700/0600; worktrees under home by project id, Q1): store `lib.rs:13`; `places.rs:86`.
- **M8** (no mode on Windows): store `lib.rs:17`.
- **Owner ruling 2026-11-27** (per-project seal keys): `project_secrets.rs:1`.
- **Owner 2026-11-28** (the launch is a record, never a hand-off in memory): `daemon-application/src/terminal.rs` at `PreparedLaunches`; it pins `StoreLaunches`.
- **Owner 2026-12-03** (container verbs run in the daemon, under the daemon's environment): `container_work.rs:1`.
- **Owner 2026-11-18** (the library is git-free, one scanner; the client's program): `places.rs:190, 436`; `HostRequest.program`.
- **Rule 6, D28** (the distill-run stream): `core_link.rs:499`.
- **87a** (no transcript file), **2026-11-04 S5 item 8** (a bind is a fact), **89/106** (output dir), **D5 Q1** (name claim): `seed.rs:7, 384, 419, 10`.
- **94b** (purge feature): `session-ports/src/lib.rs`.
- **ONE WRITER**: `key_files.rs:1`, `hosted_oneshots.rs:208`.
- **s4-Q8, U4, U5, S7, T7, T14, T16, S32, M11, O2, L2, P3, P5**: step ids cited throughout as shape pins.

##### 6. Coverage ledger

Read in full (production):

| File | Lines |
|---|---|
| `containers.rs` | 96 |
| `container_work.rs` | 189 |
| `core_link.rs` | 677 |
| `deps.rs` | 439 |
| `foreign.rs` | 103 |
| `hosted_oneshots.rs` | 376 |
| `hosted_terminals.rs` | 405 |
| `key_files.rs` | 129 |
| `launch_plans.rs` | 115 |
| `library_events.rs` | 243 |
| `places.rs` | 633 |
| `project_secrets.rs` | 147 |
| `record.rs` | 346 |
| `run_record.rs` | 66 |
| `seed.rs` | 593 |
| `setup_reads.rs` | 133 |
| `store_tests.rs` (not in the prompt's list, read anyway) | 120 |
| `embedded-edge/src/lib.rs` | 338 |
| `ctxloom-store-sqlite/src/lib.rs` | 336 |
| `ctxloom-store-sqlite/src/error.rs` | 94 |
| **Total** | **5,578** |

Not read or only partly read:
- No test file of the slice was read.
- The reprise JSON was not queried; group ids are cited from the review.
- The concurrency-limits inventory and `docs/architecture.md` were not opened.
- `git log` was read as subjects only for four files.
- Outside the slice, excerpts only: `daemon-application/src/terminal.rs` (150-180, 335-415), `one_shot.rs` (58-100), `engine-claude/src/child.rs` (175-203), `session-ports/src/lib.rs` (15-50), `sessions-application/src/registry.rs`, angzarr `app.rs:592-710` and `sqlite.rs:1622-1636`.
- Not read: `daemon.rs` `spawn_child`/`plan_child`; the `LaunchSpec`, `PreparedLaunch` and `v1::Launch` definitions; `lib.rs` `caller_wiring`, `child_plan_typed`, `settings_places`.

Error-boilerplate count for this slice: `error.rs` is 94 lines for three variants (code, args and `into_store_error` each list the variants again); a derive would leave about 25. `Unclosed` (`core_link.rs:358-382`) is a hand `Display` outside the coded-diagnostic scheme.


---

### S01 (launch path) slice report

#### 1. Concept map

- **Plan** (`library_application::Previewed`): the engine, context, settings, surfaces and findings. It is the one real input of every launch.
- **Run** (stream `runs`, root = UUIDv5(session, incarnation)): `RunEnqueued` carrying `spec` (LaunchSpec), grant and evidence, then the lease, runner, turn and end facts.
- **Session** (stream `sessions`): mint, loadout, bind, capture facts and `IncarnationEnded`. Name claims are on their own stream (`names`).
- **Launch**: `launch_of` (run-launcher `launch.rs:173`) is already the one command-maker for one-shot, terminal and child (T10). What is duplicated is everything before it and after it.
- **Host**: whoever holds the lease must record exactly one run end and one incarnation end. Today that is a convention.
- **Fact delivery**: in-process `Facts` (gated `serve` or unexposed `handle`), and client-side `Holding`/`Flush` over the outbox.
- **Gates**: `UserGate` is live and stamps nothing. `RunGate` stamps evidence and is not wired.

#### 2. Cruft items

**S01-1. Two launch planners remain on either side of `launch_of`; the hosted child records a spec it never reads.** VERIFIED for my slice and `daemon.rs` 1614-1770, 2013-2062, 2140-2262; the rest of `daemon.rs` was not read.
- Evidence:
  - One-shot/terminal: `one_shot.rs:1060-1127` `order_for` → `record.rs:310` `spec_of` → `RunEnqueued` → pending-launches → `record.rs:393` `order_of` → `launcher.rs:692-725` (LaunchRequest) → `launch_of`.
  - Child: `daemon.rs:1718-1764` `child_spec` builds an `Order` only to call `spec_of`; `daemon.rs:2175-2220` then rebuilds `LaunchRequest` by hand from `Planned`/`handed`. This is the fork [3-F11]/D9 found.
  - Divergences I confirmed:
    - `owned` is `[HOME]`, plus PATH only if `program_dir` is set (`one_shot.rs:1082-1097`), versus always `[HOME, PATH]` for a child.
    - `Evidence.fatal` is empty for a one-shot (`one_shot.rs:836`) and filled for a child (`hosted.rs:69-80`).
    - `prompt_given` is hard-coded true for a child (`hosted.rs:57`).
    - The engine's child permissions document is applied only in `plan_child`.
    - A one-shot enqueues before mint (so `abandon(minted: bool)`, `one_shot.rs:1011`); a child mints before enqueue.
  - The same ~15 fields are copied through seven structs: `HostedChild`/`Planned`, `Order`, `runs::LaunchSpec`, `LaunchRequest`, `LaunchSetup`/`HomeSetup`, `TurnRequest`, `ChildSpec`.
- Target: one planner `plan_launch(Previewed, Target { session, harp, incarnation, resume_native, project, owner: Option }, Mode { Prompt | Terminal | Conversation }, Purpose, caller_env, Place) -> (LaunchSpec, Evidence, Grant, Loadout)`. One reader `LaunchSpec + session facts -> LaunchRequest`, which every host calls. `Order` disappears because the spec is the order.
- Deletes: `order.rs` (86), `order_for` (67), `hosted.rs` (≈90), `launcher.rs:675-760` (≈85), `daemon.rs` `child_spec` plus the hand-built request (≈100), and half of the `spec_of`/`order_of` mapping (≈120). About 550 production lines.
- Rulings touched: P3/2026-11-25 and 2026-11-27 (a launch is made from the record), T10, 73e/73f/73g (order of enqueue versus mint), 2026-12-02 (child permissions document), 78b (owned names).
- Stored data: `LaunchSpec` gains mode and owner; the `ChildLaunched` inputs move, per the exemplar.
- Risk: medium (the enqueue-before-mint order is ruled).
- Test: one table over (plan, mode); for every mode the `LaunchRequest` read back from the recorded spec equals the one the host starts.

**S01-2. The `-p` turn-as-command model is still the whole of `Launcher`.** VERIFIED in slice; the engine adapters were not read.
- Evidence:
  - `launcher.rs:66-73` (`TURN = 1`, `PROTOCOL = "turn-as-command"`, `RUNNER`).
  - `launcher.rs:409-664`: `launch`, `turn_ended`, `terminal`, `unprepared`, `never_started`, including the arm "a one-shot is never cut" (`:543`).
  - `Outcome`, `PendingEnd`, `deferring_ends` and `parks` (`launcher.rs:75-118, 168-276`).
  - `launch.rs:375-378` (`LaunchKind::OneShot` → `drive_turn`, `Stdio::Piped`).
  - `facts.rs:84-91`: the `turn_key` fallback to the turn number, "the one-shot's".
  - `RunMode::OneShot` versus `Structured`.
  - The answer travels in `RecordTurnCompleted.answer`, alongside `RunError::EmptyAnswer`.
  - `oneshot.rs:38` `TURN_DEADLINE` of 30 minutes.
- Target: a one-shot is a streaming conversation fed one message and ended on its first completed turn, hosted by the same child host. The terminal stays the only non-streaming kind.
- Deletes: about 300 lines of `launcher.rs`, `Engine::drive_turn`/`finish_turn` in both adapters, `RunnerLauncher::launch`, `Parks`, `PendingEnd`, and the `ScriptedRunner`/`ScriptedEngine` turn halves in `fakes.rs` (≈250).
- Rulings: s4-Q8 (a one-shot is a turn), 26/51 (a child's words are its hooks'), 2026-11-19 (parked wait).
- Stored data: `RunnerAttached.protocol`, and turn facts become keyed by message id only.
- Risk: high (the answer path and stop/114 semantics move).
- Test: a one-shot through the child host records `TurnStarted(message_ids = [m1])` and its answer; no `turn:<run>:1:*` key exists.

**S01-3. `Launcher::step` discovers "my runs" by holder string over a whole-store projection, to launch the run it enqueued one line earlier.** VERIFIED ([13-F1], [13-F3]).
- Evidence: `launcher.rs:313-364`; `one_shot.rs:76-80` `ours`; `one_shot.rs:1196-1201`.
- New: `one_shot.rs:466` (`resumable`) calls `self.launch()` and discards the result. Its comment (`:461-463`) says this sweeps dead owners, but `step` sweeps nothing. The call can only launch another run of the same holder and drop its `Launched`, with its deferred end and checkout.
- Missing concept: the host holds a handle to the run it owns.
- Target: `enqueue` returns `Owned(run)`. The launcher reads that run's stream and its session's stream (two reads) and launches it. No `CatchUp<PendingLaunches>` in the launcher.
- Deletes: `step`, `ours`, `not_ended`, the `launchable`/`leases` join, the `Core::store`/`catalog` plumbing; ≈120 lines. This closes 13-F1 by construction.
- Rulings: P5 (lease), P3. Stored data: none. Risk: low.
- Test: two Launchers with one holder and two enqueued runs; each launches only its own.

**S01-4. Run end and incarnation end are carried by hand.** VERIFIED in slice.
- Evidence, run-end sites (8): `one_shot.rs:858`, `1021`, `1320-1337`; `launcher.rs:394`, `565`, `599`, `810`, `1125-1126`.
- Evidence, incarnation-end sites (4 in slice, 5 outside): `one_shot.rs:610`, `754`, `1027`; `launcher.rs:1141`; `daemon.rs:1622, 1831, 2111, 2371`; `adopt.rs:200`.
- Cause words are free strings (`one_shot.rs:53-54`, `launcher.rs:64`, literals in `daemon.rs`).
- Exits with no end ([13-F2]): `one_shot.rs:731, 732, 759, 1257, 1258`.
- Failures are swallowed with a comment that "a sweep" will fix it (`one_shot.rs:764-769`).
- `deferring_ends` exists only so the host can attach a diagnosis to the end.
- Target: (a) `IncarnationEnded` is a reaction to `RunEnded` (one process manager; the cause is derived from the end's kind). (b) A hosting scope `hosted(owned_run, |run| ...) -> End` records exactly one end from the result on every exit, panic included.
- Deletes: 9 call sites, `abandon`, `end_run`, `PendingEnd`, `deferring_ends`, `Launched.end`, `Facts::incarnation_ended`; ≈200 lines.
- Rulings: 85, 93, 95, 100, 73g, 114.
- Stored data: none (the same events, written by one writer). Risk: medium.
- Test: for every `RunEnded` cause, the session's open incarnation ends with no host call; a host closure that errors or panics leaves a `RunEnded`.

**S01-5. Enqueue and lease are two commands; an enqueued run can be nobody's.** VERIFIED ([13-F8]).
- Evidence: `one_shot.rs:853-870`; `daemon.rs:1691`; `launcher.rs:221-232`; `fakes.rs` `enqueued_by` models "the run is no one's".
- The holder is `daemon:<pid>` for every hosted thing (`ctxloom-compose/src/oneshot.rs:219`), so the lease says which process, never which host.
- Target: `EnqueueRun { holder, ttl }`, so `RunEnqueued` implies leased. The holder is a typed id (`daemon:<start-id>` or `frontend:<id>`).
- Deletes: `take_lease` twice, the lease-failure branch, `lease_taken_book` use at enqueue; ≈50 lines.
- Stored data: `RunEnqueued` gains the holder (upcaster: none = legacy `LeaseTaken`). Risk: low.

**S01-6. `RunGate` (daemon-side evidence stamping) is unwired; the client stamps.** VERIFIED by grep for constructors; `caller.rs` was not read beyond the grep.
- Evidence:
  - `RunGate::new` and `daemon-api-grpc` `run_service` (`lib.rs:506`) have no production caller. `runs_application::ChildPlans` has no production implementation.
  - `stamp.rs` `stamped` is called only by `RunGate`.
  - `UserGate` (`user_gate.rs:120-144`) has no `stamp`, so `requester`, `trust`, `delegation_limit`, `client_program` and env on `LaunchChild` are the client's (L4; `caller.rs:1276, 1306`).
  - Three name collisions: `runs_application::RunGate` versus `session_policies::RunGate` (`lib.rs:129`); `runs_application::ChildPlans` versus `daemon_application::ChildPlans` (`serve.rs:2552`).
- Target: one `stamp` in the daemon's command path for every principal (the user's too), deriving trust, limit, target and program. The client sends only which project, harp, engine and agent.
- Deletes: the client-side fill and one of the two `ChildPlans` traits; `run_gate.rs` shrinks to credential plus allowlist.
- Rulings: design 8.1/8.2, D28 S-f, s4-Q3, slice 2 "one principal". Stored data: none. Risk: medium (trust decisions move).
- Test: a `LaunchChild` sent with forged `trust` and `delegation_limit` over the user bearer is recorded with the daemon's values.

**S01-7. Hand-reads of the run, session and name streams beside the domain folds.** VERIFIED (extends D4, [13-F9]).
- Evidence:
  - Type-URL suffix matches: `one_shot.rs:1479-1484`; `launcher.rs:1103-1109`; `hold.rs:411-419` (`.RecordLeaseRenewed`).
  - `one_shot.rs:1270-1298` `stopped` scans for `StopRequested`.
  - `launcher.rs:1203-1219` `folded` uses `runs::apply` but drops decode errors and ignores tombstones, whereas `one_shot.rs:521` uses `since_closed`.
  - The name-claim fold is written twice, with different error handling (`one_shot.rs:475-485` propagates, `:975-982` ignores).
  - `session_state` (`one_shot.rs:507-533`) is a private fold.
- Target: `runs::fold(pages) -> RunState` and `sessions::fold`, `names::fold`, exported by the domains with the tombstone rule inside. Questions become `state.ended()`, `state.stop_reason()`, `claim.holder()`.
- Deletes: ≈110 lines here. Stored data: none. Risk: low.
- Test: one property test, fold-after-tombstone, shared by every caller.

**S01-8. Session id as `String` in half the types creates an impossible state with its own types.** VERIFIED.
- Evidence: `launcher.rs:942-956` (`Skipped`), `1087-1089`, `1135-1140` (`Followed::Skipped`), `414-417` (`BadSession`); `facts.rs:527`; `one_shot.rs:1312`. Commit f26420557 added the path.
- Nine copies of Uuid → hyphenated text: `one_shot.rs:1604`; `facts.rs:78`; `launcher.rs:373, 432, 1071`; `stamp.rs:19`; `capture.rs:426`; `hold.rs:885`; `hook_commands.rs:128`.
- About 17 hand-built `Cover { domain, root, edition: None }` (g78).
- Target: `SessionId` and `RunId` newtypes with `.cover()` and `Display`, parsed once at the boundary.
- Deletes: `Skipped`, `Followed`, `BadSession`, `RunError::IdInvalid`, the text helpers; ≈150 lines. Risk: low.

**S01-9. Fact plumbing written per enum.** VERIFIED.
- Evidence:
  - `facts.rs` has five identical "answered → Recorded / dead-lettered → Parked" matches (`:399, 421, 494, 506, 544`).
  - Two book builders (`facts.rs:169`, `capture.rs:536`) plus `sessions::fact_book`.
  - `BindEngineSession` is both `RunnerFact::EngineSessionBound` (key at `facts.rs:231`, no empty-id case) and `Observation::Bound` (`capture.rs:475-478`, with the `path:` case); a fourth copy of the key is in `fakes.rs`.
  - `Observation` has three parallel 24-arm tables (`external_id`, `payload`, the `is_capture_fact` list at `capture.rs:603-625`). `RunnerFact` has four.
- Target: a `KeyedFact` trait on the domain messages (`stream()`, `key(ids)`), implemented or derived beside each fact in its domain, and one `record(fact)`.
- Deletes: ≈250 lines; `RunnerFact`, `ModelFact` and the payload tables go. Stored data: none (the keys must stay byte-identical; pin with a golden test).

**S01-10. Two hook delivery policies.** VERIFIED in slice; the wiring site was read (`ctxloom-wiring/src/sessions.rs:418-445`).
- Evidence: `Capture` (`capture.rs:640-702`) delivers and drops, splitting the budget by division. `Holding`/`Flush` (`hold.rs`) is the outbox. `Capture` is live only for a hook whose environment names an endpoint (the container arrival, OD-13).
- `runs-application` holds this client-side policy beside the daemon gates ([13-F10]).
- Target: one policy, `Holding` with a `NoHold` store for the container case, in a client crate.
- Deletes: `Capture`, `Report`, `Attempt`, `HookRecording`; ≈110 lines. Rulings: s4-Q14, H-Q1/2/5, H3, OD-13. Risk: low.

**S01-11. `LaunchSpec` is a stringly record with a hand-rolled codec.** VERIFIED for `record.rs`; readers of `runtime`, `client_program` and `user_settings_sequence` outside the slice were not traced.
- Evidence:
  - `record.rs:86-156`: hooks as a JSON string inside a proto.
  - Words for enums: `session_home`, `auth`, `statusline` (`:179, 268-287, 332-341`).
  - `engine_env` as `VAR=template` lines with a "record from before templates" branch (`:378-389`).
  - Permissions live in `Grant`, not the spec (`:413-417`).
  - `Recording.runtime` is written (`"host"` for a child that may be contained) and not read by `order_of`. `runner_started` always says `HOST_WORD` (`launcher.rs:824`).
  - `client_program.name` is hard-coded `"ctxloom"` (`:356`) against ruling 163.
- Target: typed proto fields; `spec_of`/`order_of` become derived conversions.
- Deletes: ≈150 lines. Stored data: `LaunchSpec` changes shape (upcaster). Risk: medium.

**S01-12. Diagnostic boilerplate.** `run-application/error.rs` (255), `run-launcher/error.rs` (133), `runs-application/error.rs` (139) and three identical structs in `redelivered.rs:14-101` are hand-written `code`/`args`/`Display`/samples. A derive covers about 350 of about 600 lines. `redelivered.rs` is not launch code: its users are `daemon-api`, and `HOOK_CONTEXT_BUDGET` is defined a second time in `setup-application/delivery.rs:21` (D15).

#### 3. Dead code and one-caller list

- `runs-application/src/feeds.rs` (whole file: `Feeds`, `Follow`, `Cursor`) and `gate.rs:28 owns`: no production caller.
- `facts.rs:57 ModelFact` and `:308-355`: no production caller.
- `identity.rs:9 Role`, `:28 role()`: no caller. `Identity.depth` is 0 at every construction in slice.
- `facts.rs:415 Facts::observe`, `:436 launch_failed`: no production caller found.
- `enqueue.rs:74 Evidence::passing`: tests only. `:149` `session_runtime: String::new()`: "evidence no caller gathers yet".
- `run-launcher/error.rs:12 LaunchError::Record`: never constructed. `NoEditor` and the `LaunchKind::Editor` arm (`launch.rs:401`): refusal only.
- `launcher.rs:212 holder()`, `:217 lease_seconds()`, `:263 parks_turns()`: no production caller.
- `launch.rs:50 LaunchRequest.session_id`: `None` at both constructors. `child_permissions`: default at both.
- `home.rs:60 set_up_home` is pub with only in-crate callers; `credential.rs links_on` likewise.
- `run_gate.rs` (`RunGate`, `RunFacts`, `ChildEvidence`, `ChildPlans`, `run_allowlist`) and `stamp.rs stamped`: tests only (S01-6).
- `loadout.rs:8 once`: duplicate of `daemon-application/reactions.rs:28` (g194).
- `user_gate.rs:72-74`: lease facts are in the allowlist under a comment that names only the three reports.

#### 4. Stale docs/comments

- `runs-application/src/lib.rs:21-22`: "RED: every body is a stub". Nothing is a stub.
- `run-launcher/src/lib.rs:8-10` and `launcher.rs:33-43`: say `step` sweeps lost runs by probing locks and the enqueuer holds a "run lock table". `step` sweeps nothing; `Reaper` "judges nothing"; ownership is the lease.
- `one_shot.rs:5-14, 575-580, 1008`: "the run's own lock is taken / let go". No run lock exists.
- `one_shot.rs:461-463`: says the launcher's step sweeps dead owners; it launches (S01-3).
- `launcher.rs:310-312`: "whose order this process holds". No order is held; the filter is the lease holder.
- `launcher.rs:722-724` and `launch.rs:63`: "the launcher takes none"; the daemon's terminal host fills `session_lock` later (`terminal.rs:324`).
- `facts.rs:463-474`: runner-lost and orphaned described by lock probes.
- `facts.rs:45-48`, `capture.rs:13-14`: "the hook holds the RUNNER's credential", superseded by one principal.
- `stamp.rs:5-6`: "not yet placed: the daemon's gate … stamps nothing" is true and is the L4 bug.
- `run-application/src/lib.rs:7-9`: "a saved session's resume … arrives with its step"; resume is implemented at `one_shot.rs:439`.
- `enqueue.rs:30`: "None for a run whose launcher is handed its inputs another way". Every production caller I saw (`one_shot.rs:849`, `daemon.rs` ≈1683) passes `Some`; a missing spec ends the run `NoSpec`.

#### 5. Rulings cited

- 26, 51: a child's turn facts are its hooks' alone (`launcher.rs:26, 471`).
- 53, 73, 73a-h, 152: pre-launch checks judged by the run's enqueue on evidence; refusal order and exits (`one_shot.rs`, `error.rs`, `enqueue.rs`).
- 57, 73d: forced engine; an undriven engine is still planned (`one_shot.rs:268, 558`).
- 69, 80, 168, 2026-11-08 item 8, 2026-11-12: login sharing (`credential.rs`).
- 78b, 2026-11-27: owned env names; templates; dotenv (`launch.rs`, `order.rs`).
- 85, 93, 95, 100: incarnation end; orphaned versus runner-lost.
- 86, 92, defects 1 and 3: run and session locks; directory-taken names.
- 87a: events are the record; no transcript file.
- 94c: destroyed session keeps its claim.
- 101: no inbox.
- 112, 113, 167, 169, 163: session home is HOME; merges; seeds; left-out settings; hook program by file name.
- 114: a stop wins over the turn's result (`one_shot.rs:1267`).
- 115: resume and incarnation.
- 131: store closed once the parts are dropped.
- 133-137: permissions document verbatim.
- 2026-11-04: bind is a fact; model supplies no ids.
- 2026-11-09 item 17: `EdgeCommands`.
- 2026-11-12 "one session-setup path", Q1-Q3: worktrees.
- 2026-11-15, H-Q9: nothing bound at exit.
- 2026-11-17, step 9: grant journaled.
- 2026-11-18: hook budget 10,000.
- 2026-11-19: parked wait.
- 2026-11-21: child findings in evidence.
- 2026-11-25, 2026-11-27, P3: spec recorded, sealed; settings stream.
- 2026-12-02: child permissions document.
- 2026-12-03: client boundary.
- s4-Q3, Q8, Q11, Q14, U4, U5, U7; H-Q1, Q2, Q5, H2, H3; T10, T12, T16, T19, T21; P5; D17a, D18, D28 S-b/S-f; OD-6, 13, 19, 38, 41; S11, S16-S18, S28.

#### 6. Coverage ledger

Read in full:
- run-application: `lib.rs` 30, `wire.rs` 36, `hosted.rs` 123, `loadout.rs` 48, `error.rs` 255, `settings_log.rs` 132, `credential.rs` 216, `one_shot.rs` 1612.
- run-launcher: `lib.rs` 48, `order.rs` 86, `redelivered.rs` 143, `launcher.rs` 1223, `error.rs` 133, `record.rs` 461, `launch.rs` 409, `workspace.rs` 119, `home.rs` 314. `fakes.rs` 1181 was read with blank lines stripped and lines cut at 140-150 columns.
- runs-application: `lib.rs` 67, `stamp.rs` 55, `enqueue.rs` 185, `run_gate.rs` 217, `user_gate.rs` 148, `gate.rs` 30, `identity.rs` 53, `diagnostic.rs` 29, `feeds.rs` 118, `hook_commands.rs` 206, `facts.rs` 567, `hold.rs` 900, `capture.rs` 706, `error.rs` 139.

Not read:
- Every `*.test.rs` in the slice.
- The engine adapters.
- `daemon.rs` outside 1614-1770, 2013-2062, 2140-2262.
- `caller.rs` beyond a grep.
- The pending-launches projector.
- The reprise JSON was not queried.

"No production caller" claims rest on workspace greps of `crates/` excluding test files.


---

#### S06 report: daemon-api, serving half

##### 1. Concept map
- **RPC table**: `Calls` (trait, `server.rs:158-438`) has one production implementor, `Api<E>` (`:498-1181`), and one test fake (`daemon-api-grpc/src/lib.test.rs:43`).
- **Admission**: `open()` / `creating()` / neither, chosen per method by hand; half of the lifecycle whose state is `Hosting` (implemented by `serve.rs` `Shared`).
- **Standing notices**: `warnings()` on every answer (OD-55), `as_of(projectors)` on reads, both derived from `Hosting::projections_behind`.
- **Session view**: `v1::Session`, joined per call from the index, pending-messages, board, timelines, the lock file, the trust index and a library read from disk.
- **Tails**: five "from position N, woken by a fold" readers plus one channel stream.
- **Agent inputs at a hook**: messages, the outbox-clear line and owed context, each with its own record/hand discipline.
- **Launch requests**: one-shot, terminal, child hand-off and titler, each building its own `HostRequest` or `HandingOff`.
- **Keyed commands through the Edge**: actions, name claims, approvals, watch open/close, hook facts.
- This slice owns no facts. It writes `projects`, `project-names`, `approval-names`, `approvals`, `sessions` (`WatchOpened/Closed`, `OutboxNoticeSaid`, `ContextRedelivered`, `DeliverMessages`, `CloseSession`, `SendMessage`) and `runs` (`RequestStop`).

##### 2. Cruft items

**S06-1. `Api` is a partially constructible object; `Calls` is a trait for one implementor. VERIFIED** (the test call sites of the builders were not read)
- Evidence: 22 `Option<...>` fields (`server.rs:1257-1334`), 19 `#[must_use]` builders (`:1336-1560`, `watch.rs:126`), and about 20 "this daemon X no Y" failure arms (`runs.rs:113`, `terminal.rs:35`, `approvals.rs:98`, `hand_off.rs:204-211`, `watch.rs:141`, `reactions.rs:160,392`). Production sets every one (`ctxloom-daemon/src/serve.rs:957-1341`).
- `Calls` carries 42 hand-written `not_served` defaults (`:160-438`), and its implementation is 66 wrappers, about 45 of them `Box::pin(async move { self.open()?; Api::x(self, request).await })`.
- `redeliver_context` returns an empty answer when `deliveries` is unset (`reactions.rs:160-163`), so a mis-wired daemon looks like "owed nothing".
- Lesson: an "unconfigured" mode exists only so tests can build a fraction of the API.
- Target: `Parts` holds every port non-optional; one RPC table (the proto service plus a macro, as `library_reads!` already does) generates the dispatch; tests use one shared fake world.
- Deletes: about 280 lines of trait defaults, 230 of builders, 60 of unset arms, 350 of wrappers; roughly 900 production lines.
- Rulings: none. Stored data: none. Risk: low, test churn.
- Test: a compile-time table test that every RPC in `daemon.proto` has exactly one row with an admission class and a run-scope flag.

**S06-2. Admission, run scope and as-of are three hand tables keyed by RPC name, in three places. VERIFIED**
- Evidence:
  - Admission is 16 `self.open()?` and 2 `creating()` in the `Calls` wrappers, another 10 inside use-case bodies (`clean.rs:103`, `foreign.rs:207`, `setup_reads.rs:57`, `worktrees.rs:47`, `distill.rs:293`, `library_writes.rs:178`, `init.rs:316`, `deps_writes.rs:359,451`, `containers.rs:95`), a string compare `stringify!($rpc) != "GetConfig"` (`server.rs:1238-1244`), and a prose list of exceptions (`:484-497`) naming an RPC that no longer exists.
  - Run scope is `RUN_SCOPED: &[&str]` (`run_scope.rs:24-41`).
  - As-of is `SESSION_READS`, `SESSION_DETAIL_READS` and friends in the adapter (`daemon-api-grpc/src/lib.rs:703-707`), naming projectors by string apart from the use case that reads them. Already wrong: `GetSession`, list and search also read the trust index and the board through `TitlingOff`; list declares only `session-index`.
  - `open()` is a check with no hold: `hosting.draining()` is read and the call proceeds (T6, L1). `stop_daemon` (`server.rs:1766-1787`) reads `daemon.runs` and then calls `hosting.stop`, a check-then-act across the same gap.
- Target: one `Lifecycle` (L1) hands out an admission permit, `admit(class) -> Result<Permit>`, held for the call. Each RPC row declares `{admission: Always|Serving|Creating, run_scoped, reads}`, or better, a read returns `Read<T>` carrying the positions it used (already the type for library reads) so as-of is derived.
- Deletes: about 120 lines here plus the adapter tables; closes T6 structurally.
- Rulings: OD-54, OD-55, OD-62, D6, owner 2026-11-15 (names served while draining), owner 2026-11-17 (home gone), s4-Q4. Stored data: none. Risk: medium, drain semantics.
- Test: a table test over every RPC and phase asserting refusal or admission; a loom-style test that an admitted `CreateRun` blocks `stop` until its permit drops.

**S06-3. One concept, "tail from position N, woken by commit", has five pump shapes. VERIFIED**
- Evidence. The idiom "read position; read; if nothing, `changed(position).await`" is hand-written at:
  - `run_log.rs:67-78`: `RunLog::grown`, whose doorbell is any board fold, and which re-reads the whole stream; `read` and `over` each call `derive(pages(run))` again (T12, 4-F4). `pages` uses `.unwrap_or_default()` (`:46`), so a store error becomes a silent hang.
  - `reactions.rs:71-95`: `LibraryTail`, a cursor over a ring log with a gap error.
  - `watch.rs:68-88`: `SessionTail`, a level diff over two models; the keepalive lives in the adapter.
  - `approvals.rs:369-379`: `wait_approval`, a unary loop.
  - `top.rs:590-669`: `TopStream`, a full-view diff over three models plus SETTLE.
- Three hand-rolled `poll_fn` any-of joins (`watch.rs:77-86`, `top.rs:603-611`, `:650-664`) and the `Timer` port (`top.rs:33-37`) exist because "the application owns no runtime", yet `watch.rs:110` calls `tokio::runtime::Handle::try_current()` (L7, 4-F9).
- The adapter repeats the task, channel and `select!` pump five times (`daemon-api-grpc/src/lib.rs:1033-1160`, `:1267-1290`).
- End markers differ: `Option`, `Result<Vec>`, never-ends, and the `ended` flag.
- Target: one `Tail<S: Source>` where `Source` is `{position(); read_since(cursor) -> (items, cursor); changed(position)}`, with one `any_changed([..])` in held-projection and one adapter pump. A per-stream tail gets a per-stream doorbell and an incremental read at `from`, not 0.
- Deletes: about 150 lines here, about 120 in the adapter, plus the `Timer` port.
- Rulings: owner 2026-11-18 (no polling), "pattern 2 of the messages-only design", owner 2026-11-27 Q5 (resume at sequence), s4-Q7. Stored data: none. Risk: medium.
- Test: one generic contract test (nothing lost between read and wait; resume at N yields N.. once; drop cancels) instantiated for all five sources.

**S06-4. SETTLE, the lock-file probe and `end_time` blanking: liveness is not a fact. VERIFIED here; holders per 4-F1**
- Evidence:
  - `top.rs:27-31` and `:586-616` re-look three times after every wake, because "a session's lock is let go just after the fold that says its run ended, and nothing folds that" (commit d2bad6903, 2026-11-23).
  - `state_resource` (`server.rs:2113-2125`) probes the flock per record per refresh (T2, T4) and then blanks `end_time` when Live, because "a resumed one keeps its last run's stamp". That is a run fact stored on the session record.
  - Liveness is judged seven ways in this slice:
    1. the lock probe (`SessionStates::state`);
    2. `Hosting::hosted()`, which is round children plus `board.live_runs` (`serve.rs:2321-2346`), used by `open`, `stop_daemon` and `handing_over`;
    3. `Hosting::frontends()` (leases);
    4. `timelines.is_working` (`top.rs:207`);
    5. the board's `wakeable` flag (the watch-open fact), plus `Recorded::drop` (`watch.rs:108-121`), a `Drop` that spawns an unjoined command;
    6. `record.incarnation` with `board.run(..).state.ended` (`server.rs:1988-1991`, scanning `(1..=incarnation).rev()` for want of "latest run");
    7. `held.closed`.
  - `stop_session` (`actions.rs:191-198`) decides "terminal, not hosted" from `held.owner.is_empty()`. That is the exemplar's proxy: an ownerless hosted one-shot would be refused `PrimaryIsNotHosted`, although the run's mode is on the board (INFERRED for the one-shot outcome; I did not trace one through `OwnLaunched`).
  - `hook_messages` (`hook_context.rs:165`) and `shown::failure_of(child)` use the same owner-means-hosted proxy.
- Target: liveness is the run stream's lease/ended facts (D3), folded once. `Session.state`, `activity`, `end_time` and `hosted` all derive from "current run of session" on one projection. The lock file is a crash detector that records `RunEnded(RunnerLost)`, never a read path.
- Deletes: SETTLE and `Timer` (about 60 lines), `SessionStates` (port, adapter and probe on the read path), `state_of`, the blanking; fixes T2, T4, 4-F3 by construction.
- Rulings: none cited for SETTLE. Stored data: none new if lease facts already exist (commit 5fdd215ff, P5 "leases as facts"). Risk: medium-high (terminal runs whose frontend holds the lock).
- Test: fold `RunEnded` and the very next `WatchTop` event says ENDED with no timer in the test; kill -9 a holder and the sweep's `RunEnded` produces the same event.

**S06-5. `v1::Session` is joined by hand in two places from up to six sources; `TitlingOff` reads a library from disk inside reads. VERIFIED**
- Evidence:
  - `get_session` (`server.rs:1938-2004`) takes four locks in turn ("one projection's lock at a time").
  - `under()`/`resource()` (`:2008-2060`) and `Scene::sessions` (`top.rs:164-222`) are two builders with different fields (4-F7): only top fills outbox and activity, only get fills pending, grant and wake, and `state_change_time` has two derivations.
  - The view filter exists twice (`shown_in_state`, `server.rs:2160-2171`, versus `Scene::matches`, `top.rs:249-279`), and the client re-implements it (D14b).
  - The parent parse exists twice (`server.rs:2030-2039`, `top.rs:42-51`).
  - `TitlingOff::mark` (`titles.rs:136-178`) builds the project library from disk (5-F1). Beyond `top`, it runs on `get_session` (`server.rs:1959`) and therefore twice inside each `close_session` and `stop_session` (`actions.rs:150,173,185,215`), and on every list and search (`server.rs:2057`).
  - The comment says "titling off is never an event" (commit b29ff8768, 2026-12-01). The cost is a config evaluation on the hot read path, and a third titling-agent derivation (5-F8).
- Target: one `SessionView` projection (or one function over one consistent snapshot) with one filter. "Titling configured" is a property of the observed checkout (the library-checkout model already folds the trees) or is answered only by a `detail` read, never per row per refresh.
- Deletes: about 250 lines (`under`/`resource`, the duplicate filter, apply-activity and outbox glue, the `TitlingOff` struct).
- Rulings: owner 2026-12-01 (titling off derived, not recorded), step 9 owner 2026-11-17 (`session show` latest run), D30. Stored data: none, or one checkout-level derived field. Risk: low-medium.
- Test: for a fixture world, the session in `WatchTop`'s snapshot equals `GetSession`'s, field for field, and a `Libraries` fake asserts zero reads during list and top.

**S06-6. One hook RPC, three delivery disciplines, two budgets; rule 6 is held by convention for two of them. VERIFIED** (the engine side was read only at `engine-claude/src/drive.rs:227-238`)
- Evidence, all inside `deliver_hook_context`:
  - (a) Messages are read, handed, then recorded by a second RPC, `AcknowledgeHookDelivery` (`hook_context.rs:158-257`): at-least-once, no `Recorded` token. `docs/architecture.md` §2 says a turn's messages are "the one input that is at-least-once".
  - (b) The outbox-clear line is recorded then handed by comparing the raw `DeliveryOutcome` (`:128-154`); there is no `Gate` variant and no token.
  - (c) Owed context is recorded, a token is made and passed to `feed.hand_context` (`reactions.rs:347-361`), which for claude is `carries_context(hook).then(|| context.to_string())`, an identity that consumes the token.
  - The budget is `run_launcher::HOOK_CONTEXT_BUDGET` in `budget_of` (`reactions.rs:48-53`) and `setup_application::HOOK_CONTEXT_BUDGET` in the arithmetic (`hook_context.rs:66,72`), where "used" is computed as `CONST - remaining(parts)` twice (4-F7, D15). The 10,000 is claude's cap (`setup-application/src/delivery.rs:5`): engine knowledge with no engine owner (L6).
  - `HookContext.delivered` is always `Vec::new()` (`:89`).
  - `claude_options` is applied to every engine's ask (`approvals.rs:176`).
- Target: one `HookFeed` step, `offer(parts) -> Offer` over a `Budget` value (`take(&str) -> bool`) obtained from the engine's feed (`AgentFeed::hook_budget(hook)`). Each part is a typed input with a declared guarantee (`AtMostOnce(Gate)` or `AtLeastOnce { ack }`), and the docs list messages-at-hook as the second at-least-once input.
- Deletes: one constant, about 40 lines of budget arithmetic, the dead `delivered` field.
- Rulings: owner budget 2026-11-18 (20 ms p95), owner 2026-11-19 ("tolerate duplicates, not losses"), coordinator ruling 2026-11-19 (sender), Q-N6, rule 6, owner 2026-11-18 (observe on need, `HOOK_TRUST_SECONDS`). Stored data: none; `HookContext.delivered` could be reserved. Risk: low.
- Test: a property test that for any message, clear and context sizes, the composed length is at most the engine's budget and every id not in `offered` remains pending.

**S06-7. `CreateHandOff`: the daemon plans a launch, hands the plan to the client, and the client hands it back. VERIFIED here; the client half per L4/12-F5**
- Evidence:
  - `hand_off.rs:193-320` plans, runs `runs::pre_launch_refusal` on a fabricated `EnqueueRun{incarnation:1, spec:None, ..}` (`:288-305`, 5-F9), seals the environment and returns it for the caller to put on `LaunchChild`.
  - Four launch-request builders sit in this half: `one_shot_request` (`runs.rs:127-153`), `create_terminal` (`terminal.rs:42-70`, the same 25 lines), `title_request` (`titles.rs:44-118`), `HandingOff` (`hand_off.rs:269-285`).
  - Two "created or ended" folders are identical (`runs.rs:60-72`, `terminal.rs:88-101`); `run_name` exists twice (`runs.rs:24`, `terminal.rs:24`).
- hand_off versus hand_over: two things, not one. Hand-off is a child's launch inputs; hand-over is a draining daemon passing children to its successor (OD-54). The near-identical names (`HandingOff` and `HandingOver` exported side by side in `lib.rs:106-107`) are a hazard. Under the AgentLaunched ruling hand-off disappears, which frees the word.
- Target: one `Launch` use case in the daemon (`LaunchRequest{owner: Option, mode, caller env}`), with one planner, one pre-launch judge on the real command, and one recorded `AgentLaunched`. The client names resources only.
- Deletes: `hand_off.rs` (about 320 lines), `terminal.rs` mostly (about 80), `LaunchPlans`, the `CreateHandOff` RPC and its `HandOff` message.
- Rulings: owner 2026-11-25 (inputs ride the event), rulings 53 and 73e, step 8 Q1/U2/D8, T6/S10, OD-62. Stored data: the `HandOff`/`HandOffValue` wire messages go; `LaunchChild` changes shape as already ruled. Risk: tied to the exemplar's rewrite.
- Test: `Launch{owner: Some}` and `Launch{owner: None}` with the same loadout produce the same plan and the same deny list, and a refused launch leaves zero events.

**S06-8. Read-your-write by private refold; the run stream folded by hand again. VERIFIED**
- Evidence:
  - `approvals.rs:247-271` (`recorded`) re-reads the ask stream and folds a private `ApprovalIndex` to answer what it just wrote.
  - `server.rs:1892-1911` (`project`) folds the project stream twice per `ResolveProject`.
  - `approvals.rs:206-241` (`recorded_ask`) reads a whole run stream per `CreateApproval` to pick `RunEnqueued.spec.approval_timeout_seconds`. This is a seventh hand fold, not in D4's list; `run_log.rs:167` (`derive`) is the one D4 does list.
  - `close_session` computes `applied && !held.closed` from a read made before the write (`actions.rs:150-178`): a time-of-check race, and a rule the aggregate should answer.
- Target: `handle()` returns the committed position and `projection.at(position).await` answers from the warm model. Run facts are read through `runs::apply` (one fold) or the board.
- Deletes: about 90 lines.
- Rulings: owner 2026-11-30 (console actions as daemon RPCs, "no domain logic added"), ruling 142, D10, Q-A, S29. Stored data: none. Risk: low.
- Test: `CreateApproval` then `GetApproval` are equal with a fold deliberately delayed.

**S06-9. Diagnostic, notice and lookup boilerplate. VERIFIED**
- Evidence:
  - Seven diagnostics each hand-write Display, Error, `Diagnostic` and a `notice()`: `start_up.rs`, `as_of.rs`, `projection_behind.rs`, `hand_over.rs`, `watch_gap.rs`, `run_scope.rs:52-84`, `shown.rs:24-81`. That is about 300 lines for about 60 of content. `notice()` is identical five times, a sixth copy is inline at `server.rs:1464-1471`, and `shown.rs:105` is a seventh (reprise g129/g43).
  - "Parse a session name, `find_by_id`, else `SessionNotFound`" appears about nine times (`server.rs:1567-1576,1947-1955`; `top.rs:56-63,71-80`; `watch.rs:144-151`; `hook_context.rs:48-64,203-218`; `reactions.rs:165-183`; `approvals.rs:113-117`).
  - `NameInvalid{reason:"shape"}` is built by hand six times beside `invalid()`.
  - The session cover is built from a uuid parse three times (`hook_context.rs:133-141,234-241`; `reactions.rs:434-441`) beside `SessionName::root()`.
  - The `edge.handle` error mapping is written five times (`server.rs:1882`, `actions.rs:95`, `approvals.rs:185`, `hook_context.rs:247`, and the claim loops).
  - Two mint-and-claim-a-name loops (`server.rs:1847-1878`, `approvals.rs:276-314`; 4-F8).
  - `/remotes/` is parsed three times (`server.rs:972,1001,1026`; D10).
  - Enum-in, enum-out ports (`DepsAsk/DepsAnswer`, `ForeignAsk/Answer`, `SetupRead/Answer`) force 17 unreachable "answered {other:?}" arms (`server.rs:814-1158`, `misanswered`, `unanswered`).
- Target: `#[derive(Diagnostic)]` plus `impl From<&dyn Diagnostic> for v1::Notice`; `self.session(&name)`; `self.command(book)`; one `claim_name(domain, candidates)`; typed asks (`trait Ask { type Answer }`).
- Deletes: about 450 lines. Stored data: none. Risk: low.
- Test: the existing catalog test stays green; one test that every refusal path for an unknown session yields the same `SessionNotFound`.

**S06-10. `Calls::warnings()` on every answer takes several model locks. VERIFIED here; the cost of `Held::behind` per T3**
- Evidence: `Warned` (`daemon-api-grpc/src/lib.rs:345`) calls `Api::warnings` (`server.rs:1675-1690`) on every response. That reads `start_up_failed`, `projections_behind` (every projector), and `draining`, then `hosted()` (board, index and round locks). `open()` computes `hosted()` again only while draining. This includes the 20 ms hook RPC.
- Target: the lifecycle publishes one immutable `Standing { phase, warnings }` snapshot (`Arc` swap) updated on change; answers clone it.
- Deletes: little; removes a lock path from every call.
- Rulings: OD-52, OD-54, OD-55. Stored data: none. Risk: low.
- Test: with a model lock held by a test, a unary RPC still answers.

##### 3. Dead code and one-caller list
- `server.rs:160-438`, the `Calls` defaults: used by one test fake only.
- `server.rs:406-420`, `write_distilled` and `title_request` on `Calls`: not RPCs; the daemon loop calls back through the "one method per RPC" trait.
- `server.rs:57-59,73-75,94-96`, `Hosting::frontends/readiness/rounds` defaults: for fakes (and a `mutants::skip`).
- `server.rs:1657,1663`, `clients: 0` and `health: Unspecified`: constants here (INFERRED: no other writer searched for).
- `server.rs:2086,2109` and `approvals.rs` list, `next_page_token`: always empty, paging never built.
- `hook_context.rs:89`, `HookContext.delivered`: always empty since the ack split.
- `actions.rs:128`, `record_unwakeable: false`: constant at this site.
- `run_log.rs:104-144` (`RunStream::told`, `Listed`) and `watch.rs:36-49` (`SessionTail::idle`): production code that exists for the adapter's tests, not cfg-gated; `SessionTail._open` is an `Option<Box<dyn Any>>` for the same reason.
- `server.rs:2155`, `in_state`: one caller.
- `server.rs:1629`, `registered_project`: `async` with no await; `get_daemon` (`:1640`) is an async wrapper over `daemon()`.
- `runs.rs:76-80`, `unimplemented("CreateRun(MODE_UNSPECIFIED)")`: its only use.
- `actions.rs:28-36`, `delivery_of`: a copy of `daemon-api-client/src/caller.rs:255` (D14b).
- `server.rs:1295`, `write_dies_at`: a test kill switch as a production field, also poked from `actions.rs:98`.

##### 4. Stale docs and comments
- `lib.rs:18-31,51,56`: lists `reconcile`, `Client`, `SessionReads`, `Caller`, `TrustWrites`, `ApprovalAnswers` as this crate's; none are defined here (split out at 55f731551).
- `server.rs:485,1267,1724`, `server.test.rs:993`, `daemon-api-grpc/src/lib.test.rs:1175`: name `DeleteHandOff`; no such RPC or method exists, since hand-off "keeps nothing".
- `server.rs:1266`: "where a child's hand-off is planned and kept"; `hand_off.rs:8` says it keeps nothing. `hand_off.rs:191` says "then its hand-off written"; nothing is written.
- `server.rs:1530-1535`: the `#[must_use]` and doc of `hosting_one_shots` sit on `shared()`, and `hosting_one_shots` (`:1541`) has neither.
- `reactions.rs:142-146`: "the loop's next round awaited"; the body (`:186-189`) says "No round is awaited".
- `server.rs:1-6`: "nothing replays the store per call"; `project()` and the approvals `recorded` / `recorded_ask` do.
- `top.rs:1-6`: "it never polls"; SETTLE is a timed re-look. `top.rs:33`: "the application owns no runtime"; `watch.rs:110` uses a tokio handle.
- `server.rs:156-157`: "one method per RPC served"; see section 3.
- `runs.rs:93-95` and `:76`: "a TERMINAL run is U5's (its arm below is where it is built)" and "does not serve yet" are scaffolding language for built code.
- `hook_context.rs:263` and `top.rs:1`: "DRAFT" on shipped paths.
- `run_log.rs:3-5`: "`WatchRun` and `GetRun` read the run's stream"; `GetRun` reads the board and index (`runs.rs:179-203`). It also names `RunReported`, removed in fa5ba74f1.

##### 5. Rulings cited
- OD-52: a daemon whose start-up catch-up failed still serves and warns. `start_up.rs`, `server.rs:79`.
- OD-54: drain hands children over and warns at once; time left (owner 2026-12-03). `hand_over.rs`, `server.rs:62-78,1692,1760`.
- OD-55: standing warnings on every answer. `server.rs:421,1673`.
- OD-60 / owner 2026-11-17: home gone, never create files; `creating()`. `server.rs:84,1745`.
- OD-62: new invocations are refused while draining; watches of started work are not. `server.rs:493`.
- Owner 2026-11-15: project names served while draining. `server.rs:487`.
- D6: approvals served while draining. `approvals.rs:10`.
- Owner 2026-11-12: `ResolveProject` is register-or-recheck. `server.rs:1789`. S54: project harp.
- Owner 2026-11-18 (terminal wake): `watch.rs:1`. Owner 2026-11-18 (no polling, observe on need; five-minute hook trust): `reactions.rs:3-8,37`. Owner budget 2026-11-18 (20 ms): `hook_context.rs:1`.
- Owner 2026-11-19 (at-least-once messages, ack after flush) and coordinator ruling 2026-11-19 (sender): `hook_context.rs:8,263`.
- Q-N6 / rule 6: the outbox-clear line is gated. `hook_context.rs:95`.
- Owner 2026-11-25: launch inputs ride the event. `hand_off.rs:24`. Rulings 53, 73e: pre-launch credential checks. `hand_off.rs:20`. Step 8 Q1/D8/U2: target project trust.
- Owner 2026-11-30: console actions are daemon RPCs with no domain logic. `actions.rs:1`.
- Owner 2026-11-17 (step 9): `session show` latest run. `shown.rs:1`.
- Owner 2026-12-03: container verbs run as the daemon. `server.rs:1323`.
- Owner 2026-11-28: the distill write is the loop's. `server.rs:404`.
- Ruling 142, D9/D10, Q7, Q-A, S27, S29: approvals. `approvals.rs`.
- Design 8.1: run-scope table, deny by default. `run_scope.rs`.
- Owner 2026-11-27 Q5: top log resume at sequence. `top.test.rs:636`. s4-Q7: a leaving watcher changes nothing. Adapter.
- Owner 2026-12-01 (commit b29ff8768): titling off is derived, never recorded. `titles.rs:8-10`.
- M3 (stamp), M5 (purge build), S7 (client env), S12 (`even_if_live`), S19/S20 (stop).

##### 6. Coverage ledger
Read in full (production): `server.rs` 2175, `top.rs` 672, `watch.rs` 181, `watch_gap.rs` 43, `runs.rs` 222, `run_log.rs` 326, `run_scope.rs` 96, `approvals.rs` 388, `hook_context.rs` 299, `reactions.rs` 456, `terminal.rs` 106, `titles.rs` 196, `as_of.rs` 88, `projection_behind.rs` 86, `lib.rs` 166, `start_up.rs` 59, `hand_off.rs` 322, `hand_over.rs` 68, `actions.rs` 269, `shown.rs` 187. Total 6,405.

Read outside the slice, in part:
- `daemon-application/src/tail.rs:1-140` (`RunTail`);
- `daemon-api-grpc/src/lib.rs:320-350, 703-713, 1030-1165, 1262-1295`;
- `ctxloom-daemon/src/serve.rs:2316-2350, 2453-2470`, plus the builder call sites by grep;
- `agent-feed-port` `Gate` and the `hand_context` default; `engine-claude/src/drive.rs:227-238`;
- `docs/architecture.md` §1, §2 (first part), §3, §5;
- the fable review, lines 280-387 and the notes for slices 4 and 5; the limits inventory by grep only.

Not read:
- the slice's test files, beyond grep for rulings and `server.test.rs:985-1000`;
- `liveness`, `held-projection`, `session-policies::unheld`, `daemon_application::signal_of`, and the `OneShots` / `Terminals` bodies;
- the reprise JSON was not queried.


---

#### S10 read models: slice report

##### 1. Concept map

- One real concept: **a pure fold of stream books into queryable state**, held in memory behind `Held<M>` (held-projection, outside the slice).
- Nine crates are genuine read models; `deps` and `pin-changes` have no events and no fold.
- Stream to folder:
  - `sessions`: folded by five models (board, index, timeline, pending-messages, pending-launches).
  - `runs`: folded by three (board, pending-messages, pending-launches, with leases as a fourth hand-fold inside the last).
  - `approvals`: two (pending-approvals, timeline).
  - `projects`: index. `trust`: trust-index. `scheduler`: scheduler-due. `library`: library-checkout.
- Two models fold with the domain's own apply for sessions and runs: daemon-board (`SessionAggregate::apply`, `runs::apply`) and session-index (`SessionAggregate::apply`, `fold_project`). library-checkout also uses its domain's apply. The other three session/run folders hand-fold.
- The children list is derived in the domain, on the owner's stream (`crates/core/domain/sessions/src/daemon.rs:348-360`); models only copy it.
- Persistence: none. All nine are in-memory and refolded from sequence 0 at every daemon start.

**Per model** (paths below are relative to `crates/core/read-model/` unless they start with `crates/`):

| Model | Folds | Read by | Real read model? |
|---|---|---|---|
| daemon-board | session + run: aggregate state plus extras the state forgets (launches, clears, ends, first prompt, title hand-offs, ended turns, end detail) | daemon-application planner, lease and restart code; session-policies `plan.rs`; daemon-api `runs.rs`, `titles.rs`; `serve.rs:2327` | Yes. It is the model the others should be queries over. |
| session-index | session + projects: aggregate, transcript entries, loadout and owed context, project rows | daemon-api (server, top, destroy, approvals, hand_off, hook_context), reclaim sweep, `project_secrets.rs`, `daemon.rs:2000` | Fold yes. About 500 of its 1,600 lines are not a fold (S10-6). |
| session-timeline | session lifecycle + a second transcript fold + approvals | daemon-api `top.rs:202-208, 324` only | Yes, but a re-fold of what the index and pending-approvals already hold. |
| pending-messages | session (`MessageSent`, `SessionClosed`, `MessagesDelivered`) + run (turn queue, feed, end) | `daemon.rs:1397`, `feed.rs:242`, daemon-api `server.rs:1968` | Yes. Hand-folds closed-ness (D1). |
| pending-launches + leases | run (enqueue, runner started, ended, leases) + session (mint, loadout, bound, owed) | run-launcher `launcher.rs:333-338`; `daemon.rs:817, 907, 1027`; `lease.rs:64, 263` | Yes. Entirely a hand re-fold of `RunState`. |
| pending-approvals | approvals | daemon-api `approvals.rs` (also re-folded ad hoc at `:266`) | Yes, clean. |
| trust-index | trust | daemon-api `trust.rs`, launch judging | Yes, clean. |
| scheduler-due | scheduler | scheduler-loop through `ReadsDue`; `scheduling.rs` | Yes. Two holders (S10-8). |
| library-checkout | library, through `Library::apply_page` | library-api `observe.rs`, daemon-api writes and `reactions.rs:77`, `positions.rs` | Yes. Model for the rest: domain fold plus a small derived log. |
| deps | nothing | deps-application, deps-files, library-api | No. |
| pin-changes | nothing | deps-cli, deps-application | No. |

##### 2. Cruft items

**S10-1. Five folds of the session stream and three of the run stream; one "streams" model would do.** VERIFIED in slice.
- Evidence:
  - Per session, memory holds two full `SessionAggregate`s (`daemon-board/src/lib.rs:173`, `session-index/src/lib.rs:219`), a `Place` (`pending-launches/src/lib.rs:122-135`), an `Inbound` (`pending-messages/src/lib.rs:89-98`) and a timeline.
  - Every commit is decoded with `SessionEvent::from_any` five times.
  - Rule 2 ("projectors never talk") is why: a reader that needs session facts next to run facts (`PendingLaunch.project_dir/harp/engine/agent/resume`, `lib.rs:286-303`; `Carried.session` joined to `Inbound`) gets a private re-fold instead of a join.
  - Three projectors answer a view for the same session stream: board (`SessionState`, `:683`), index (`ctxloom.v1.Session`, `:646`), pending-messages (`Session` holding only `pending`, `:443`).
- Target: one `Streams` model holding `SessionState` and `RunState` per stream through the domain applies, plus small named extras. Pending launches, leases, started runs, owed incarnations, pending messages and `agent()` become query functions over it. Rule 2 already allows reusing pure fold functions.
- Deletes: pending-launches almost whole (about 450 of 604), about 150 of pending-messages, the board/index double state, and six of nine wrapper sets (S10-4). Roughly 900 production lines.
- Rulings: rule 2; P3 and owner ruling 2026-11-25 (`launchable` is a condition on folded state, kept as a query); ruling 93 (`started`).
- Stored data: none.
- Risk: lock contention on one model (4-F2, 3-F1). Copy rows out; do not add locks.
- Test: fold `RunEnqueued` before `SessionMinted` and `LoadoutRecorded` in every interleaving; `launchable()` is the same in each.

**S10-2. Hand-folds of the domain's state (D1, D4), per model.** VERIFIED.
- `pending-launches/src/leases.rs:82-121`: `Held{lease, started, ended}` duplicates `RunState.lease`, `runner_started`, `ended` (`crates/core/domain/runs/src/state.rs`). Drifted: `LeaseGraced` is not folded, while `LeaseRenewed` rewrites the listed ttl. Reuse deletes the file (146 lines); `open()` becomes a filter over `RunState`.
- `pending-launches/src/lib.rs:210-239`: `Stage{Waiting, Started, Past}` is `RunState.mode`, `runner_started`, `ended`. Reuse deletes the enum and `fold_run`. One gap: `RunState` keeps `grant` but not the enqueue's `spec`, so the model would keep one extra per run.
- `pending-launches/src/lib.rs:241-270`: `Place` re-folds mint, loadout and binding, all of which `SessionState` holds. Deleted by reuse.
- `pending-messages/src/lib.rs:290-292`: `closed` is set and never cleared (D1, 7a-F1). Reuse deletes three lines and the bug.
- `pending-messages` `Carried`: not a duplicate. The fed/unfed buffer is not in `RunState`; it stays as an extra. `RunState.turns[].message_ids/joined` overlaps `Carried.ids`; whether they are equivalent is INFERRED (the runs gate was not read).
- `session-index/src/lib.rs:370-436`: `Handed.covered` duplicates the aggregate's own `state.context` (`sessions/src/state.rs:104-107`; 7a-F7). Only the `owed` list is the index's.
- `session-index/src/lib.rs:291-309`: `ProjectRow` is `ProjectState` minus `removals`, rebuilt by a `mem::take` dance around `fold_project`. Hold `ProjectState`; about 35 lines go.
- `session-index/src/lib.rs:715-745`: `SessionRecord` is a 25-field copy of `SessionState`, cloned whole for every `records()` or `find()`.
- Not duplicating: board, library-checkout, pending-approvals, trust-index, scheduler-due. The last three domains export no state fold to reuse; pending-approvals' `expire_time` versus `approvals::expiry_at` is 7a-F12.
- Test for D1 as the review states it; for leases, `LeaseTaken, LeaseGraced{ttl}` gives `open()[0].ttl_seconds == ttl`.

**S10-3. The take-out-then-`?` fold (T9) and the two-phase contract.** VERIFIED.
- Take-out sites: `session-index/src/lib.rs:342/363`, `daemon-board/src/lib.rs:262/279` and `288/300`, `scheduler-due/src/lib.rs:68/83`.
- Page-by-page mutation sites: pending-messages `project` (`:212-236`), session-timeline `project_session`, pending-launches `project`, pending-approvals, trust-index, library-checkout. library-checkout's `logged` high-water mark and `log.rs`'s `high_water` are local patches for exactly this re-hand.
- The same loop is written nine times: skip meta pages, reset on tombstone, track a `closed` flag, decode, apply. Two `Step` enums and `steps()` are copies (`pending-messages/src/lib.rs:424-442`, `pending-launches/src/lib.rs:363-381`).
- Target contract: `type Event: Payload; fn apply(&mut self, stream: &StreamKey, step: Step<Self::Event>, at: PageAt)`, infallible. `Held` decodes the whole book first and owns tombstone and meta-page handling and the per-stream high-water mark.
- Deletes: nine loops (about 180 lines), both `Step`/`steps` copies, six copies of `root_of`/`uid_of`/`text_of`/`uuid_text`/`root_text` (reprise g113), two `bug` copies (`pending-launches/src/lib.rs:441`, `scheduler-due/src/lib.rs:199`; held-projection exports one), and both high-water patches. About 300 lines, plus the T9 class.
- Stored data: none.
- Test: per model, `[good, good, undecodable]` dispatched twice leaves the model equal to its prior state.

**S10-4. The same Held wrapper written nine times.** VERIFIED.
- `Boards`, `SessionIndexes`, `PendingMessages`, `PendingLaunches`, `PendingApprovals`, `TrustIndexes`, `SessionTimelines`, `LibraryCheckouts`, plus `SchedulerDues` in the root. Each is `filled`, a lock accessor with its own name (`board()`, `index()`, `pending()`, `checkouts()`), `position`, `changed`, `Behindness`, `ProjectorHandler`, `caught_up`, `SOURCES`: 45-60 lines each.
- `crates/root/daemon/ctxloom-daemon/src/core_link.rs:169-285` then lists them three times (fields, `behindness`, `register`).
- Target: `Held<M>` implements `ProjectorHandler` and `Behindness` itself, and `Model` gains `const SOURCES`. Deletes about 400 lines here and about 80 in `core_link.rs`.
- Test: a model type registers with `Held::<M>::filled(fill)` and nothing else.

**S10-5. The transcript is folded and stored twice, with two `seq` authorities.** VERIFIED.
- session-index keeps `Folded{projection, entries}` per session (`lib.rs:240-245, 441-459`). session-timeline keeps its own `Projection` per session (`session-timeline/src/lib.rs:87, 197-207`) and a second copy of each `LogEntry` (up to 2,000).
- `log.rs:56` assigns `seq` as the transcript's count; timeline `push` overwrites it with the timeline's arrival count (`:63`) (7a-F9).
- The timeline's ask rows (`:211-246`) re-fold what pending-approvals holds.
- Target: the timeline is a merge at read time of three already-folded lists (lifecycle entries, transcript entries, ask rows), ordered by recorded instant, with `(recorded, stream sequence)` as the resume token.
- Deletes: about 250 of the timeline's 425 lines, and one in-memory transcript copy per session.
- Risk: `top`'s watch cursor changes shape (a proto field's meaning). Rulings: 87a (no transcript file) is untouched.
- Test: a watch resumed with a token across a daemon restart misses no entry and repeats none.

**S10-6. session-index holds presentation and policy that are not a fold.** VERIFIED.
- `view.rs` (133 lines): `State`, `View`, haystack and summary. The state is "its lock's verdict, which no read model knows" (`lib.rs:593`), hence `SessionIndexes::notify()` (`:697`, "a lock let go is no event") and the T2 and SETTLE family.
- `retention.rs` (88): the destroy rule.
- `stamp.rs` (67): time formatting, used by doctor-checks, daemon-api, reclaim, and session-cli through a sessions-application re-export.
- `conversation.rs` (113): a renderer's joiner, re-exported through daemon-api (`crates/core/application/daemon-api/src/lib.rs:129`).
- `title.rs` (41).
- `log.rs` (313): an event-to-`LogEntry` wire mapping.
- Target: `log.rs` goes beside the proto mapping; stamp, conversation and title go to a presentation-value crate; retention goes to the sessions domain as a pure rule. `State` becomes folded from run and lease facts (the T2 fix), which deletes `notify()`.
- Moves about 750 lines out of the ring; deletes the dead parts in section 3.
- Test: `State` for a session is a function of the folded model alone, with no `LockState` argument.

**S10-7. Liveness, per model (D3, 7a-F5).** VERIFIED.
- board: `wants_title` and `owed_a_failure` use `!closed && open_incarnation.is_some()` (`:553, 775`), while `RunFold::live()` (`:91`) uses `mode.is_some() && ended.is_none()`. A session whose run ended and whose `IncarnationEnded` has not been recorded is live by one and dead by the other; `lapsed()` (`:634`) exists to enumerate exactly that gap (D9).
- leases: "somebody says it is looking after it".
- timeline `is_working` (`:291`) reads hook capture events (prompt versus turn end); board `agent()` (`hosting.rs:51`) reads the run stream's `turn_in_flight`. `top` uses the first and the daemon the second, so a missed Stop hook shows "working" while the daemon is idle.
- Target: one `Liveness { run: Option<RunPhase>, turn_in_flight, lease }` computed from `RunState` in the one model. `is_working`, `waiting_on`'s `working` flag and the index `State` all read it.
- Deletes about 80 lines and the divergence.
- Test: a table over (run ended?, incarnation ended?, lease?, capture says prompt?) asserting that `top`, the title planner and the destroy gate agree.

**S10-8. scheduler-due has two holders.** VERIFIED (7a-F10).
- `DueModel`, a bare `Mutex` that strips poison with its own `ProjectorHandler` and `bug` (`scheduler-due/src/lib.rs:156-211`), is used only by scheduler-loop tests through the default type parameter (`crates/core/application/scheduler-loop/src/lib.rs:80-95`).
- Production wraps `Due` as `DueFold` in the composition root (`crates/root/daemon/ctxloom-daemon/src/scheduling.rs:40-99`).
- Target: `Due: Model` in the crate. Deletes `DueModel`, `catch_up`, `bug`, and `DueFold` in the root (about 75 lines).

**S10-9. `deps` and `pin-changes` are policy and format libraries.** VERIFIED (L2, 7a-F13).
- deps (2,557 lines) has four responsibilities:
  - Reference grammar: `address.rs`, `reference.rs`, `short.rs`. These lean on `library::refs` and duplicate parsing: scp-style `user@host:path` is parsed in both `address.rs:64-69` and `reference.rs:82-84`; the `#` and `@` split is hand-written in `short.rs:39-46`, `short.rs:82-86` and `reference.rs:35-38`. Related to D10.
  - File formats: `registry.rs` on tidemark `Value` with `library::config::value_ops`; `lock.rs` on `angzarr_yaml::Value`. One crate, two YAML document models.
  - Pure policy: `constraint.rs`, `version.rs`, `plan.rs`, `forge.rs`.
  - A port trait: `RepoVersions` (`constraint.rs:108-118`), with one implementor (`crates/core/application/deps-application/src/closure.rs:117`).
- pin-changes (373 lines) is a diff policy over `library::model::Bundle`. `diff.rs:11` passes a 2-second wall-clock deadline to `similar`: a clock in the core.
- Where they belong: a `core/domain/deps` value crate for grammar and policy, merged with `library::refs` so one crate owns the reference grammar; the two file codecs beside it on one YAML model; `RepoVersions` in a ports crate or replaced by plain data (`tags`, `default_branch`, a ref map); pin-changes into the same domain crate, with the deadline injected or replaced by a size bound.
- Stored data: none (`lock.yaml` generations 2 to 3 and `remotes.yaml` 1 to 2 keep their upcasters).
- Test: `arch-rules.toml` refuses a `core/read-model` crate that has no `impl Model`.

**S10-10. The children list and launch inputs (the exemplar's residue in this slice).** VERIFIED.
- Derived in `sessions/src/daemon.rs:348-360`.
- Copied at `session-index/src/lib.rs:736` and name-resolved at `:603-608`.
- The board keeps every owner's `launched: Vec<ChildLaunched>` unpruned (`:174, 191`) only so that `launch_of` (`:391`) can go child to owner to the owner's list to find a child's own launch inputs. `launch_from` (`:398`) exists for "a child not yet minted".
- Under the ruling: the inputs are on the child's own state; children is `sessions.filter(owner == x && !ended)` (the child's `SessionState.owner` already exists); `launched`, `launch_of`, `launch_from` and `SessionRecord.children` go (about 40 lines here; `session-policies/src/plan.rs:288` changes shape).
- Stored data: `ChildLaunched` to `AgentLaunched`, covered elsewhere.
- Test: close and re-launch a child; the owner's children query lists it once, with no fold on the owner's stream.

**S10-11. `titles_owed`, `titles_lost`, `titles_handed_unrun` and `retry_gate` are a planner inside a read model.** VERIFIED (`daemon-board/src/lib.rs:455-556, 783-797`).
- They carry the retry policy, backoff and attempt arithmetic; `now` is passed in.
- Target: the board exposes facts; the policy moves beside the other planners in session-policies. A move of about 150 lines that makes "read models decide nothing" true.

##### 3. Dead code and one-caller list

- `session-index/src/lib.rs:498` `find_by_native_id`: no production caller.
- `session-index/src/view.rs:79, 99, 115, 125` `View::summary`, `haystack`, `only_state`: no production caller (`matches` and `end` are used).
- `session-index/src/view.rs:54` `View.pending`: only ever `Vec::new()` (`crates/core/application/daemon-api/src/server.rs:2021`). With it goes `pub use pending_messages::PendingMessage` (`lib.rs:55`) and the session-index to pending-messages crate edge.
- `session-index/src/lib.rs:255` `SessionIndex::catch_up`; `daemon-board/src/lib.rs:738`, `pending-messages/src/lib.rs:527` and `scheduler-due/src/lib.rs:192` `catch_up()`: tests only. pending-launches' is used by run-launcher.
- `daemon-board/src/lib.rs:712` `Boards::awaiting`: a test forcing point in the production API.
- `pending-launches/src/lib.rs:346` `Pending::owed`, with `Owed` and the `owed` map: no production caller (7a-F6); the only `.owed()` in production is pending-messages'.
- `pending-launches/src/leases.rs:54, 59` `Leases::new`, `Leases::project`: tests only.
- `pending-launches/src/lib.rs:441` `bug`: no caller.
- `scheduler-due` `DueModel`: S10-8.
- `daemon-board/src/lib.rs:530` `titles_handed_unrun`: one caller (`daemon.rs:591`).
- `pending-messages/src/lib.rs:359` `buffered_runs` and `Buffered`: one caller, the one-time buffer migration (`crates/core/application/daemon-application/src/feed.rs:242`). A retired path if that migration has run.
- `session-index/src/tally.rs`: test-only, 54 lines, with `#[cfg(test)]` calls inside production functions (`lib.rs:513, 717, 752`).

##### 4. Stale docs and comments

- `library-checkout/src/lib.rs:243-245`: says of `TreeInstalled` "nothing records one yet"; the domain records it (`crates/core/domain/library-tree/src/aggregate.rs:885-903`). INFERRED consequence: `track` returns early, so a pull intent completed by `TreeInstalled` keeps a stale `End::Pending`.
- `pending-messages/src/lib.rs:331-333`: the doc for `owed()` is stranded on top of `unfed()`'s; `owed()` (`:421`) has none.
- `pending-messages/src/lib.rs:6-7, 336`: "a session's close drops what it still has pending" is the D1 behaviour written as intent.
- `pending-launches/src/leases.rs:8-9`: "a renewal and a grace change nothing listed"; a renewal rewrites the listed ttl and a grace is ignored.
- `pending-launches/src/lib.rs:18-19`: a garbled sentence ("the policy session to run does that").
- `pending-launches/src/lib.rs:326` and `session-index/src/lib.rs:512`: dangling `///`.
- `daemon-board/src/hosting.rs:1-4, 22`: "The hosting projector's state ... an ephemeral subscription's fold"; it is two query methods on `Board`, and it names commands (`RecordTurnStarted`) where events are folded.
- `scheduler-due/src/lib.rs:6-7, 151`: describes `DueModel` as the projector; production's is `DueFold` in the root.
- `session-timeline/src/lib.rs:14-15` versus `session-index/src/log.rs:7-8`: each claims to assign `seq`.
- `deps/src/lib.rs:1`: "The dependency read model (S3)".
- Go provenance comments ("Go's `remote.Registry`", "release/0.7") in about 20 module docs across deps, pin-changes and session-index: history, not design.

##### 5. Rulings cited

- Ruling 87a (no transcript file; events are the record): `session-index/src/lib.rs:24, 83, 228, 507`; `view.rs:50`; library-checkout header.
- Ruling 93 (a started run whose lock is free lost its owner): `pending-launches/src/lib.rs:12, 77, 324`.
- Ruling 94b (destroy purges each run of a session): `session-index/src/lib.rs:80`.
- P3, owner ruling 2026-11-25 (launchable is judged on folded state, never delivery order): `pending-launches/src/lib.rs:308-313`.
- P5 (leases as facts): `leases.rs:1`, `daemon-board/src/lib.rs:632`.
- Rule 6, D28, owner redesign 2026-12-05 (the unfed buffer; an asked titler attempt is never owed again): `pending-messages/src/lib.rs:9`, `daemon-board/src/lib.rs:463, 510`.
- Owner 2026-11-28 (a policy writes distill answers): `daemon-board/src/lib.rs:436`.
- Owner 2026-11-18 ("the projection updates the worker agents"): `session-index/src/lib.rs:112`.
- Owner ruling 2026-11-12 (`:` becomes `_` in cache segments; the executable bit comes from the sidecar): `deps/src/address.rs:94`, `pin-changes/src/lib.rs:32`.
- Design ids cited as shape pins: S32 (Held and HandleSync view), S42, S54, S55, K1, K2, D26, D30, T14, T19, S-d (no global position), O2, G3, G4, AIP-155, OD-17, OD-40.

**Persistence and clearing migrations.** The ids "D1-D11" for persistence do not appear in this slice. None of the eleven crates writes a file or stores a position. scheduler-due says it "must be held, not stored" (`lib.rs:6-8`). So there is no persisted projection and no clearing migration today, and none is needed. The cost is O(history) catch-up of every stream by nine models at each start. The only persisted derived data nearby is angzarr's snapshots, purged per build (`crates/root/daemon/ctxloom-daemon/src/snapshots.rs`, header only read). `lock.yaml` and `remotes.yaml` are sources of truth with upcasters, not projections.

##### 6. Coverage ledger

All read in full:
- daemon-board: `lib.rs` 801, `hosting.rs` 105.
- session-index: `lib.rs` 788, `log.rs` 313, `conversation.rs` 113, `view.rs` 133, `retention.rs` 88, `stamp.rs` 67, `title.rs` 41, `tally.rs` 54.
- session-timeline: `lib.rs` 425.
- pending-messages: `lib.rs` 543.
- pending-launches: `lib.rs` 458, `leases.rs` 146.
- pending-approvals: `lib.rs` 328.
- scheduler-due: `lib.rs` 213.
- trust-index: `lib.rs` 199.
- library-checkout: `lib.rs` 431.
- pin-changes: `lib.rs` 224, `item.rs` 106, `diff.rs` 43.
- deps: `lib.rs` 33, `constraint.rs` 303, `address.rs` 153, `stamp.rs` 79, `short.rs` 107, `reference.rs` 104, `forge.rs` 136, `version.rs` 97, `plan.rs` 363, `registry.rs` 613, `lock.rs` 286, `error.rs` 283.

Not read:
- No test file was opened; test-fixture duplication is taken from the review's reprise table (g10, g13, g35, g64, g12), not re-derived.
- Outside the slice, excerpts only: `core_link.rs:160-290`, `scheduling.rs:30-110`, `sessions/src/daemon.rs:336-362`, `sessions/src/aggregate.rs:1100-1175`, the `RunState` field list, and the `Model` trait.
- Caller lists come from grep over production files and were not read at each site.


---

### S08 report: the API edge and the client application layer

#### 1. Concept map

- **One listener, two services**: the angzarr coordinator (`Handle`/`HandleSync`, generic books) and the typed `Ctxloom` service (v1, plus v2 by `Lifting`), both behind the user bearer.
- **Admission chain**: `Arrived` → `Gated` → `Warned` → `Negotiated` → handler. A second, run-scoped chain (`RunGated` + `RunScope`) exists only in tests.
- **Two client objects**: `Client<D>` (commands: resolves its project per call, library reads/writes, removals) and `Caller<D>` (a session or the user: child verbs, trust, approvals, keys, wake, hook context).
- **Two write routes**: typed RPCs where the daemon owns command, key and cover (owner ruling 2026-11-30: send, close, stop, answer), and client-built books through the coordinator (everything else).
- **Refusal vocabulary** (`daemon-api-contract`): typed refusal message → `Rejection` → code and args. Almost every consumer reads only code and args.
- **Version admission**: the per-call `ctxloom-api` offer (`negotiate_call`) beside build-stamp rules (`reconcile`, `reconcile_session`, the hold's `newer`).
- **Run control**: the one-shot follower (`CreateRun` + `WatchRun` + `RequestStop`) and the terminal `Frontend` (lock, reports, lease).
- **Wake**: `Waker` is a client-side state machine over `SessionSignal`; it issues and disarms through the coordinator.
- **Fact ownership seen here**: session stream gets `ChildLaunched` (owner's), wake, deliveries, title, kept, restart. Run stream gets stop, runner started/exited, lease. Trust and approvals have their own streams.

#### 2. Cruft items, ranked

##### S08-1. Session writes go by two routes; the client builds 12 domain commands and their evidence. VERIFIED (client side; daemon `actions.rs` head and `run_gate.rs:60-175` read, the rest of the daemon side not)

Every command or fact the client builds:

| Command | Site | Key | Client-supplied fields the daemon should stamp |
|---|---|---|---|
| `LaunchChild` | `caller.rs:1299-1320` | `launch:<owner>:<child>` | `child_project_id`, `child_session`, `child_root`, `trust{same_project,trusted}` (own `GetTrust` read, `:1272-1298`), `delegation_limit` (const `:55`), `requester`, `client_program`, `env` and `settings_places` (echoed from `CreateHandOff`'s answer, sealed values included), engine default `CHILD_ENGINE` (`:1229`) |
| `ClearChild` | `:1068-1072` | raw id, or `clear:<call>` in repurpose (`:1107`) | `requester`; closed check done client-side (`:1065`) |
| `SetKept` | `:903` | `keep:<uid>:<call>` | key, cover |
| `SetSessionTitle` | `:932-936` | `title:<uid>:<call>` | `requester` is always `None`, even from a session |
| `RequestRetitle` | `:967-970` | `retitle:<uid>:<call>` | `requester` always `None` |
| `RequestRestart` | `:1051-1056` | `restart:<uid>:<incarnation>:operator` | incarnation and the hosted/ended judgement read client-side (`:1047-1050`) |
| `IssueWake`, `DisarmWake` | `caller_wake.rs:47-68` | `wake:`/`disarm:<uid>:<nonce>` | see S08-4 |
| `DeliverMessages` | `caller_wake.rs:130-151` | `deliver:<uid>:<nonce>:<ids>` | key, cover |
| `GrantTrust`, `RevokeTrust` | `trust.rs:104-144` | `trust:`/`untrust:<id>` | `project_id`, `current_etag` (client reads then sends both etags), `actor.user` |
| `RecordApprovalWithdrawn` (fact) | `approvals.rs:247-269` | `approval-withdrawn:<ask>` | cover root parsed from `approval.uid` |
| `runs::RequestStop` | `run-control/src/client.rs:376-399` | `stop:<run name>` | key (12-F8), cover |

The frontend's `RecordRunnerStarted`/`RecordRunExited`/`RecordLaunchFailed`/`RecordLease*` are also client-built, in compose `frontend.rs:584` (outside this slice).

- **Workarounds the coordinator route forces**: "the coordinator's status carries a typed refusal's type and not its object", so the client fabricates or repairs refusals: `closed_refusal` (`caller.rs:220-232`), `known` (`:238-249`), `naming_requester` (`:656-674`), `NotHosted`/`unhosted` (`:1548-1574`).
- **Second-order split**: the outbox holds two body kinds, `HeldBody::Book` and `HeldBody::Request`, because there are two routes (`caller.rs:843`, `:982`; `caller_wake.rs:143`).
- **Identity is client-asserted on the typed route too**: `SendMessageRequest.requester` and `CloseSessionRequest.requester` are strings the client fills (`caller.rs:737-741`, `:878-882`). Only the test-only `RunScope` overwrites them (`daemon-api-grpc lib.rs:877-898`).
- **Target shape**: one route. Every session, trust, approval and run write is a typed RPC naming resources; the daemon stamps requester from the credential and all evidence, keys and covers. `RunGate::evidenced` already lists the stamp set. The coordinator `Handle` remains for hook capture facts only.
- **Deletes**: about 450 production lines in `caller.rs`, `caller_wake.rs`, `trust.rs`, `approvals.rs`; `DELEGATION_LIMIT`; one outbox body kind; most of `user_allowlist`. Extends L4/12-F5.
- **Rulings**: 2026-11-30 (four actions as RPCs), S1 amended, D13 ("nothing stamps yet"), D25, D8, S10, 8.2.
- **Stored data**: held commands on disk change body kind (needs an upcaster or a drain); `LaunchChild`/`GrantTrust` proto lose fields.
- **Risk**: medium; offline queueing must survive.
- **Test**: a session-credentialed `SetSessionTitle` on a non-child is refused `NotOwner`; a `LaunchChild` RPC with forged trust and limit records the daemon's values.

##### S08-2. `AcknowledgeHookDelivery` is a retired path still served end to end. VERIFIED (client); INFERRED for the daemon handler body (`daemon-api/src/hook_context.rs:199` not read)

- **Evidence**: commit `ede89b217` (2026-12-05, D22/R4 re-ruled) made "printed" a `DeliverMessages` fact; compose `hook_messages.rs:143` calls `caller.deliver`. `Caller::acknowledge_hook_delivery` (`caller_wake.rs:102-121`) has no production caller. Still present: grpc handler `lib.rs:1010-1018`, the `RUN_SCOPED` entry, the held-body arm in `daemon-client/src/lib.rs:293-298`, and doc text in `hook-relay/src/answer.rs:18-28`.
- **Target**: one fact, `DeliverMessages`.
- **Deletes**: about 20 lines here, plus the RPC, the port method and the daemon use case elsewhere.
- **Stored data**: a hold written before 12-05 may contain an `AcknowledgeHookDeliveryRequest` body.
- **Risk**: low.
- **Test**: a hook prints, the daemon is down, then flushes; exactly one `MessagesDelivered`.

##### S08-3. The run-scoped service is built, tested and unwired. VERIFIED by grep (no production caller of `run_service` or `RunGate::new`)

- **Evidence**: `daemon-api-grpc lib.rs:480-619` (`RunScope`, `run_service`, `RunGated`, `admitted_run`, `outside_run_scope`), `daemon-api/src/run_scope.rs`, `runs-application/src/run_gate.rs`. The only caller is `lib.test.rs:1652`. A container run today presents the user bearer.
- **Lesson**: the daemon-stamped design (8.1, 8.2) exists beside the client-evidenced one actually used; it is S08-1's missing concept, half built.
- **Target**: one gate parameterised by principal (user, or a run with its scope and stamps), used for every caller.
- **Deletes**: about 140 lines here if folded into one `Front` (S08-6); `admitted`/`admitted_run` are identical.
- **Stored data**: none. **Risk**: this is a decision, not a cleanup: wire it or delete it.
- **Test**: a session's bearer calling `StopDaemon` is refused `outside-run-scope`.

##### S08-4. The waker is a client-side copy of aggregate state. VERIFIED (`waker.rs`, `caller_wake.rs`, `mcp-server/src/wake.rs:40-130`)

- **Evidence**: `Waker` keeps `armed`, `seen`, `woken_for`, `heard_once` to reconstruct what the session already folds (`outstanding_wake`, `woken`, `wakes` on `SessionSignal`). It then issues and disarms by client command and runs the 60 s `DISARM_AFTER` timer in the MCP process.
- **Lag workarounds in code**: `seen` exists because "the daemon's signal can lag the issue" (`waker.rs:12-14`); the first-signal disarm exists for "a gone poster's" wake (`:94-97`). `not_issued` on a DUPLICATE is 12-F2.
- **Target**: the aggregate issues the wake (pending wake, none outstanding, a poster watching) and a scheduler alarm disarms it. `WatchSession` tells the poster "post nonce N"; the poster reports only "post failed". No client `IssueWake`, so no lost first answer.
- **Deletes**: `waker.rs` (153), `issue_wake`/`disarm_wake` (about 25), most of `wake.rs`.
- **Rulings**: 2026-11-18 (terminal wake), rule 6 R3 (`IssueWake.woken`).
- **Stored data**: `WakeIssued` gains a daemon origin; old events fold unchanged. **Risk**: medium.
- **Test**: kill the poster between issue and post; a new watcher is told the same nonce once and no wake is stranded.

##### S08-5. Refusals are decoded by hand into enums nobody matches. VERIFIED

- **Evidence**: `refusal.rs:150-410`, `:566-757`, `:915-1018` hold 26 `ApiRejection` variants, each written five times (variant, code, args, decode, sample), about 470 lines. `library_refusals.rs:47-230` (`typed`), `:236-456` (`rejection`) and `:591-805` (`every`, test-only but in the production file) hold 41 variants three times, about 620 lines.
- **What is actually matched**: outside the contract and client, production code matches only `ProjectUnknown`, `SessionNotFound`, `ClientRevisionUnliftable`, `ApprovalSettled`, `NoSession` and `LaunchRefused`. Everything else is consumed as code and args.
- **The file already shows both alternatives**: `LibraryDeclined{cause{code,args}}` with `report_of`, and the 36-row `read_model_declines!` table.
- **D11/12-F6 is the same disease**: the `typed_as!` hand list at `:805-871` lags the aggregates.
- **Target**: one wire shape for a refusal as a diagnostic (status + code + flat args, i.e. `google.rpc.ErrorInfo`, which `Diagnosed` already uses), produced by `Diagnostic` generically. Typed messages stay only for the handful a client branches on.
- **Deletes**: about 900 production lines here and about 70 `Library*`/`Deps*` proto messages.
- **Rulings**: E5 (owner 2026-11-17, one typed message per decline), S11, ruling 152.
- **Stored data**: none (wire only; needs a package bump). **Risk**: reverses E5, so it needs the owner.
- **Test**: for every `Diagnostic` sample in the workspace, server-encode then client-decode yields the same code, args and exit class, with no per-type table.

##### S08-6. Six tower wrappers and eight constructors for one admission pipeline. VERIFIED

- **Evidence**: `Negotiated` (`lib.rs:221-278`), `Warned` (`:312-350`), `Told` (`:356-387`), `Gated` (`:426-467`), `RunGated` (`:532-577`) and `Arrived` (`hook-listener/src/arrived.rs`) each repeat `NamedService`, `poll_ready` and the clone-swap. `service`, `service_limited`, `services`, `services_accepting`, `gated`, `negotiated`, `negotiated_accepting` and `run_service` assemble the same stack three times (`:102-211`, `:506-526`).
- **Bug link**: `Warned::call` takes Held locks on the connection task for every answer (3-F2a).
- **Target**: one `Front<S>` with an ordered `admit(headers, path) -> Result<Scope, Status>` and a `decorate(response)`; one builder.
- **Deletes**: about 250 of about 420 lines. **Stored data**: none. **Risk**: low.
- **Test**: a table of (bearer, offer, path) against (status, echoed headers), run once for both services and the coordinator.

##### S08-7. Per-RPC boilerplate a table would cover. VERIFIED

- **grpc unary handlers**: 30 hand-written at about 9.5 lines each (`lib.rs:765-1028`, `:1166-1217`), about 285 lines, beside the `library_*_handlers!` macros that already do it by table.
- **Watch pumps**: four inline (`:1033-1164`, 132 lines) plus the generic `pumped` (`:1267-1288`). One pump over a `next()` trait saves about 100 lines. The pumps are also detached and hold the store (3-F7); a single pump is where a shutdown token would go.
- **Client trait mirrors**: `ChildWrites`, `TrustWrites`, `ApprovalAnswers`, `KeyWrites` and `AgentDescriptions` each restate an inherent `Caller` method and forward to it (`caller.rs:1369-1482`, `trust.rs:27-41` and `:153-169`, `approvals.rs:54-72` and `:272-292`), about 190 lines, only so CLI tests can fake them.
- **Second hand table**: `write_request.rs:68-124` lists 55 "write" requests beside `daemon_proto::library_writes!`; it includes reads (`RunDoctor`, `GetAuthStatus`, `ListWorktrees`, `CheckContainer`).
- **Also**: `Written{..}` is built ten times.
- **Target**: one RPC table in daemon-proto (method, request, response, reads-as-of, scope field) generating server handlers, the port, the client and the fakes.
- **Deletes**: about 550 lines. **Stored data**: none. **Risk**: low.

##### S08-8. Two clients of one daemon. VERIFIED

- **Evidence**: `Client` (`session_client.rs`) and `Caller` (`caller.rs`) each have `filled`, `EVERY_PROJECT`, `get_session`, `get_transcript`, `list_sessions`, `delete_session` and an assemble.
- **Two retry mechanisms**: the `on_daemon!` macro (`caller.rs:61-77`) and the `on_daemon` `AsyncFn` (`session_client.rs:343-358`). Only the latter has the `retries`/`before_retry` test seams. Both treat a timeout as unreachable (12-F2, 12-F4).
- **Two name resolvers**: `Caller::target` (`:383`) and `client::session_named`/`session_in` (`client.rs:268-295`).
- **Three project rules**: `ResolveProject` per call, parsed from the session name, and `user_anywhere` with the sentinel `projects/-` (`:313-331`).
- **Dead-reckoned state**: `Caller.parent` is a `Mutex<Option<String>>` cache of the owner (`:107`, `:393-421`).
- **Target**: one client with one `on_daemon`, one `Scope {project, me}` and one name resolver.
- **Deletes**: about 300 lines. **Rulings**: S8, OD-2, 2026-11-14 (unnamed project), Q-N3. **Risk**: low to medium.
- **Test**: every read through either former entry yields the same request bytes for the same scope.

##### S08-9. Four version rules. VERIFIED (compose call sites `daemon/mod.rs:491`, `:776-784` and `hold.rs:421-426` read as excerpts)

- **Evidence**: (a) per-call offer negotiation (`revision.rs`, `Negotiated`); (b) `reconcile`, stamp inequality stops an idle daemon or refuses (`client.rs:56-99`); (c) `reconcile_session`, re-running `negotiate` client-side over `GetDaemon.accepts` (`:115-143`); (d) hold flush by `run_ports::newer(stamp)`. `Outbox` carries both `stamp` and `offer` (`caller.rs:142-150`).
- **Drift**: commit `0b1f6d981` says "stamp equality deleted", yet `reconcile` begins `own == daemon`.
- **Target**: one admission, the offer. Whether to replace an idle older daemon is a start decision, not a per-call reconcile.
- **Deletes**: about 140 lines here, `SkewError`, `Reconciled`.
- **Rulings**: M3, OD-3, OD-61/62, O3/O4 (2026-12-04), 2026-12-05.
- **Stored data**: `HeldCommand.stamp` becomes unused. **Risk**: medium (it changes upgrade behaviour).

##### S08-10. The terminal frontend speaks to the daemon over four channels and proves liveness three ways. VERIFIED here; compose `frontend.rs:236-300`, `:630-772` read as excerpts

- **Evidence**: reports through the hold sink; `WatchRun` for stop and told (with `Pages` resume); a one-second approval poll (`tell_of_asks`); lease renewals on a timer. Liveness is the lock file, the lease and the open watch stream.
- **Engine knowledge in the client**: `resumable(engine) = engine != "opencode"` (`run-control/src/frontend.rs:242-244`, L6).
- **Duplicates**: `First`/`first` exist in `client.rs:337-358` and compose `frontend.rs:831`.
- **Target**: one attach stream per run. Open means leased; the daemon pushes stop, told and asks; the frontend pushes started and exited. The lock stays only as the cross-daemon guard.
- **Deletes**: `Report::LeaseTaken`/`LeaseRenewed`, the renew loop and the ask poll, about 80 lines here and more in compose.
- **Rulings**: P5, s4-Q7, 2026-11-14 (one attempt), rulings 85 and 92.
- **Stored data**: `RecordLease*` facts from frontends stop. **Risk**: high (daemon-outage robustness depends on the hold).

##### S08-11. Smaller misplacements. VERIFIED

- `Flags.trusted` lives in `client-args` though "never the client's to say" (`client-args lib.rs:13-20`); the daemon sets it (`daemon-api terminal.rs:53`, `runs.rs:135`).
- `OneShot.engine` duplicates `RunRequest.engine` (`request.rs:15`, `client.rs:125` and `:132`), with the `engine_named` flag as the workaround.
- `flat_args`/`report_of` live in `run-control`, so the contract depends on run-control (`refusal.rs:88`).
- The contract crate depends on three application crates (`sessions_application`, `library_application`, `deps_application`).
- `close_needs` recomputes the close cascade client-side with N reads (`caller.rs:527-572`, D14b).
- `missing_notices` and `held_queued` build English text in the client (`:1496-1542`).
- `RpcStatus` is hand-defined four times and `ErrorInfo` three times (grpc `lib.rs:623-642`, daemon-client, hook-sink-grpc, daemon-proto bridge).

#### 3. Dead code and one-caller list

- `daemon-api-grpc lib.rs:102`, `:111` `service`, `service_limited`: tests only.
- `lib.rs:506-619` `run_service`, `RunGated`, `RunScope::of`, `admitted_run`, `outside_run_scope`: tests only (S08-3).
- `hook-listener lib.rs:76` `serve_tcp_gated`: tests only.
- `daemon-api-client client.rs:375` `stop`: no caller (`Client::stop` is used instead).
- `caller_wake.rs:102` `acknowledge_hook_delivery`: no production caller (S08-2).
- `client.rs:389` `resolve`: one caller (`ctxloom-wiring daemon/cli.rs:743`).
- `caller.rs:788` `Caller::send`: a wrapper of `send_as(.., None)`.
- `caller.rs:445` `agents`: a wrapper of `agents_of`.
- `run-control client.rs:225` `answered()`: `RunEnd::default()` under a name.
- `run-control error.rs:15` `RunControlError::Session`: no constructor in this slice; INFERRED, not grepped elsewhere.
- `refusal.rs:69-71` `ApiError::Unimplemented`: "CreateRun for a TERMINAL run until U5 builds it", and U5 is built.
- `session_client.rs:42-48` `retries`, `before_retry`: test-support seams on the production struct.

#### 4. Stale docs and comments

- `daemon-api-grpc lib.rs:19-21`: says every use case runs on the blocking pool; `wait_approval` and all pumps do not.
- `lib.rs:25-33`: lists a handful of served RPCs and says every other is UNIMPLEMENTED; all are served.
- `lib.rs:352-355`: says `Told` is "for a test under test-support"; `serve.rs:1371` wraps it in production.
- `caller.rs:11-20`: says a write is the domain's command through `HandleSync`; four are RPCs.
- `caller.rs:24-25`: a garbled sentence ("a refused `LaunchChild` is which keeps nothing").
- `approvals.rs:1-5`: says `AnswerApproval` goes through `HandleSync` on `pending-approvals`; the code calls the RPC (`:196`).
- `caller.rs:1254-1257`: says trust is "the daemon's answers (D8)"; the client reads it and sends it.
- `hook-relay answer.rs:18-28`, `caller_wake.rs:70-75`: say the hook acknowledges; it records `DeliverMessages`.
- `hook-relay lib.rs:1-5`: lists the vocabulary but omits `contained`.
- `hook-listener lib.rs:26-27`: "the run's engine is waited for in a blocking call" describes the retired per-run listener.
- `client-args lib.rs:23`: says `RunRequest` is what `run --dry-run` is asked; it is every run's.
- `refusal.rs:451-453`: says "exit 49"; `client.rs:358` says 21.
- `library_refusals.rs:8-9`: "three tables ... same order" is a convention with no check.

#### 5. Rulings cited

- 2026-11-09 items 7, 9, 16, 17, 31-33; s4-Q3: the daemon serves the one hook listener (hook-listener `lib.rs:1-5`).
- Rulings 131, 140: stop returns once the edge is released (`lib.rs:152`).
- "Gate first" (owner, step 5); "Negotiate second" (2026-12-05): wrapper order (grpc `lib.rs:5-18`).
- OD-55: warnings ride every answer (`:306`).
- M10: blocking pool. M5: purge build. S11: bare UNAUTHENTICATED and typed refusals.
- s4-Q7: a watch's caller leaving changes nothing.
- 2026-11-17: notices as metadata; E5 typed library declines.
- 2026-12-03: container verbs; the client boundary (run-control, hook-relay).
- 2026-11-27: the contract/client split.
- 2026-11-30: four actions as RPCs.
- 2026-11-18: caller context; the terminal wake.
- 2026-11-19, 2026-12-05 D22/R4: delivery acknowledgement as a fact.
- 2026-11-20: the `<message>` containment.
- 2026-11-14: one-attempt reports; unnamed projects.
- 2026-11-12: `ResolveProject`; M3 reconcile.
- OD-3, OD-61/62, O3/O4: session skew.
- OD-54: `HAND_OVER_PERIOD`.
- Ruling 114: signal stop. Rulings 73, 73b, 73d: aggregate refusals and `engine_named`. Ruling 152: refusals are declines. Rulings 85, 86, 92: session lock. Rulings 142, 46: trust.
- S8: one retry. D25: the user names no requester. D13: nothing stamps. D16: close confirmation. Q-N3, Q-N9: outbox. P5: lease. 8.1, 8.2: run scope and stamps.

#### 6. Coverage ledger

Read in full (production):

- `daemon-api-grpc/src/lib.rs` (1386)
- `hook-listener/src/lib.rs` (189), `arrived.rs` (50)
- `daemon-api-client/src/`: `lib.rs` (84), `caller.rs` (1574), `caller_wake.rs` (162), `waker.rs` (153), `backoff.rs` (81), `keys.rs` (90), `trust.rs` (173), `approvals.rs` (296), `client.rs` (408), `session_client.rs` (846)
- `daemon-api-contract/src/`: `lib.rs` (53), `refusal.rs` (1072), `library_refusals.rs` (809), `launch.rs` (136), `revision.rs` (232), `write_request.rs` (128)
- `run-control/src/`: `lib.rs` (22), `client.rs` (577), `frontend.rs` (288), `error.rs` (158), `request.rs` (76)
- `hook-relay/src/`: `lib.rs` (13), `answer.rs` (46), `contained.rs` (80), `recording.rs` (52)
- `client-args/src/lib.rs` (46)

Not read or only partly read:

- No test file of the slice was read (about 10,800 lines); test-only status of symbols is by grep.
- Out-of-slice code read as excerpts only: `sessions/src/daemon.rs:215-262`, `run_gate.rs:60-175`, `user_gate.rs:1-118`, `run_scope.rs:1-40`, `actions.rs:1-30`, `daemon-client/src/lib.rs:270-305`, `mcp-server/src/wake.rs:40-130`, compose `frontend.rs` and `daemon/mod.rs` excerpts, `hold.rs:415-440`.
- `reprise-2026-12-08.json` was not found at the path given, so it was not consulted.
- The concurrency inventory has no entry naming these crates beyond the 40 `worker_threads = 1` grpc tests.
- `docs/architecture.md` was not read.
- Of `fable-review-2026-12-08.md` sections 2, 3 and 5 (lines 280-387), only the L and D items and the Slice 3 and Slice 12 notes were read, each truncated; the T items and section 5 were not.


---

### S07 report: daemon-api, write-protocol half

All paths are under `crates/core/application/daemon-api/src/` unless they start with `core/`. Nothing was built, run or written.

#### 1. Concept map

- **Site**: where a caller stands (parent, directory, env, flags, daemon-decided trust) plus its trees observed. Built by `Api::resolve` and wrapped nine ways.
- **Recorded multi-step write**: intent under a request id, then one atomic `ctxloom_ports::Operation` per step, each recorded done. Facts live on the library-tree stream of the tree changed (`ChangeIntended`, `StepApplied`, `TreeInstalled`, `ChangeFailed`, `IntentSuperseded`, `BundleExported`).
- **The same protocol a second time** on the project stream for session removal (`SessionRemovalIntended`, `RemovalStepDone`), with no Failed and no Superseded.
- **Plan in the caller's place**: a recording library, `DepsPlans`, `ForeignPlans`; all write nothing.
- **Root-supplied ports**: `Libraries`, `Places`, `Purges`, `Scratches`, `Caches`, `Keys`, `Trusts`, `ContainerWork`, `SetupReads`.
- **Distill**: a one-shot run whose write follows from the run's recorded answer; `RecordDistillHanded` on its own distill-run stream, `RecordDistillWritten` on the run stream.

#### 2. Cruft items

##### S07-1. Six hand copies of the recorded write (D7 / 5-F3). VERIFIED for the six sites; the aggregate and read-model folds were read only at the cited lines.

| | library `write_planned` + `carry_out` | deps (remote via `carry_out`; pull via `pull_steps`) | foreign | init `create_tree` | clean | destroy |
|---|---|---|---|---|---|---|
| Stream | landing tree | checkout tree | checkout tree | new checkout tree, harp minted first | checkout tree | project |
| Intent | `writes::intent_of` (library_writes.rs:352) | remote: same; pull: hand-built `pull_sequence` as `RunSequence` (deps_writes.rs:623) | hand-built `sequence_of` | `intent_of`, one `CreateDirectory` (init.rs:663) | `carry_out` | `RemoveSession`, fixed `RemovalStep::ALL` (destroy.rs:257) |
| Command id | UUID bytes (`request_bytes`, :59) | UUID bytes | UUID bytes | UUID bytes | via `carry_out` | v5 of the string `removal:{raw}[:{harp}]`; never parsed as a UUID |
| Empty id | minted late | minted late | minted late | minted late | minted late | minted in `removal_key` (:242) |
| Malformed id refused | at carry, after planning | same; pull after the blocking plan | after plan | up front (init.rs:336) | at carry | never |
| `known` lookup | raw (:199), then canonical after send (:377) | raw (:369); pull assumes start 0 | raw (:220); start 0 | raw (:338); start 0 | raw (:126) | `state.removals[removal_id(raw)]` (:593) |
| Step done | `make_step`: operate, `not_made`, re-observe `left_by`, `RecordStepDone` `done:{id}:{at}` | `install_step` records `RecordTreeInstalled` and ignores the `Operated` result (:714); foreign and `make_step` for the rest | `foreign_step`: records the plan's oid, not re-observed; `Operated` ignored (:398) | `make_step`, then baseline observe | `make_step` | `RecordRemovalStepDone` `removal:{id}:{at}`; `Exists` fails, `Missing`/`Stale` pass |
| Step failure recorded | yes (`RecordStepFailed`, final) | create and foreign steps: no | no | yes | yes | no such concept |
| `End::Done` | answered from the record before planning: `answer: None`, etag from the tree now (:673-717) | re-plans on the blocking pool (git, network); etag empty (:377) | plans first, then answers (:236) | `named_before`; then re-runs every derived write | re-measures; answers `applied: true` (:128) | `Duplicate` gives `applied = true` (:273), or `destroyed()` reads two whole streams (:857) |
| `End::Superseded` | typed `PlanStale` (:721) | `Failed` "tried before" | `Failed` | `Failed` | falls through and re-executes | n/a |
| `End::Failed` | `Failed` | `Failed` | `Failed` | `Failed` | falls through: sends a Duplicate, re-trashes, records nothing, answers applied | n/a |
| Resume | from `done`; content from a re-plan (`content_for`); none gives "plan no longer holds" plus `RecordStepFailed` | same, but not recorded failed (:705) | resumes even when the re-plan is empty; a removal is rebuilt from the intent (`removal`, :111) | tree name from the intent (`tree_of`) | `carry_out` | `open_removal` then `resumed`, not judged again; a sweep cannot resume (5-F6) |
| Base / etag | client etag against `Shape::etag` on a fresh write only (:345), plus aggregate `fresh()`, plus operation compare-and-swap | remote: same; pull: no client etag | `base_oid` empty: none | none (NOREPLACE) | etag `""`; bases compare-and-swap | `removal_etag` by re-judging (:702); trash `bases: None` |

**The one engine.** A saga, `RecordedWrite`, over one domain concept `Change { request_id, verb, steps, done, end, answer }`. It is folded by one shared module that both the tree aggregate and the project aggregate embed, so the engine is generic over the stream but there is one state machine.

- The request id is a `RequestId` newtype, parsed or minted once at the contract. No raw strings reach `known`.
- The engine owns lookup, the four `End` rules, the base check, intent, the step loop, done/failed recording, kill points and the answer.
- `Done` carries the recorded answer (etag, place, notices), so a retry answers from the record and never re-plans.
- `Superseded` is always `PlanStale`; `Failed` is always final.
- Step content is staged under `state/<request id>/` before the intent, so a resume needs the intent alone.
- A step is an effect from a closed set: file operation, install tree, foreign file, purge stream, purge slot. Each has one executor that returns what it observed.

Each caller supplies only `(site, verb, base etag, plan)`:

| Caller | Plan |
|---|---|
| library | recording plan giving the shaped steps |
| remote | one Replace |
| pull | installs, lock, trashes, foreign files |
| foreign | files |
| init | scaffold Create plus the new stream's name |
| clean | trashes |
| destroy | worktrees, trash directory, trash lock, end runs, purge each run root, purge session root, purge slot. Roots are listed in the intent and the session is purged last (fixes T21); evidence goes to the aggregate once. |

- **Deletes:** about 200 lines in library_writes.rs (`carry_out`, `answered_before`, `superseded`, `done_before`, `planned_on`, `step_path`, `step_failed`); about 190 in deps_writes.rs (`pull_steps`, `intend_pull`, `install_step`); about 190 in foreign.rs; about 90 in init.rs; about 40 in clean.rs; about 230 in destroy.rs (`removed`, `removal_steps`, `open_removal`, `resumed`, `destroyed`, `fact_book`). Roughly 940 production lines go and an engine of about 250 arrives. In library-api, `content_for` and `operation_of` go too.
- **Rulings:** T28, O2, AIP-155, AIP-154, U13, G12, D2's EXCEPTION (export stays a non-step record).
- **Stored data:** `ChangeIntended`/`StepApplied` gain an answer; `SessionRemovalIntended` gains roots and typed steps; `RemovalStepDone` folds into the shared shape. Each needs an upcaster.
- **Risk:** staging all content up front changes disk use for large pulls.
- **Test:** one table-driven engine test over (kill point × End × caller plan), asserting the retry's answer equals the first answer byte for byte and that no step runs twice.

##### S07-2. Destroy does part of its work outside its own protocol. VERIFIED here and in `reclaim-application/src/remove.rs:55-82`.

- Worktrees are removed by reclaim before the intent exists (remove.rs:70), so `RemovalStep::Worktrees` runs nothing on a first pass (destroy.rs:551-559) and is still recorded done. If the aggregate then refuses, the worktrees are already gone.
- Evidence is gathered up to three times per delete: the etag re-judge (:702), reclaim's `ask(false)`, then `ask(true)`. `sessions::removal_refused` runs locally (:351) and again in the aggregate.
- `end_live_runs` (:171-205) reads every run stream whole and matches `type_url.ends_with(".RunEnded")`. This is a seventh hand fold for D4 and a liveness truth the review's D3 list does not include.
- `destroyed()` (:857) answers a retry by reading two whole streams.
- Purge order is T21; sweeps cannot resume (5-F6).
- **Target:** S07-1's removal plan; `Removals::worktrees` leaves the port and reclaim only classifies.
- **Deletes:** about 120 lines beyond S07-1.
- **Rulings:** 94, 94b, 94c, 98, 131, D28 K3/M3, O2.
- **Stored data:** as S07-1.
- **Test:** a `Purges` fake that fails on call k for every k; a retry purges every root, and the worktrees are untouched whenever the intent was refused.

##### S07-3. library-checkout does not fold `TreeInstalled` into an intent's end. VERIFIED for the fold; the effect is INFERRED (deps plan not read).

- `core/read-model/library-checkout/src/lib.rs:246-248` returns early with the comment "nothing records one yet". `deps_writes.rs:717-733` records it, and `library-tree/src/state.rs:329-332` advances `done` and can close the intent.
- So `Known.end` is stale after every install step. A pull whose last step is a create stays `Pending` in the read model forever.
- A retry then resumes from a stale `done` and can hit "installs what the plan no longer holds" (deps_writes.rs:705).
- The review does not list this.
- **Target:** `Known.end` derived from the aggregate's own fold (S07-1's shared module).
- **Test:** fold `ChangeIntended` with two creates, then two `TreeInstalled`; `intent(id).end == Done`.

##### S07-4. Nine wrappers around one "site" resolver, and optional ports. VERIFIED.

- `write_site` (library_writes.rs:287) and `foreign_site` (foreign.rs:292) are identical, about 28 lines each.
- The four-argument `resolve(target, cwd, env, globals)` call is spelled out in `read_site`, `container_site`, `setup_read`, `init_applied`, `name_existing` and `default_setup`.
- `LibraryWriteRequest` is the bound for reads (containers `check`, setup reads, `deps_call`) because it is the only trait that means "has a caller site".
- "this daemon … no …" failures for ports held as `Option`: 28 sites in this slice. `destroyers` uses `expect` instead (destroy.rs:491-503).
- **Target:** `Site::of(&request)` over one `Carries` trait; `Api` constructed whole; fakes in a test-support crate.
- **Deletes:** about 150 lines.
- **Rulings:** owner 2026-11-18 (git-free library), step 10 U11.
- **Stored data:** none.
- **Test:** an `Api` built without a port does not compile.

##### S07-5. One port method taking an enum ask and returning an enum answer, three times. VERIFIED.

- `DepsAsk`/`DepsAnswer` (12 variants) with a 60-line `saying` match (deps_writes.rs:754-808) and `misanswered`/`unanswered` arms for variants that cannot occur. Same shape for `ForeignAsk`/`ForeignAnswer` and `SetupRead`/`SetupAnswer`.
- `is_pull` is true for `Hold` (deps_writes.rs:396).
- **Target:** a typed method per call returning `(Response, Plan)`; notices prepended once by the engine.
- **Deletes:** about 130 lines here, plus the unreachable arms in server.rs (not read).
- **Stored data:** none.

##### S07-6. Init is an unrecorded saga of derived writes with string outcomes. VERIFIED.

- init.rs:423-455 and init_setup.rs run companions, remotes, the inherit edit, profiles, agents and the default agent, each under `derived_id`.
- Outcomes are strings (`"added"`, `"already"`, `"missing"`, `"failed"`, `"created"`). `outcome()` says "created" for a write that changed nothing (init_setup.rs:240).
- `program_missing_code()` (init.rs:145) builds a dummy error to learn its code.
- `ProjectInitialized { existed: false, .. }` is patched at two sites.
- A project id is minted and registered before anything is decided (5-F7); the gitignore write reuses the parent id (5-F4).
- **Target:** "child write with a derived id" is an engine concept, and init's plan lists its children; outcomes are an enum.
- **Deletes:** about 120 lines.
- **Rulings:** owner 2026-11-19 batch 3, ruling 146, owner 2026-12-02.
- **Stored data:** none.
- **Test:** an init killed at each child and retried gives a response equal to the uninterrupted one.

##### S07-7. Distill dedupes a launch with its own stream and three keys. VERIFIED here; the `distill_runs` domain is unread.

- Keys: `distill-run:<request id>` on a distill-run stream (distill.rs:229), a command id from `distill:<run>` for the write (:417), and a fact key `distill:{run}` on the run stream (:459).
- A resend answers `run: ""` (:371-377), so a retry cannot learn the run it started.
- `ItemWrite` (:92-137) is 45 lines of fake request so an etag can ride `LibraryWriteRequest`.
- `clear` answers `Unimplemented` (:257, :276).
- `kind_word`/`kind_of` put the item kind through a string in `DistillPurpose.kind`.
- **Target:** the single launch planner keyed by request id answers the same run on a resend; the engine takes `(site, id, base)`, not a proto request.
- **Deletes:** about 90 lines here, plus the `distill_runs` domain (INFERRED).
- **Rulings:** rule 6, D28, owner 2026-11-18 evening, owner 2026-11-28.
- **Stored data:** `RecordDistillHanded` retires; `DistillPurpose.kind` becomes an enum.

##### S07-8. Rules stated here and again elsewhere. VERIFIED here; the aggregate was read at `aggregate.rs:122-211, 736-778, 866-925`.

- `PlanStale` is produced at four layers: the client etag check (library_writes.rs:345), the aggregate's `fresh`/`fresh_under`, the operation's compare-and-swap via `not_made` (:616), and the hand-built retry refusal (:721).
- `ResourceExists` and `NoSuchResource`: the aggregate's `present`/`absent` and `not_made`.
- `OneChangePerCall`: `outside_of` (:139), `writes::shape`, and the aggregate's `one_file`.
- `removal_refused`: daemon and aggregate (S07-2).
- Trust: this crate computes `etag_of`; the client sets the actor and both etags (trust.rs:8-11, an L4 instance).
- `preview_run` fabricates an `EnqueueRun` (5-F9).
- `parent_of` exists five times (D10).
- Retention default: `default_cutoff` (destroy.rs:463) beside `session-index/src/retention.rs`.

##### S07-9. spawn_blocking and tokio. VERIFIED.

- Two spawns: `deps_writes.rs:325` (T19) and `containers.rs:197` (T20), plus the unbounded tokio channel in `ContainerStream`.
- The foreign plan (foreign.rs:216) runs inline while the deps plan is moved off-task: the same kind of work, two rules.
- Every `async fn` in this slice does synchronous filesystem or git work inline (`operations.operate`, `scanner`, `cache.identify`, `files.survey`/`size`, worktree git, `libraries.read`, `trusts.settings`, `work.check`). The only real awaits are `edge.handle`, `edge.events` and `resolve`. It is safe only because the gRPC layer runs each handler on the blocking pool.
- **Target:** these use cases are synchronous over ports, with the edge the one async boundary. `ContainerWork::build` takes the edge's sink and cancellation. The Forge adapter is runtime-free. Then this half of the crate needs no tokio.
- **Deletes:** about 60 lines.
- **Test:** T19's.

##### S07-10. Small duplicates. VERIFIED.

- `env_of` (destroy.rs:665) is `pairs` (library_reads.rs:119).
- `fact_book` (destroy.rs:617) is `sessions::fact_book` (and `approvals::fact_book`).
- `removal_id` (destroy.rs:472) is `keyed_request_id` (distill.rs:81).
- `worktree_report` rows (destroy.rs:1203) are `scratch_rows` (worktrees.rs:79) (5-F10).
- `Places::worktrees` and `Scratches::worktrees` are two ports with one signature.
- The `Evidence { tree_reads: true, .. }` literal appears four times, and the `Failure::Rejected` mapping four times.
- About 90 lines.

#### 3. Dead code and one-caller list

- `init.rs:297` `init_with(.., verb)`: one caller, always `VERB`.
- `clean.rs:147` `shape.unwrap_or(Shape::Purge)`: unreachable, `None` returned at :135.
- `deps_writes.rs:623` `intend_pull`'s `_root`: unused.
- `destroy.rs:1004-1018` `Unconfigured::retention`: unreachable by its own comment.
- `distill.rs:257, 276` `clear`: a proto field answered `Unimplemented`.
- `keys.rs:30-41` default `replace` body: exists only for cargo feature unification.
- `library_reads.rs:44-51` `Libraries::present_files` default: a test convenience in the port.
- `foreign.rs:361-407`: a redundant inner block.
- `library_writes.rs` `Wrote.source`: set to empty at five of six sites; only the export uses it.
- `foreign.rs:192` `after_step` and `deps_writes.rs:180` `tree_points`: test kill-point names in production.

#### 4. Stale docs and comments

- `core/read-model/library-checkout/src/lib.rs:246`: says nothing records `TreeInstalled`; `deps_writes.rs:717` does.
- `destroy.rs:519`: says "into its checkout's trash"; the code trashes under the ctxloom home (:529).
- `destroy.rs:1128`: the doc for `deletion` sits above `CONFIRM_NEED`.
- `trust.rs:1-11`: describes grant and revoke; the file serves only `GetTrust` and `ListTrusts`.
- `library_writes.rs:8-11`: describes one step per write; `carry_out` runs sequences.
- `library_reads.rs:107`: credits the trust verdict to `read_site`; it is in `resolve` (:257).
- `setup_reads.rs` and `containers.rs`: reads bounded by `LibraryWriteRequest`.

#### 5. Rulings cited

- **Owner 2026-11-12, ruling 131 (T1):** the destroy runs inside the daemon, the store's one owner. destroy.rs:1-4.
- **Rulings 94, 94b, 94c, 98; D28 K3, M3:** children closed and the owner told before a purge; the name claim is kept. destroy.rs:135, 214.
- **O2 / T28 / step 10b U9:** a removal or write is a recorded sequence. destroy.rs:6; library_writes.rs; clean.rs.
- **AIP-155:** request-id retry and the export record. library_writes.rs:529; destroy.rs:117.
- **AIP-154 / U11:** removal etag and the Confirm need. destroy.rs:1157.
- **Owner 2026-11-18:** the library is git-free (foreign.rs:290; deps_writes.rs:299); every request carries a `Caller` (program.rs:1); the daemon owns the distill's model call (distill.rs:1).
- **Owner 2026-11-18 night:** an export is recorded on its source tree. library_writes.rs:529.
- **D2's EXCEPTION:** `bundle export` writes outside the trees. library_writes.rs:121.
- **G12:** trash is kept 7 days. library_writes.rs:66; clean.rs.
- **Owner 2026-11-19 batch 3, ruling 146:** init answers one message. init.rs:15.
- **Owner 2026-12-02:** default setup after a first init. init_setup.rs:1.
- **Owner 2026-11-28:** the distill write follows from the recorded answer. distill.rs:355.
- **Rule 6, D28:** the hand is recorded before launch. distill.rs:225.
- **Owner 2026-12-03:** container verbs run in the daemon. containers.rs:1.
- **Ruling 142, step 8 U1/U2, D13:** trust preview; the client stamps. trust.rs:1-11.
- **Owner 2026-11-14, owner answer H:** dry-run names stay unresolved; untrusted settings are judged. library_reads.rs:301-304.
- **ONE WRITER:** keys.rs:1. **M5:** purge build. destroy.rs:676. **S7:** caller's environment for git. destroy.rs:67.

#### 6. Coverage ledger

Read in full:

| File | Lines |
|---|---|
| deps_writes.rs | 813 |
| destroy.rs | 1232 |
| distill.rs | 468 |
| foreign.rs | 419 |
| init.rs | 736 |
| init_setup.rs | 249 |
| keys.rs | 86 |
| library_reads.rs | 359 |
| library_writes.rs | 829 |
| clean.rs | 167 |
| containers.rs | 207 |
| infrastructure.rs | 71 |
| program.rs | 27 |
| setup_reads.rs | 104 |
| trust.rs | 134 |
| worktrees.rs | 102 |

Read in part, outside the slice:

- `library-tree/src/aggregate.rs` 197-236, 736-778, 866-925, and `state.rs` 309-333.
- `library-checkout/src/lib.rs` 205-264.
- `sessions/src/ids.rs` 35-52; `sessions/src/projects.rs` by grep only.
- `reclaim-application/src/remove.rs` 55-100.
- `library-api/src/observe.rs` 560-595; `library-api/src/writes.rs` function list only.

Not read:

- This slice's `*.test.rs` files.
- server.rs callers.
- `distill_runs`, deps-application, and the `DepsPlans`/`ForeignPlans` wirings.
- The concurrency-limits inventory, the reprise JSON and `docs/architecture.md`.
- Appendix A of the bug review beyond slices 5 and 9. From that review I read section 2, section 3 as far as D15 (lines 280-317, not 318-370), section 5, and T19-T21.


---

#### S13 report: library-application, non-write files

##### 1. Concept map

- **`Library` / `Project`** (`project.rs`): ports plus an opened project (config + catalog). Every read is `Library::run(flags, |p| ...)` returning `Outcome<T>` (result + notices). No events or streams here; the files are the record.
- **`Config`** (`config.rs`): the layered config as a ply graph (`evaluated`, `raw`), plus `held_back` (untrusted keys). It is the only loader that applies trust strip, home-only keys, env and `--config-set`.
- **`DryRun` / `Previewed`** (`run.rs`, `views.rs`): today's de facto launch plan. Both planners (run-application `one_shot.rs`, daemon-application `plan_child`) call `Library::dry_run`.
- **`EnginePackage`** (`package.rs`): what a profile set carries (commands, skills, MCP, hooks), at rest and at launch.
- **Catalog reads**: bundle, item (fragment/command), skill, profile, MCP, search, premises.
- **`AppError` / `Notice`** (`error.rs`): the crate's refusals and, in practice, the whole system's notice bag.

##### 2. Cruft items, ranked

**S13-1. The launch plan is a view with 9 `#[serde(skip)]` fields, copied out by two consumers. VERIFIED** in this slice; consumers read at the cited lines only.
- Evidence:
  - `views.rs:632-700`: `DryRun` serializes the display half and skips the plan half (`axes`, `model`, `effort`, `permissions`, `drive`, `settings_agent`, `surfaces`, `untrusted`, `dotenv`).
  - `run-application/src/one_shot.rs:1060-1125` (`order_for`) and `run-application/src/hosted.rs:44-93` (`hosted_child`) each copy those fields into their own struct.
  - `one_shot.rs:267-300` `settings_of(plan, engine)` converts `Drive` to `run_ports::EngineSettings`, and silently falls back to engine built-ins when `plan.engine != engine`.
  - "Which agent is this plan for" is re-derived twice: `one_shot.rs:216-222` and `daemon-application/src/daemon.rs:2026-2030`.
  - `DryRun.runtime` (`run.rs:547`, the agent's as-written) and `DryRun.axes.1` (`run.rs:559`, resolved) are two runtimes in one struct.
  - Three auth types for one setting: `library::AuthSource`, `engine_noun::AuthSetting` (view), `run_ports::AuthSetting`.
  - Two functions named `settings_of`, in two crates, that do different things (`engine_noun.rs:295`, `one_shot.rs:267`).
- Target: one `LaunchPlan` value type, not a view, produced by one `fn plan_launch(config, catalog, engines, LaunchRequest { agent, engine, selection, no_context, workspace, trusted }) -> Result<LaunchPlan, Refusal>`.
  - Fields: resolved agent name, engine, `EngineSettings` already in launch terms, runtime, workspace axis, context, surfaces, dotenv and secret files, `untrusted`, `fatal`.
  - Callers: the one launch planner (one-shot and child alike, per the ruling), `run --dry-run` (which renders it), doctor's per-agent check (S13-4), and `agent show` (S13-5).
- Deletes: about 70 lines of the `DryRun` plan half, `planned_agent`, `chosen_engine`, the run-application `settings_of` and the two field copies; about 150 production lines across three crates.
- Rulings: 57 (`--engine` uses the agent's block for that engine), 135/137 (permissions verbatim), 168 (engine advice is a notice), 2026-11-12 (everything rides the launch), 2026-11-27 and 2026-12-06 (dotenv, `${file:}`).
- Stored data: none if `LaunchPlan` maps onto the existing run spec.
- Risk: medium; it touches both planners.
- Test: one table over (config, agent, `--engine`) asserting the one-shot order and the hosted child receive the identical `LaunchPlan`; a plan for engine X asked to launch Y is a type error or a refusal, never built-ins.

**S13-2. Runtime and workspace axes resolved by a second, wrong resolver. VERIFIED** (cites 8a-F1).
- Evidence: `run.rs:91-106` `axes` reads `self.config.text("runtime")`, but `runtime` is a `{use: ...}` map, so the fallback is always `"host"`. The correct chain is `library/src/config/engines.rs:508-537` `runtime_of` (agent, then `engines.<e>.runtime.use`, then `runtime.use`). The agent-less branch of `launch_of` returns `runtime: None` (`run.rs:352`), which is how the bug is reached. `agents.rs:409-440` `image_base` hand-walks `runtime.<variant>.base` as a third reader of the runtime block.
- The agent-less launch is the missing concept. `launch_of` (`run.rs:268-358`) has two arms, where the `None` arm drops model, effort, permissions and runtime, and makes settings conditional on `--engine` being typed.
- Target: an agent-less launch is `effective(engine, no agent)` through the same function; `axes` is deleted; runtime is a field of the plan with its source.
- Deletes: `axes` (16 lines), the `None` arm (about 30), `image_base` once runtime is typed (about 35).
- Risk: behaviour change. Agent-less runs would start honouring `runtime.use`, which needs an owner decision.
- Test: `runtime: {use: container-rootless}` plus `run --profile dev` plans `container-rootless`.

**S13-3. One config, two resolvers, seven load policies. VERIFIED** for `config.rs` and `from_texts`; `auth-application` read at lines 165-180 only (cites D5, 8b-F4, 8b-F8).
- The run's loader is `config.rs:67-155` `load`, with `judge_layer` at `:168-257`. It applies the trust strip (`engines::strip_project_only`, `:209`), home-only keys (`:221`), secret-literal judging, unknown-key dropping under degraded, engineless-agent dropping, env and `--config-set` layers, and schema validation of overrides.
- `library/src/config/evaluated.rs:381-397` `from_texts` does none of that. It calls `read::read(text).ok().flatten()` per layer and `Evaluated::unjudged`. Its only caller is `auth-application/src/lib.rs:176` (doctor credentials, AuthStatus). So doctor sees an untrusted project's `engines.*.auth`, which a run holds back, and never sees env or `--config-set`.
- The one resolver should be `load`'s body as a pure function in the config crate: `resolve(LayerTexts { home, project }, environ, ConfigSet, Trust, Strictness, declared) -> (Config, Vec<Notice>)`. `from_texts` is deleted, and auth-application receives a `Config`.
- `load` is called with seven distinct (environ, degraded, trusted) combinations:
  1. `project.rs:265-271` `run`: degraded = flag OR `CTXLOOM_DEGRADED`.
  2. `project.rs:213` `run_settings`: flag only, and errors become `None`.
  3. `project.rs:233` `engine_drive`: flag only (dead code).
  4. `project.rs:248` `preferred_format`: forced degraded.
  5. `unresolved.rs:25-28`: forced not degraded.
  6. `doctor-checks/src/doctor.rs:319`: empty environ, default flags.
  7. `ctxloom-compose/src/daemon/home_config.rs:20`: empty environ, home only.
- `trust.rs:28-48` `trust_settings` re-reads the project layer and re-runs `strip_project_only`, so the same strip happens twice with two result types (`Config.held_back` paths, and `HeldBack {path, value}`).
- `load` evaluates the graph three times (`config.rs:106-110`) only to diff schema violations per layer; `Config.raw` exists only for `config show --raw`.
- Target: `Strictness { Strict, Degraded }` and `Trust` as explicit arguments, with no clones of `Flags` mutated in place. One evaluation, with violations attributed by each leaf's layer. `resolve` returns `held_back: Vec<HeldBack>`, and the trust preview reads that.
- Deletes: `from_texts` plus `named_layers` (about 35), the triple evaluation (about 40), `run_settings` / `engine_drive` / `preferred_format` loader copies (about 50), `trust.rs` layer re-read (about 20).
- Rulings: 46 (project-only keys), 142, 2026-11-17 (`--raw`), D15 (a layer of another generation is refused), D7.
- Stored data: none.
- Test: table over (layers, trusted, env) asserting doctor's `ready` equals the run's credential check (the D5b test), plus "an untrusted project's `auth` is invisible to doctor".

**S13-4. Doctor's agent checks do not use what a run resolves. VERIFIED.**
- `losses.rs:67-69` `agents_losses` uses `engine_or_default(&agent.engine)` (the as-written engine) and `agent.profiles`. A run uses `effective_of(agent).engine` and the binding's profiles. `agents.rs:278-279` does the same for `agent show`'s `not_carried`.
- `unresolved.rs` already does it properly, with a full `dry_run` per agent (8a-F5 notes the cost: it reads `.env` and secret files).
- Target: `plan_launch` has a cheap "resolve only" stage (agent to engine, profiles, set) that losses, requirements and unresolved all take.
- Deletes: `engine_or_default` and its two call sites (about 15).
- Test: an agent whose engine comes from the default, on a lossy engine, reports the same engine in `agent show`, doctor and dry-run.

**S13-5. `agent show` versus `run --agent` resolve different profiles. VERIFIED** (cites 8a-F4, D13).
- `agents.rs:306-310` `resolve_agent` falls back to `default_agent_profiles()` when the agent has none. `run.rs:193-200` `binding` takes `agent.profiles` as written, which may be empty. `losses.rs:69` uses the as-written list too.
- "No profiles means the default agent's" also appears at `package.rs:237-241` and `run.rs:670-674` (`assemble`); there it is a request default, which is legitimate.
- Further differences:
  - `agent show` assembles with `Surface::AtRest`, and a run with `Surface::Launch`.
  - `agent show` computes MCP via `served` (no companions, `agents.rs:353`), and a run via `served_from(catalog_with_companions)` (`package.rs:273`); this is 8a-F3.
  - `run.rs:634` calls `self.served(&set, findings)` only for its findings and discards the map; then `carried` computes it again on the other catalog.
- Target: `agent show` is `plan_launch(agent)` rendered. One `served(catalog_with_companions)`; the non-companion `served` wrapper is deleted.
- Deletes: `resolve_agent` body, `served` wrapper and the duplicate call (about 45).
- Test: for every agent in a fixture, `agent show`.fragments equals `dry_run`.fragments.

**S13-6. `error.rs`: 62% is hand-written `Diagnostic` table. VERIFIED.**
- Each of the 46 `AppError` and 57 `Notice` variants is written four times: definition, `code()` arm, `args()` arm, sample. The shape:
  ```
  AppError::ViewMissing { .. } => code!("view-missing"),
  AppError::ViewMissing { kind, name } => vec![("kind", kind.as_str().into()), ("name", name.as_str().into())],
  Box::new(AppError::ViewMissing { kind: s("fragment"), name: s("nope") }),
  ```
- Lines: `code` 244-293 (50), `args` 295-462 (168), `Notice::code` 700-764 (65), `Notice::args` 766-943 (178), samples 945-1310 (366). That is about 827 of 1,330.
- Both `args` functions carry `#[allow(clippy::too_many_lines)]`; `version_args` (`:439-462`) and `unknown_key_args` (`:1312-1326`) exist only to get under that lint.
- Two real irregularities a derive must cover: a code chosen by field (`NoEditor.template`, `RuntimeOverride.change`), and an extra derived arg (`near`).
- Target: `#[derive(Diagnostic)]` with `#[code("...")]`, the kebab-case variant name as the default code, fields as args, `#[nested]`, and `#[sample(...)]` or a derived `Arbitrary`-style sample.
- Deletes: about 750 lines here; the same derive covers `write/error.rs` and every other crate's copy.
- Stored data: none (codes unchanged).
- Risk: low.
- Test: the existing catalog test (every sample's code has an `.ftl` message with exactly its args) runs unchanged over derived samples.

**S13-7. `Notice` is the system's notice bag, housed in the library use-case crate. VERIFIED by grep** for constructors (cites 8b-F11).
- 21 variants are never constructed in this crate, for example:
  - run-application: `EnvUnset`, `EnvNotPassed`, `UntrustedDotenv`, `UserSettingsLeftOut`, `CheckoutLeft`.
  - ctxloom-compose: `SignalsDeaf*`, `StoppedByDaemon`, `Dependencies*`.
  - run-control: `StopNotSent`, `StopNotDelivered`, `SessionEnded`.
  - daemon-api: `CompanionHintsIntro`, `CompanionNotInstalled`.
  - library-cli: `Body*`, `DistilledStale`, `NoEditor`, `AgentNotDefinedYet`.
- `AppError::UnsupportedFormat` and `RunNeedsDryRun` are constructed only in library-cli; `InfrastructureOff` and `DistillFailed` only in daemon-api.
- `StaleDistilled` (library) and `DistilledStale` (CLI) are two notices for one fact.
- `collapse_stale` compares by code string because a daemon-told notice arrives as `Notice::Engine` (`error.rs:675-684`), so `Notice::Engine(run_ports::Advice)` doubles as "any foreign coded notice".
- Target: a notice is `coded_diagnostic::Report` (code + args) on the wire and in `Outcome`. Each crate owns its own notice enum and catalog. `Outcome.notices: Vec<Report>`.
- Deletes: about 25 variants times 4 sites (about 250 lines, overlapping S13-6), `collapse_stale`'s code-compare trick, and one of the stale pair.
- Test: each crate's catalog test covers only its own codes; this crate's `.ftl` holds no code it never emits.

**S13-8. Presentation in the application layer. VERIFIED** for this slice; "no production serializer" is INFERRED from grep (the library-cli emitter requires `Lifts + SchemaName + Serialize`, which are proto types; I did not read it end to end).
- `views.rs` has 32 `Serialize` derives, 97 `skip_serializing_if` and 28 `#[serde(skip)]`. Its header says the shapes "are the JSON the commands print (Go's `--format json`, field for field)". Since step 10a U2 the CLI renders from the daemon's proto message, and I found no `serde_json::to_*` in any non-test file that names `library_application`. The serde layout looks vestigial; the `skip` fields are the ones that actually carry the API data.
- Text rendering in this crate:
  - `json.rs`, all 106 lines (`flow`, `document`, `document_text`, `permissions`).
  - `config_show.rs:78-158` (`config_yaml`, `typed_of`, `json`: a `Typed` to JSON to `Typed` round trip, because the read's message "holds no written order").
  - `AgentRow.engine_lines`, `PermissionsSetting.line`, `NotCarried::line`, `passed_verbatim`.
  - `bundles.rs:242` `library_preview` (70-byte cut with an ellipsis), `tree::dump` into `BundleView.content`.
  - `shown.rs` (Windows path spelling).
  - English hints: `LISTING_HINT`, `NO_PROJECT_HINT`, `PROFILE_HINT` (`project.rs:434-443`), `refuse_empty`'s `format!` detail (`run.rs:736-749`), `requirements`' error sentence (`agents.rs:345-347`), `config.rs:187, 232` English `detail` strings.
  - Two wording channels: `Library::with_words` / `say`, and `agent_show(.., say)` taking a second `say` parameter (`agents.rs:48-55`), which its only caller fills from `library.say` (`library-api/src/reads.rs:300`).
- `json::document_text` is the exception: it produces the permissions document handed to the engine verbatim (rulings 135/137), so it is plan data and belongs with the plan.
- Target: views are plain data mapped once to proto; text, flow-YAML, hints and previews live in the CLI; errors carry a typed cause instead of a pre-worded string (`resolution_error`, `requirements_error`).
- Deletes: about 130 serde attribute lines, most of `json.rs`, the `config_show` round trip (about 80), the hint constants and line fields (about 40); about 300 lines.
- Rulings: 67, 139, OD-40, 2026-11-17 (text prints canonical forms).
- Stored data: none.
- Test: a view type that is not `Serialize` compiles everywhere; the CLI's golden outputs are unchanged.

**S13-9. Per-noun twins: fragment and command are one "item body". VERIFIED.**
- The same `match kind { Fragment => bundle.fragments.get(n).map(|f| &f.body), Command => bundle.commands.get(n).map(|c| &c.body) }` plus an `available` list appears at:
  - `items.rs:262-276` (`item_show`)
  - `distill.rs:154-168` (`distill_source`)
  - `bundles.rs:279-292` (`view_item`)
  - `items.rs:309-318` (`stale_distilled`)
  - `bundles.rs:171-204` (`ShownFragment` / `ShownCommand`, differing by one field each)
  - `search.rs:138-186` (`find_fragments` / `find_commands`)
- "Serve distilled only when fresh" is written at `items.rs:279-280` and `bundles.rs:295` (8b-F5).
- Three names for the directory: `Kind::dir` ("commands"), `Kind::tree_dir` ("prompts"), and `selector_dir` (`items.rs:425`). `Kind` versus `refs::ItemKind` is a mapping type that exists because the tree says `prompts` and the reference says `commands`.
- SKILL.md front matter is parsed twice: `items.rs:449-508` `load_skill` (withholds on failure) and `package.rs:385-435` `add_skill` (ships with empty fields); this is 8b-F6. Three structs for one skill file: `LoadedSkill.files` tuple, `PackagedFile`, `surface_ports::SkillFile`. `PackagedCommand` / `PackagedMcp` / `PackagedSkill` exist only to be re-copied by `EnginePackage::inputs` (`package.rs:114-177`).
- Search has five `find_*` functions (`search.rs:138-270`) with one shape: a list, a how-matched ladder, a `SearchHit`.
- Target: `Bundle::body(ItemKind, name) -> Result<&ItemBody, Missing { available }>`, `ItemBody::served(want_distilled) -> (text, distilled, stale)`, one `Skill::parsed()` in the read model, one `Searchable` row (name, description, tags, located), and the package built directly as `surface_ports::Inputs` plus sources.
- Deletes: about 60 (body twins), 50 (skill parse), 60 (`Packaged*` copies), 70 (search); about 240 lines.
- Risk: low.
- Test: one parametrised test over `ItemKind` for show, distill and view; a skill with broken front matter is withheld identically from `skill list` and from the package.

**S13-10. Reference and key formats by string. VERIFIED** (extends D10, 8b-F7).
- `"ctxloom+local:"`, `"#profiles/"`, `"#mcp/"` and `"ctxloom+companion:"` are formatted or split in 8 non-test files.
- `profiles.rs` has four helpers over one split: `ask_name`, `display_name`, `shown_name`, `bundle_of` (`:87-98`, `:357-369`), plus `PROJECT_BUNDLE`.
- Two companion-reference tests: `items.rs:518` (`refs::Parts::parse(..).class`) and `search.rs:281, 294` (`starts_with(COMPANION_PREFIX)`).
- `agents.rs:461` `canonical_bundle` wraps `refs::bundle_ref_and_version`; `search.rs:278-290` `locate` splits by hand; `package.rs:392` reconstructs `ctxloom+local:{bundle}` to look up an entry it was just handed.
- Target: typed `BundleRef` / `ItemRef` / `ProfileKey` in the read model with `Display` and `FromStr`; no string surgery here.
- Deletes: about 60 lines.
- Test: property test `ItemRef::from_str(x.to_string()) == x`; grep finds no `"#profiles/"` outside the refs module.

**S13-11. `Agent` (as-written binding) duplicates `Effective`. VERIFIED.**
- `config.rs:459-476, 623-659`: `Agent::of` hand-reads `engine.use`, `model`, `effort`, `runtime.use`, `env` and `session_home` from the raw tree, with its own `DEFAULT_ENGINE` fallback (`:629-633`). `engines::effective` resolves the same from the graph. In this slice `Agent.model`, `.effort`, `.env` and `.session_home` feed only `Agent::row`, a listing; grep also finds `agent.model` / `agent.effort` read at `write/agents.rs:471`, which I did not read.
- `drop_engineless_agents` (`config.rs:426-455`) mutates the layer before the graph ("Go drops an agent...") while the write side has `check_written` (8a-F6).
- Target: `AgentBinding { name, profiles, description, driving }` plus `Effective` for the rest; an unbound agent is a schema finding.
- Deletes: about 80 lines.
- Test: `agent list` rows built from `Effective` equal today's for bound agents.

**S13-12. Trust asked three ways. VERIFIED.**
- `Flags.trusted` (config strip, dotenv), `Library.trust: Option<TrustAsk>` (an `Rc<dyn Fn() -> bool>`, consulted only for the project `ctxloom` bundle, `items.rs:135-137`), and `DryRun.untrusted` (settings held back, judged later at enqueue by the daemon).
- The `Rc` closure is one reason `Library` is not `Send` (8b-F12; the other is `Rc<dyn RemoteLibrary>`).
- Target: `Trust` resolved once by the caller and passed as a value into `resolve` and `plan_launch`.
- Deletes: `with_trust`, `TrustAsk`, the `passed_over` branch's closure plumbing (about 25); it unblocks a `Send` library.
- Rulings: 128, 142, step 8 U2/D4, Q8.
- Test: `operational_prompt` with `Trust::No` uses the built-in without calling out.

**S13-13. `fakes.rs`: 826 lines under `src/`, compiled under `cfg(any(test, feature = "test-support"))` (`lib.rs:24`). VERIFIED.**
- It is not in a production build, but it is one `Mem` god-fake implementing 6 ports (`ContentRepo`, `ConfigFiles`, `UserFiles`, `Scaffold`, `Editor`, `CompanionProbe`).
- It carries a second copy of the engine credential table (`fakes.rs:806-826` `declared()`: claude-code = subscription/api-key/login/none, opencode = provider-keys/login/none), which is L6-style engine knowledge that can drift from the adapters.
- It hard-codes `content/bundles/v2` three times (`:375, :416, :455`).
- `diagnostic_samples` (`error.rs:945`) and `engine_noun::shown` (`:20-31`) are also feature-switched; `shown` changes product behaviour under `test-support`, hiding `mock-*` engines by a name prefix.
- Target: fakes of ports live beside the ports (a `ctxloom-ports` test-support module); `declared()` comes from `engine-test-support`; a mock engine declares `hidden: true` instead of the prefix-plus-feature test.
- Deletes: nothing net; 826 lines move, and about 25 duplicated lines go.
- Risk: low.

##### 3. Dead code and one-caller list

- `project.rs:233` `Library::engine_drive`: no caller (8b-F10).
- `package.rs:207, 523` `set_output_dir`, and `:215, 534` `set_premised`: no caller (8b-F10). `set_statusline` (`:221, 550`) is an unguarded read-modify-write behind two callers (8b-F3); all three are writes living in a read file.
- `package.rs:226` `Library::engine_names`: no caller (setup-application has its own).
- `config_show.rs:31` `Library::config_sections`: no caller.
- `lib.rs:58-59` `#[allow(unused_imports)] pub use ... {HomeOnly, HOME_ONLY}`: `HOME_ONLY` has one user (`library-cli/src/commands.rs:143`); `HomeOnly` has none.
- `error.rs:53` `InfrastructureOff`, `:92` `UnsupportedFormat`, `:139` `RunNeedsDryRun`, `:143` `DistillFailed`: constructed only outside this crate.
- `error.rs:578` `StaleDistilledCount`: constructed only by `collapse_stale`.
- `views.rs:164-166` `Viewed::Nothing`: a default that exists only so `BundleView` can derive.
- `views.rs:58` `BundleRow.held`: always `false` (`bundles.rs:58`).
- `views.rs:540-544` `McpShow.found`: always `true` (`agents.rs:255`).
- `items.rs:177` `ItemRow.remote`: always empty; `bundle_label` always equals `bundle`.
- `project.rs:203` `degraded_by_environment`: `pub`, one internal caller.
- `agents.rs:22` `STAGED`: one user; overlaps `library::companion::SHIPPED` (8a-F6).
- `run.rs:634` `self.served(...)`: result discarded.

##### 4. Stale docs and comments

- `run.rs:4-5`: says the launch, surfaces and isolation "are later slices'; what a preview shows of them is left out here". The function builds surfaces, drive, dotenv and secret files.
- `views.rs:628-630`: says `resolved`, `environment`, `delivery`, `engine_home` "arrive with those slices". No such fields exist; the equivalents are the skipped fields.
- `views.rs:1-3`: says the shapes are the JSON the commands print. The CLI renders proto messages (INFERRED, see S13-8).
- `error.rs:103-104`: `SearchRemote` is "until the remotes arrive". Remotes exist; `search.rs:59` raises it only when no remote port is wired.
- `run.rs:87-90`: the `axes` doc says "the agent's own, else its engine's default, else the project's, else the host". The code skips the engine's and cannot read the project's.
- `fakes.rs:231-232` and `:289-290`: doc comments attached to the wrong functions (two stacked doc lines; `log()` is undocumented).
- `error.rs:1-3`: "a library or adapter error passes through as itself" omits that the enum is the system-wide bag.
- `agents.rs:87`: says `bundle mcp-server show`; the module header says `mcp server show`.

##### 5. Rulings cited in this slice

- 46: project-only keys held back from an untrusted project (`config.rs:54`, `trust.rs`, `error.rs:556`).
- 57: `--engine` runs the agent on that engine with its block (`run.rs:275`, `engine_noun.rs:194`, `config.rs:474`).
- 59, 60: `sync.on_run`, `content_form`, statusline defaults (`config.rs:31, 551, 566, 594`).
- 66: env merged key by key (`engine_noun.rs:102`).
- 67: agent listing in config shape (`config.rs:662`).
- 68: default-engine block notice (`error.rs:525`).
- 69, 79: opencode keys optional (`engine_noun.rs:250`).
- 73: engine judged before agent (`run.rs:148`).
- 89, 106: `output.dir` default `ctxloom/` (`config.rs:25`).
- 110, 111: built-in bundles join the catalog (`project.rs:166`).
- 128: operational prompts overridden whole by a project `ctxloom` bundle (`items.rs:86`).
- 133-139: permissions document verbatim, unchecked (`json.rs`, `engine_noun.rs:89`, `views.rs:418`).
- 142, step 8 U1/U2, D3, D4, D7, Q8: trust preview and held-back settings (`trust.rs`, `run.rs:827`).
- 149, 152, 153: exit classes (`error.rs:188`).
- 168: engine advice is a notice, never a refusal (`run.rs:297`, `project.rs:52`).
- 169: user settings left out (`error.rs:527`).
- D15: a config layer of another generation is refused (`config.rs:336`).
- OD-6 (ctxloom MCP name), OD-8/9/10 and D1 (one probe, probe site, disabled companions), OD-22 (companion hooks), OD-38 (`--no-context`), OD-40 (`Located`), OD-41/D16 (approval timeout).
- T30/S51: a stale distilled form serves the original.
- E2, s3-Q5: the premise index as data, per surface.
- Dated rulings:
  - 2026-11-12: `config.premised`; skill executable bit from metadata; everything rides the launch.
  - 2026-11-13: `session_home`; no work domain or provenance.
  - 2026-11-15: `drain_timeout`.
  - 2026-11-17: `--raw`; canonical text; an empty listing.
  - 2026-11-18: the daemon owns the distill call.
  - 2026-11-19: bundle dependents.
  - 2026-11-27: env names and sources; fail closed.
  - 2026-12-06: `${file:PATH}`.
- j000800, j002200: journal references for companion-absent and host-home notices.

##### 6. Coverage ledger

Read in full (production, 8,984 lines): `agents.rs` 464, `bundles.rs` 366, `companions.rs` 155, `config.rs` 743, `config_show.rs` 159, `distill.rs` 187, `engine_noun.rs` 375, `error.rs` 1,330, `fakes.rs` 826, `items.rs` 541, `json.rs` 106, `lib.rs` 108, `losses.rs` 145, `package.rs` 570, `profiles.rs` 369, `project.rs` 472, `run.rs` 848, `search.rs` 313, `shown.rs` 38, `trust.rs` 68, `unresolved.rs` 62, `views.rs` 739.

Outside the slice, read in part only:
- `library/src/config/evaluated.rs` 360-420 (`from_texts`, `named_layers`).
- `library/src/config/engines.rs` 500-540 (`runtime_of`).
- `run-application/src/one_shot.rs` 95-135, 200-300, 1060-1130.
- `run-application/src/hosted.rs` 20-95.
- `daemon-application/src/daemon.rs` 2010-2060.
- `ctxloom-daemon/src/lib.rs` 425-470 and `hosted_oneshots.rs` 175-200.
- `auth-application/src/lib.rs` 165-180, `doctor-checks/src/doctor.rs` 310-325, `ctxloom-compose/src/daemon/home_config.rs` 12-26.

Not read: the `write/` subdirectory (out of slice), this slice's `*.test.rs` files, and `git log` bodies (only the last five subjects for `run.rs`). Caller counts in sections 2 and 3 come from grep over non-test `.rs` files under `crates/`. The reprise JSON query returned nothing for these files (probably my jq shape), so no group ids are cited.


---

#### S14 report: library writes and the library API

##### 1. Concept map
- **Use case** (`library-application/src/write/*`): reads the catalog and config, builds a file-level `Plan` (`plan.rs`) or a config-section edit (`configfile.rs:39 update_config`), and "writes" through ports.
- **Recorder** (`recording.rs`): port decorators that turn those writes into `Planned` values, plus the content ids of what was read.
- **Shape** (`library-api/src/writes.rs`): reverse-engineers `Vec<Planned>` into one step (Replace, Create, Trash, Move, Purge, Sequence), then restates it as `Intended`/`Step` (the domain command) and as `Operation` (the port).
- **Daemon write protocol** (`daemon-api/src/library_writes.rs`): observe, known?, plan, intend, operate, re-observe, answer.
- **Observer** (`observe.rs`): scan, then a `RecordTreeListed` fact on the library-tree stream; it also owns the staging sweep, the trash purge and the hook trust window.
- **Stream ownership**: the library-tree stream (one per checkout or home tree) owns listings, intents, step ends, trash slots and exports. Nothing in this slice owns the write's *answer*.
- **Wire mapping**: `names.rs` (resource names both ways), `resources.rs` (views to messages), `served_writes.rs` (28 verbs as `plan`/`respond`), `deps_wire/*`.

##### 2. Cruft items, ranked

**S14-1. One write is restated in six vocabularies, and the middle ones guess what the first one meant. VERIFIED** (in slice; the library-tree `Step` definition and aggregate `leaves` were not read).
- Evidence, in order of restatement:
  - `ctxloom_ports::Change` built by `plan.rs:68-123`.
  - `Planned` (8 variants, `recording.rs:27-66`) with merge rules: `apply` folds into a prior `NewBundle` (`:185-221`), `remove_bundle` cancels a claim (`:223-241`), `layer` keeps the first base (`:253-267`).
  - `Shape` (`writes.rs:43-76`).
  - `Intended` plus a hand-rolled oneof `Step` with five `Option`s and `no_step()` (`writes.rs:587-650`).
  - `Operation`, built twice (`writes.rs:137-175 operation`, `:749-801 operation_of`).
  - `expected_in_tree` (`writes.rs:671-731`) against the aggregate's `leaves` (9-F3).
- `shape()` infers intent from file lists:
  - "several removes of one item" by the `.distilled.md` suffix (`writes.rs:431-441`);
  - "several writes under one directory with no bases" means a new skill (`:368-400`);
  - `[BundleGone, NewBundle]` of one name means a forced-import sequence (`:293-319`).
- `Base` to `DirtyPath` (the same pair, path and oid) is converted three times (`writes.rs:84-92, 507-516, 750-759`).
- The content id is computed by two functions (`recording.rs:108 library::sha256::hex`, `library_tree::content_id`).
- The lesson encoded: use cases were ported from Go as "do the writes", and the daemon bolted on "record, then guess".
- Target shape: a use case returns `Planned { step, answer, preview }`, where `step` is the domain's step value (a true oneof) carrying its bases and new bytes. The `Operation` and the expectation are each one function of that step. No recorder for writes, no `Shape`, no `Intended`.
- Deletes: about 350 of `recording.rs` (the `Planned` merge machinery; read tracking moves into the plan), about 450 of `writes.rs`, `OneChangePerCall` as a runtime refusal for most verbs. About 800 production lines, about 700 test lines.
- Rulings: T28 (sequence), T29 (one change per call), D2 EXCEPTION (export has no intent), G12, U8.
- Stored data: `Step` could become a proto oneof (needs an upcaster for `ChangeIntended`), or keep the wire shape and only change the Rust type (none).
- Risk: medium; 28 verbs touch it.
- Test sketch: for each verb, `plan(...)` returns a step equal to today's `shape(recorder.take())` (a golden table), then delete the right-hand side.

**S14-2. The recorder's base is the last read, but decisions are made on the first; the plan and the catalog are two reads of one tree. VERIFIED** (confirms 8a-F2; adds the structural cause).
- Evidence:
  - `recording.rs:125-138` (`insert` overwrites) and `:146-152`.
  - Every use case decides on `self.bundle(..)` or `self.config` (the open-time read), then calls `plan_of`, which re-reads (`configfile.rs:121`) and so resets the base. Examples: `mcp.rs:82-97`, `items.rs:234-248`, `profiles.rs:241-268`.
  - `agents.rs:386-398` judges exists/missing on `self.config`; `update_config` re-reads the layer at `configfile.rs:46`.
  - `agents.rs:408-409` already records the lesson ("the layer is read inside the update, where it is held, so they are made there") for some checks only.
  - `recording.test.rs:415, 454` pin "based on the text read" but not which read.
- Missing concept: one snapshot per request. The catalog, config and plan should all derive from the same bytes, whose ids are the bases.
- Target: `Library::open` yields a snapshot (files plus ids); `plan_of` is a view of it, never a second `read_tree`.
- Deletes: about 60 lines (the `Reads` maps and the "read now if never read" fallbacks at `recording.rs:308-316, 430-438, 487-494`).
- Stored data: none. Risk: low to medium.
- Test: fake content that changes between first and second `read_tree`; `mcp_set` must yield a base equal to the first read's id, so the operation refuses as stale.

**S14-3. Preview is a mode threaded through everything; the daemon runs the use case twice and fakes an edit to learn the path. VERIFIED** (the daemon side was read at `daemon-api/src/library_writes.rs:466-503` only).
- Evidence:
  - `yes: bool` on every removal, answering `Removal<T>::{Preview, Done}` (`views.rs`; `items.rs:207-213`, `bundles.rs:243-283`, `skills.rs:159-165`, `profiles.rs:362-374`, `agents.rs:699-711`, `companions.rs:169-178`).
  - `daemon-api/src/library_writes.rs:482-487` re-runs the plan with `apply = true` on a preview "to name that path".
  - `AnsweredEditor::probing` appends `"\n"` so an edit preview "changes" (`served_writes.rs:100-104, 168-170`).
  - `swap_preview` re-runs `check_agent` and `agent_entry` only to validate (`agents.rs:451-489`).
  - Preview text and apply commands are built in the core: `"ctxloom bundle {} remove {reference} --yes"` (`items.rs:211`), `apply_command` with its own `shell_word` (`agents.rs:148-210`), `"ctxloom deps pull --materialize"` (`deps_wire/dependency.rs:139`), `"Would push ..."` (`deps_wire/bundle.rs:36-45`), and the Confirm sentences (`served_writes.rs:948-951, 1549`).
- Target: with S14-1, the plan is data. Preview means "return the plan with its etag and detail"; apply means "execute this plan". No `yes`, no second run, no probing editor. The Edit need is "the use case needs text T for file F" returned as a plan state. Apply-command strings are the CLI's.
- Deletes: about 250 production lines (the `Removal` plumbing, the probing, `swap_preview`'s duplicate checks, `apply_command`/`shell_word`, six `Preview::of` sites).
- Rulings: the owner's 2026-11-18 evening ruling (a swap is confirmed like a removal); 2026-11-19 (dependents named in the bundle-remove preview, "DRAFT text" at `bundles.rs:262-264`); AIP-154 etag.
- Stored data: none. Wire: `apply_command` fields become CLI-rendered (the proto fields can stay empty first).
- Test: `plan(delete_bundle)` called once on a counting fake returns both the detail and the etag.

**S14-4. A retried write fabricates its answer from the request, once per verb. VERIFIED.**
- Evidence: `Wrote.answer: Option<T>`, "none for the retry of a write already applied" (`served_writes.rs:28-30`). Every one of the 28 `respond`s has a `None` arm that rebuilds a thinner response:
  - `:303` guesses `"{at}/bundle.yaml"`;
  - `:1627-1634` rebuilds a move's destination "by the layout";
  - `:1172, 1235` assume `changed = true`;
  - `:728` assumes `defined = true`;
  - `:627` assumes `added`.
- `Wrote.source` exists for export alone (`:44-46`).
- Missing concept: the write's result is not part of the record. This is the same family as D7 (retry protocol copied six times).
- Target: the step's Done fact (or the intent) carries the serialized answer; a retry replays it; `Wrote<T>` loses its `Option`.
- Deletes: about 150 lines of `None` arms plus `Wrote.source`.
- Stored data: `StepApplied` or `ChangeIntended` gains an opaque answer payload (additive).
- Risk: low. Test: apply, then retry with the same request id; the responses are byte-equal.

**S14-5. Per-noun twins, and nine kind tables for one "item kind". VERIFIED.**
- Twins in `served_writes.rs`:
  - `create_fragment`/`create_command` (`:973-1041`, `:1044-1112`);
  - `update_fragment`/`update_command` (`:1127-1187`, `:1190-1250`);
  - `delete_fragment`/`delete_command` (`:1851-1918`);
  - seven `delete_*` modules that each restate the same envelope (path, applied, detail, apply_command, needs, etag, notices) (`:1763-2102`);
  - `enable`/`disable` already collapsed by `companion_state_write!` (`:643-705`).
- Twins elsewhere: `resources.rs:881-936` (four functions), `distill.rs:42-85`, `reads.rs:154-210`.
- Kind tables:
  - `names.rs:75 collection`, `:137 kind_dir`, `:341 noun_of`, `:367 noun_of_collection`, `:301 ITEMS_AND_BUNDLES`;
  - `resources.rs:427 item_kind` (the word is `mcp_server`), `:440 kind_word`;
  - `deps_wire/api.rs:20 item_kind` (the word is `mcp`; drift, 9-F7);
  - the application's `Kind::{word, tree_dir, placeholder}`, plus the literals `"fragment"`, `"prompt"`, `"mcp"` in `bundles.rs:177-207`.
- The proto has one response message per verb, each repeating the envelope.
- Target: one `ItemKind` value (directory, collection, noun, proto enum, placeholder) in the names crate; one `WriteResult` envelope; verbs generic over kind. The `served_writes!` table gains a kind column, or the macro pattern is extended.
- Deletes: about 420 in `served_writes.rs` (twins about 270, envelope repetition about 150), about 60 in `resources.rs`, about 22 in `distill.rs`, about 45 in `reads.rs`, about 90 of kind tables. About 640 production lines and about 600 test lines. With a shared proto envelope, `served_writes.rs` drops to about 1,100 lines.
- Rulings: D10, D12 (one table), OQ-B5.
- Stored data: none. Wire: breaking if the response messages are unified; none if only the Rust is made generic.
- Risk: low.
- Test: a table test over `ItemKind::ALL` asserting `kind_dir(collection(dir)) == dir` and one word per kind.

**S14-6. Five resource-name parsers; the correct inverse is bypassed and patched at call sites. VERIFIED** (extends D10 and 9-F2).
- The correct pair is `names::reference_target` / `reference_under` (`names.rs:208, 273`).
- Weak copies:
  - `served_writes.rs:252 reference_of`, used by `update_fragment`/`update_command` (`:1148, 1211`), while `item_removal` in the same file uses `reference_under` (`:1833`);
  - `distill.rs:12`, byte-identical;
  - `served_writes.rs:245 bundle_in`, a fourth copy that also drops `remotes/<r>/`. It feeds create fragment, command, skill and profile (`:965, 1036, 1355, 1368`), so `fragment create` under a remote bundle's parent targets the local bundle of that name;
  - `engine_word` (`:758`) and `deps_wire/refresh.rs:68` both `rsplit_once("/engines/")`; `names::remote_text` (`:458`).
- `reference_under` returns `demo#mcpServers/x` because it never applies `kind_dir`, so `served_writes.rs:1423` does `.replacen("#mcpServers/", "#mcp/", 1)`.
- "The parent is the first two segments" is written three times inside `names.rs` (`:156-159`, `:326-337`, `:449-454`), plus two in library-cli and one in daemon-api (grep only).
- `PROJECT_BUNDLE` is defined at `names.rs:21`, `resources.rs:28` and `library::write::profile`. `ctxloom+local:` appears as a literal in `names.rs:19` and `profiles.rs:104, 121, 209, 341`.
- Write-side splitters: `mcp.rs:45` and `skills.rs:70 split_reference`, `profiles.rs:129-141 require_mask_bundle`, and `item_target` (not read).
- Target: one `ResourceName` type (parent, bundle origin, optional kind and id) with `parse`, `Display` and `reference()`; requests are parsed once at the API boundary; use cases take the typed value.
- Deletes: about 120 lines. Stored data: none. Risk: low.
- Test: a round trip over every origin and kind, plus `update_fragment` of `…/remotes/origin/bundles/demo/fragments/x` must not resolve to local `demo`.

**S14-7. The observer is a second owner of library-tree rules, with process-local state. VERIFIED** (the aggregate side was not read; 9-F1, 9-F4, 9-F5, 9-F6 cited).
- `observe()` reads held state, scans, and records the listing with no guard between (`observe.rs:433-458`). `listed_as_held` (`:30-35`) decides "nothing changed" outside the aggregate, and still tests the git-era fields `head` and `tree`.
- `purge_due` (`:355-406`) is a hand-run mini write (command, filesystem purge, `RecordStepDone`) with no intent-resume. Its failure fails the read (`:468`).
- `Ticks`/`MAX_GAP` (`:240-268`) is an odds-lowering constant, a bandaid by the owner's rule and by its own doc ("a daemon (re)started on a clock already set forward is not protected").
- Three process-local memos:
  - `swept`, a std `Mutex` held across `sweep_staging` I/O (`:336-345`);
  - `scanned`;
  - `ticks`.
- Target:
  - Listing: an observation is a command carrying the listing plus the `last_cause` it was scanned against, and the aggregate decides, dropping a stale one.
  - Purge: due-ness is decided from recorded `trashed_at` against a recorded observation time, and executed by the same step executor as any write (S14-1).
  - Sweep: once at daemon start per known tree.
- Deletes: about 120 lines (`Ticks`, `purge_due`'s protocol, `sweep_once`, `listed_as_held`).
- Rulings: git-free (owner 2026-11-18, superseding G1, G2, L11); G12 and L12 (keep 7 days); review 5 and 6; S50.
- Stored data: `RecordTreeListed` becomes a command (same payload).
- Risk: medium. Test: the 9-F1 interleaving (scan, write, record the stale listing) leaves the record at the write's value.

**S14-8. Client-side writes with no intent (L5). VERIFIED** for callers by grep; the CLI bodies were not read.
- `profile_import` (`profiles.rs:316-357`), `skill_import` (`skills.rs:218-293`), `profile_export`, `skill_export` and `set_statusline` have no row in `served_writes!` (`served_writes.rs:56-83`). They are called from `library-cli/src/noun/profile.rs:245, 265` and `noun/skill.rs:161, 186`, and from `setup-application/src/manage.rs:262`.
- `RecordingUser` passes `write_file` through ("a single file … is not served", `recording.rs:505-507, 530-532`), so even under the recorder these would write for real.
- Target: four more rows. Imports become Create or Replace steps; exports use the `Outside` path that `bundle export` already has.
- Deletes: the in-process `Library` construction in library-cli for writes (outside this slice). Risk: low.
- Test: `skill import` through the daemon records `ChangeIntended`.

**S14-9. Claim, commit, give back is written four times; the "bare bundle" three times. VERIFIED.**
- Claim sites: `bundles.rs:134-148`, `items.rs:167-175`, `profiles.rs:168-180`, `bundles.rs:423-436`.
- Bare-bundle sites (`Plan::of(Files::new()) + bundle.yaml`): `items.rs:145-148`, `profiles.rs:158-163`, `bundles.rs:137-138`.
- `Library::write_side` (`configs.rs:18`) duplicates `Project::write_ports` (`configfile.rs:18`); the same block is inlined at `recording.rs:545-548, 597-600`.
- `import_bundle::source` (`served_writes.rs:1703-1712`) duplicates `below_cwd` (`:1576`).
- `count` is defined at `resources.rs:784` and `deps_wire/api.rs:50`, and again as a closure at `served_writes.rs:1735`.
- `mapped` is defined at `reads.rs:55` and `deps.rs:39`. The notice wrappers `reads::{said, reported, notice_of}` and `deps_wire::api::{notice_of, report_of}` are five one-line re-exports of `run_control::client`.
- `default_agent` is defined at `reads.rs:285` and `served_writes.rs:794`.
- Target: with S14-1, "create bundle" is a step kind and the claim/undo dance disappears. Deletes: about 90 lines.

**S14-10. Statuses travel as words and are re-parsed at the wire. VERIFIED.**
- `status: "created" | "deleted" | "removed" | "updated" | "no_changes" | "unchanged"` strings in `views.rs`, matched in `served_writes.rs:1169, 1232, 1481` and `distill.rs:24-36`.
- Deps statuses are matched by word in `deps_wire/dependency.rs:95-104, 177-197, 288-296` and `deps_wire/bundle.rs:15-22`; the auth state in `resources.rs:297-302`; `file.mode == "0755"` at `resources.rs:831`.
- These are Go-JSON-compat shapes ("field for field", `views.rs` header) living in the application layer.
- Target: enums in the application; words only at the CLI. Deletes: about 60 lines. This closes a class of typo bug (17-F1 is of this family).

**S14-11. library-api renders presentation text (L7, 9-F7). VERIFIED.**
- `deps_wire/refresh.rs:31-55` calls `presentation::Catalog` and `cli_support::FixOf` and ships `reason` and `fix` strings (`Cargo.toml` deps `presentation`, `cli-support`).
- Confirm sentences and apply commands are built in the core (see S14-3).
- `deps_wire.rs:5-6` cites the owner's 2026-11-27 ruling "a backend crate, naming no frontend" while linking two frontend crates.
- Target: `RefusedKind` carries a `Notice` (code and args), as `PullResult.error` already does; drop both dependencies.
- Wire: `RefusedKind.reason` and `fix` are replaced by a notice. Deletes: about 40 lines.

**S14-12. Engine knowledge in the write module (L6, 8b-F7). VERIFIED.**
- `engines.rs:25-38`: a claude-code approaches table, with a header that says "until then" (S9).
- `ROOTS` and `SURFACE_KINDS` (`engines.rs:12-16`); `"claude-code"` as init's default (`configs.rs:65-69`).
- `check_surfaces` is a no-op for any other engine (`agents.rs:329`).
- Target: the engine declaration answers approaches. Deletes: about 30 lines.

##### 3. Dead code and one-caller list
- `library-application/src/package.rs:215, 534 set_premised`: no caller (confirms 8b-F10); `:207 set_output_dir`: no caller found by grep.
- `observe.rs:195 Observed.notices`, `:203 Trees.notices`, `:481 observe_read`'s return value: always empty since the git-free ruling (`:471` is the only constructor); callers still thread them.
- `observe.rs:208 ReadError`: a one-variant enum.
- `companions.rs:330-333 CompanionRemoved.removed`: always `true`; `served_writes.rs:2079-2081` branches on it.
- `views.rs ItemEdited.distilled`: always `false` (`items.rs:262`), so `served_writes.rs:1115 distilled_of` always answers `Unspecified`.
- `mcp.rs:21 mcp_set`: a wrapper over `mcp_update(.., true)`; grep finds only tests calling it.
- `editor.rs:69 editor_from_env`: a pure alias of `from_env`.
- `agents.rs:428 written.ok_or(NotWired)`: an unreachable error arm that reuses an unrelated code.
- `writes.rs:576-583`: `Shape::Purge | Sequence` alone yields an empty `RunSequence`; documented as never happening.
- `writes.rs:881 trait WireAny`: one blanket impl, used in two functions, beside `step_book`, which inlines the same call. Three `CommandBook` builders (`command_book`, `purge_book`, `step_book`) are reprise g3/g11.
- `recording.rs:69-83 PlannedGuard`: a Deref wrapper for one field.
- `ReplaceFile.foreign` and `RunSequence.foreign` are always false or empty here (`writes.rs:496, 527, 577`); their users are outside the slice.

##### 4. Stale docs and comments
- `served_writes.rs:224-227`: `bundle_in`'s doc line is fused onto `placeholder`; `bundle_in` (`:245`) has none.
- `served_writes.rs:1569-1575`: `import_bundle`'s module doc sits on `below_cwd`; the module (`:1697`) is undocumented.
- `served_writes.rs:2057-2059`: says "a companion nobody registered is removed as nothing (applied false)"; the code refuses `CompanionNotRegistered` (`companions.rs:166-171, 181-183`).
- `writes.rs:893-894`: says "the home step's `RecordHomeRepositoryMade` rides it too"; the home is never made a repository (`observe.rs:478-480`). The event survives only as a fold arm.
- `resources.rs:1-8`: says "what the CLI prints for a read still answered in process … Moved here from library-cli"; `names.rs:5-6` says "(until each noun is served, U2) the CLI's alike".
- `lib.rs:1-7` and `Cargo.toml` description: "observes its tree through git first … refuses a tree outside git"; the code is git-free. `daemon-api/src/library_writes.rs:4-5` has the same stale line.
- `write/mod.rs:1-14` and every file header cite Go's `operations.*` as the spec, and "hands them to the ports"; under the daemon nothing is handed to those ports.
- `engines.rs:1-7`: "arrives with the engines (S9); until then".
- `observe.rs:8-13`: "no lock is held across the recording"; true for the recording, but `sweep_once` holds one across I/O.
- `agents.rs:1-5`: says an agent lives under "the project's `config.yaml`"; `--home` writes the home layer (`agents.rs:123-129`).

##### 5. Rulings cited
- Rulings 110, 111: built-in bundles are read-only; a project bundle overrides. `configfile.rs:96`, `error.rs:50`.
- Rulings 133-139 (and 138): engine permissions are the engine's own document, never checked. `engines.rs:3`, `agents.rs:248`, `resources.rs:132`.
- Ruling 57: model and effort live in `engine.<e>` blocks. `agents.rs:92, 539`. Ruling 68: the default-engine block notice. `agents.rs:558`.
- Ruling 46 and the owner's 2026-11-13 / 2026-11-14 rulings: `session_home` is `session|host`; `host` only from the home layer. `requests.rs:48-49`, `agents.rs:284-286`, `error.rs:115-119`.
- Ruling 152: a refused write declines. `error.rs:187`.
- Owner 2026-11-12: exec bits come from skill metadata, never file modes. `configfile.rs:122`, `bundles.rs:410`.
- Owner T27 (MCP and skill metadata are one file inside the bundle); T29/T30 (an edit writes the `.md` alone; one key per call); T28 (retryable sequence).
- Owner 2026-11-17: premise index text is rendered at presentation (`premise.rs:2-4`); short references (`names.rs:148`); settled axes in the dry run (`resources.rs:587`).
- Owner 2026-11-18: git-free library (`lib.rs:6`, `observe.rs:3`, `notice.rs:3`); the daemon owns distill as a run (`distill.rs:2`); several mask paths are one step (`served_writes.rs:318`); companion enable/disable (`:640`); swap confirm (`:935`); content id is SHA-256 (via `writes.rs:468`).
- Owner 2026-11-19: dependents named in the bundle-remove preview. `bundles.rs:262`.
- Owner 2026-11-27: `deps_wire` is "a backend crate, naming no frontend". `deps_wire.rs:6`.
- OD-9/OD-10 (companion state word; registered by name alone); OD-40/B1/B4; OQ-4..18; D2 EXCEPTION, D3, D4, D10, D12; G12/L12; L2, L4, L7, L13; S50; E1, E2, E5; AIP-122/134/136/154/155.

##### 6. Coverage ledger
Read in full, production.

`library-application/src/write/`:

| File | Lines | Note |
|---|---|---|
| `mod.rs` | 65 | |
| `requests.rs` | 56 | |
| `engines.rs` | 42 | |
| `editor.rs` | 75 | |
| `plan.rs` | 128 | |
| `config_set.rs` | 123 | |
| `configfile.rs` | 149 | |
| `configs.rs` | 162 | |
| `error.rs` | 196 | |
| `recording.rs` | 611 | |
| `mcp.rs` | 142 | |
| `companions.rs` | 224 | |
| `items.rs` | 288 | |
| `skills.rs` | 297 | |
| `profiles.rs` | 387 | |
| `bundles.rs` | 491 | |
| `agents.rs` | 732 | |
| `views.rs` | 400 | every code line; doc comments filtered out |

That is 18 production files (the "20" in the brief counts differently; `ls` shows 18 non-test `.rs`).

`library-api/src/`:

| File | Lines |
|---|---|
| `lib.rs` | 40 |
| `deps_wire.rs` | 12 |
| `deps_wire/api.rs` | 44 |
| `deps_wire/remote.rs` | 103 |
| `deps_wire/bundle.rs` | 104 |
| `deps_wire/refresh.rs` | 123 |
| `deps_wire/dependency.rs` | 331 |
| `premise.rs` | 52 |
| `notice.rs` | 60 |
| `distill.rs` | 89 |
| `name_refused.rs` | 95 |
| `deps.rs` | 155 |
| `names.rs` | 466 |
| `reads.rs` | 469 |
| `observe.rs` | 597 |
| `writes.rs` | 921 |
| `resources.rs` | 1028 |
| `served_writes.rs` | 2106 |

Also read: `library-api/Cargo.toml`.

Skimmed or not read:
- Tests: only the test names of `recording.test.rs` and `observe.test.rs`; no other test file was opened.
- `daemon-api/src/library_writes.rs`: lines 1-58 and 466-506, plus a function outline.
- `library-tree/src/key.rs`: lines 25-70.
- Not read: `read-model/library/src/write/*`, the library-tree aggregate and state, library-cli callers (grep only), `package.rs` (grep only), `item_target`, `Project::bundle` and `Library::run`.
- The reprise JSON and the concurrency-limits inventory were not queried: the inventory grep returned no rows for these crates, and the reprise groups are taken from the review's table.


---

**S02 report: engines and the runs domain**

#### 1. Concept map

- **Engine adapter** is four things in one crate: surface planner (files at rest), home preparer, hook codec, and process driver. The driver exists three times per engine: `drive_interactive`, `drive_turn` (turn-as-command), `ChildEngine` (streaming).
- **Conversation** is a per-engine queue state machine (idle/busy, held deque, taken set, interrupt-once) with the wire encoding fused in.
- **Child host** is pipes, three threads, stderr keep, exit watch and end-with-grace, copied per engine.
- **AgentFeed/Recorded** is the rule-6 token and one trait covering three unrelated media (child conversation, messaging socket, hook context).
- **Run aggregate** (stream = UUIDv5(session, incarnation)) owns enqueue + launch spec, the turn gate (`turns`, `joined`, interrupt), stop, lease, and end.
- The run stream also carries facts that are not the run's: `DistillWritten`, `TitleWritten`, `RunNoticed`, `HolderNotified`, `LaunchPrepared`, and the model-claim pair.
- **Lease** is facts on the run plus a scheduler policy; the holder is a free string (`daemon:<pid>`, `frontend:<pid>`).

#### 2. Cruft items

**S02-1. One child host, one delivery machine, two codecs** — VERIFIED (both `child.rs` and `conversation.rs` read end to end). Extends D8/14-F4.

- Evidence, verbatim copies: claude `child.rs:41-49, 231-233, 296-350, 391-435` equals opencode `child.rs:76-84, 241-243, 568-622, 664-708` (constants, `lock`, `watch`, `keep_stderr`, `detail_of`, `no_exit`, end loop, `run_error*`). The exit epilogue is also copied (claude `:271-285`, opencode `:284-294`), as is `send`/`taken` (`conversation.rs:115-130` and `:190-205`), `queue`, `hold_*`, `open`, the undelivered drain, and the `TurnRequest`-from-`ChildSpec` block (`child.rs:106-120` and `:168-181`).
- 14-F1 (stdin write under the lock) exists only because claude's host writes inline, while opencode's posts to an inbox.
- **Engine-neutral core (could be one host):**
  - Process: pipes, the stdout line reader, stderr keeping, exit watch with drain-kill, end-with-grace, Drop closing input, the observation channel, an ordered outbox so nothing blocks under the lock.
  - Delivery machine: Idle / Setup / Clear / Turn{ids, stopping}, held deque with "first" placement, `taken` dedupe, interrupt-once, `closed`, undelivered, the exit epilogue. It should also own `TurnStarted` emission.
  - Launch inputs: env filtering by allowlist + credential policy + home relocation, `program()`, `user_base`, argv assembly from the spec.
- **Pure per-engine codec:**
  - Claude: `user_message`/`user_text`/the control_request JSON out; `read()` line classification in (init, isReplay echo, control_response, conversation_reset, result → answered ids via `user_message_uuids`, outcome and class).
  - Opencode: `Act` → ACP call and `Heard` ← reply (`child.rs:437-542`), `Stop` → outcome, reply-chunk accumulation, the permission answer. It is already shaped as a codec; the ACP crate's transport pump stays engine-side as the wire.
  - Capability data: deliveries offered, join style (same-turn priority versus second prompt), clear form, whether an opening handshake exists.

| Rule | claude (`conversation.rs`) | opencode (`conversation.rs`) |
|---|---|---|
| Initial state | Idle; first message written before `init` | `Busy::Setup`; everything held until the session (and model) is ready |
| Wake, busy | Held last | Held last |
| Steer, turn in flight | Written at once `priority:next`; id pushed into the turn's ids (`:145-157`) | New `session/prompt` with its own key and own `Prompting` (`:232`) |
| Steer after interrupt asked | Still written into the turn being cut; becomes `carried`; claude self-starts a turn on it ahead of the held interrupt message | Held first, answers `Interrupting` (`:226-231`) |
| Steer during clear/setup | Held first (`:159-162`) | Held first |
| Interrupt during clear/setup | Plain `queue` → held last (`:168`) | Held first (`:236-239`) |
| Urgent | `priority:now`, written at once | Refused `DeliveryUnsupported` |
| "First" flag | Only interrupts and steer/urgent-behind-clear | Every non-wake |
| TurnStarted | At the echo, inside the pure machine; once per turn, joined ids absent | At request send, in `child.rs:483` (process layer); once per prompt, joins included |
| TurnEnded | One per turn, ids = those the result names; rest carried to a self-started turn (`:243-248`, `:438-450`) | One per prompt |
| InterruptAnswered | From `control_response`, any time | Synthesised from the first reply after cancel (`:411-416`) |
| Cut | `aborted_*`, or error-during-execution while interrupting | `stopReason == cancelled` |
| Failure class | `class_of` (429/401/403) | Always `EngineError`; `stream.rs:114-127` classes are unreachable for a child |
| Clear | `/clear` line; `Cleared{None}` unless `conversation_reset` seen; an error result still reads Cleared | `session/new` + `set_model`; `Cleared{Some}`; failure closes the child (`:386-390`) |
| `end()` after close | `Closed` | `Closed`, never reaps after `fail()` (14-F6) |
| Drop | `stdin=None` in `child.rs`; machine not told | `release()` in the machine |
| `exited()` | One Cut with all ids; `held` and `carried` dropped unsaid | One Cut per prompt; `held` dropped unsaid (14-F2) |

- Target: `ChildHost<C: Codec>` in one crate; the machine emits abstract `Out` (Start/Join/Stop/Clear/CloseInput) and consumes abstract `In`. The table's differing rows become codec capability data or deliberate, named exceptions.
- Deletes: about 350 production lines (about 170 verbatim plus the two machines merged), and about half of the 1,506 conversation-test lines, which test the same delivery rules twice.
- Rulings: D12, D15, D20 ("same delivery, same outcome on every engine", which the table shows is false today), D23, owner rulings 51/58, 2026-12-02 (child deny lists).
- Stored data: none. Risk: opencode's ordering guarantees through the ACP crate.
- Test: one table-driven suite over a scripted fake codec asserting (delivery × state) → (Queued, Out, held order), run against both real codecs with recorded transcripts.

**S02-2. The turn-as-command model survives as the one-shot path** — VERIFIED in slice; the caller `run-launcher/src/launch.rs:371-377` and `launcher.rs:504` was read only at those sites.

- What remains: `Engine::drive_turn` + `finish_turn` (claude `drive.rs:335-359, 379-381`; opencode `drive.rs:237-249, 277-279`), both `stream.rs` (99 + 147 lines), `RunnerLauncher::launch` with `Limits` (`host-launcher/src/lib.rs:212-238`), `TurnCommand.stdin`.
- It causes two parsers of claude's `result` (`stream.rs:17-77` versus `conversation.rs:375-432`) and two of opencode's end-of-turn (run-JSON `stream.rs` versus ACP `Stop`).
- `ChildSpec` and `TurnRequest` are the same struct twice. `approval_prompt` is a flag meaning "the other mode".
- Nothing passes `--resume` per turn any more: the streaming child passes it once at restart, and a one-shot only if the request carries one.
- Target: a one-shot is a streaming child fed one message and ended at its first `TurnEnded`. One `Launch` kind for piped engines plus the terminal.
- Deletes: about 330 production lines (both `stream.rs`, `drive_turn`/`finish_turn`, host `launch`), plus `stream.test.rs` ×2 (336) and much of `drive.test.rs`.
- Rulings: ruling 51 (hooks hear the turn), ruling 114 (Stop ends a turn's tree), T10.
- Stored data: none. Risk: the deadline and output-bound semantics of run-within must be re-expressed as end-with-grace.
- Test: a one-shot through `ChildHost` with a fake codec yields the same `TurnOutcome` and one `RunEnded`.

**S02-3. Turn identity is guessed at three layers** — VERIFIED in slice. Missing concept behind D2/14-F3.

- Evidence:
  - `aggregate.rs:83-88` `resolved_turn` searches `message_ids` only; `state.rs:188-199` `free_the_gate` searches `message_ids` and `joined` (the review's `state.rs:260-271` is stale; the file is 199 lines).
  - With non-empty ids and no match, `resolved_turn` falls back to the named turn while `free_the_gate` frees nothing.
  - The recorder always names turn 0 (`daemon-application/src/recorder.rs:76-103`).
  - The lease-lapse path fails open turns with `open.message_ids` only (`aggregate.rs:997-1004`), so joined steers get no end.
  - The two engines report a join differently (table above). On opencode the first of two replies frees the gate and the second records an end for turn 0.
- Target: a turn has one key (the queued page's first message id). Engines report `TurnEnded{key, answered_ids}`. One `fn open_turn(&RunState, ids)` is used by decide and by fold.
- Deletes: about 40 lines and the heuristics.
- Stored data: `TurnStartedRecorded`, `TurnCompletedRecorded`, `TurnFailedRecorded`, `TurnInterrupted` gain meaning for `turn` (an upcaster is not needed if the field stays).
- Test: queue m1, join s1, cut naming s1 after `InterruptRequested` → `TurnInterrupted` on m1's turn, gate free.

**S02-4. Facts on the run stream that belong elsewhere or are dead** — VERIFIED in the aggregate; "no producer" is by grep over `crates/`.

- Dead: `RecordSummaryReported`, `RecordFinalReported`, their two events, and `RunState.summaries`/`final_reported`. The only constructor is `ModelFact::samples` (`runs-application/src/facts.rs:343-349`).
- Dead: `RecordRunnerAttached`/`RunnerAttachedRecorded`. It is written by the one-shot launcher with constants (`run-launcher/src/launcher.rs:840`); `runner_attached` is read by nobody.
- Dead: `EndCause::{Stopped, IdleReaped, Drained, DrainInterrupted}`. No handler emits them; `daemon-board/src/lib.rs:761-765` matches three that cannot occur.
- Dead: `EnqueueRun.session_runtime` ("Read by nobody yet"). Ignored inputs: `RecordLaunchFailed.deterministic`, `RecordRunExited.signal`.
- Wrong stream:
  - `TitleWritten` is a session fact; its gate `OneShotHanded` is already on the session stream.
  - `DistillWritten` is a distill request's outcome.
  - `RunNoticed`, `HolderNotified`/`NotifyHolder` and `LaunchPrepared` are frontend/daemon coordination. Each has a one-off `bool`/`Option` in `RunState` (`told`, `noticed`, `launch_prepared`, `distill_written`, `title_written`, `answer`).
- Duplicate ends: `RecordRunnerLost` and `RecordLaunchOrphaned` differ only in a cause the aggregate already derives from `runner_started` (`aggregate.rs:980-983`).
- End paths disagree. Only the alarm path fails open turns (`:995-1004`). Only `run_exited` releases the lease (`:820-830`). `launch_failed`, `runner_lost` and `launch_orphaned` do neither.
- Target: one `RecordRunAbandoned`, and one `end()` that always closes open turns and implies the lease is gone. Purpose outcomes go on the purpose's own stream.
- Deletes: about 180 production lines in the domain, plus proto and facts.rs variants.
- Rulings: 2026-11-04 item 16 (claims are advisory), 93/95/100 (sweeps, superseded by P5 leases), 2026-11-27 P5.
- Stored data: removing event types needs upcasters or tombstones for stores that hold them. Risk: medium.
- Test: every end cause leaves `turns` empty and the lease none.

**S02-5. Pre-launch checks are not an aggregate decision** — VERIFIED.

- `launchable` (`aggregate.rs:210-252`) reads no state. `pre_launch_refusal` (`:259-270`) runs it outside the aggregate "before anything is recorded".
- `EnqueueRun` carries seven evidence fields the caller computes (L4), among them `drivable_engines` and `CredentialEvidence`, which duplicates each engine's `credentials()` (D5b).
- The refusal exists three times: the `RunRejection` enum, proto messages, and the `LaunchRefusals` list-of-lists. Hand converters run both ways (`aggregate.rs:297-382`, `refusal.rs:49-153`). `LaunchFinding` equals `FatalFinding`. `Flat`/`args_of` (`rejection.rs:60-120`) re-inflate diagnostics.
- Target: the launch planner validates once and returns typed refusals. The aggregate's enqueue refuses only `AlreadyEnqueued`/`NotItsStream`.
- Deletes: about 300 production lines here.
- Rulings: 73, 73a-h, 53, 134, 142, 2026-11-21.
- Stored data: none (evidence is never journaled). Risk: these rulings pin "judged by decide".

**S02-6. Lease rules rest on a string prefix** — VERIFIED in slice. Extends 13-F1/13-F2.

- `aggregate.rs:977-979` exempts holders starting with `daemon:`. The holder is built by `format!` at `ctxloom-daemon/src/serve.rs:1658` and `ctxloom-compose/src/oneshot.rs:221`, never from `DAEMON_HOLDERS`. `frontend:<pid>` is at `frontend.rs:208`.
- Rules as coded:
  - take: any non-empty holder on a live run; last take wins; no check against the current holder.
  - renew/release: only by the equal holder string.
  - grace: any lease.
  - alarm: ends the run unless the prefix matches.
- So a daemon-held lease is only bookkeeping: nothing in the aggregate can end the run.
- Target: `LeaseHolder { Daemon{start_id}, Frontend{pid} }` as data. A daemon-held run is ended by "daemon start id changed" (one fact per start), not by an exemption. "Which runs are mine" is keyed by what is hosted.
- Stored data: `LeaseTaken.holder` changes shape (upcast from the string).
- Test: two daemon start ids; the second's start ends the first's daemon-held runs and no alarm does.

**S02-7. Fold and snapshot boilerplate** — VERIFIED. 24 identical `#[applies]` bodies (`aggregate.rs:619-627, 661-700, 1010-1208`, about 216 lines) delegate to `state::apply`. `anchor_of`/`state_of` (`:398-486`, 90 lines) copy `RunState` to and from its generated twin field by field. `turns.rs` is a production module holding only a test path. Target: a macro arm "applies all via `apply`" and the generated type as the state. Deletes about 300 lines. Stored data: none.

**S02-8. Engine launch plumbing duplicated; engine knowledge leaks** — VERIFIED in slice. Extends L6/14-F5/14-F9.

- Four env allowlists share about 31 names (claude `drive.rs:105-189`, opencode `drive.rs:71-154`).
- Claude's lists hard-include `CLAUDE_CODE_OAUTH_TOKEN`/`ANTHROPIC_API_KEY`, so `passes` (`:769-772`) lets them through when `auth: none|login` clears `policy.child_env`. INFERRED as a leak: I did not read run-launcher's later env application.
- Other duplicates: `user_base` twice (g62); `compact` twice plus `Json::compact()` (g55); `program()` twice; two command-file renderers with different `safe` rules (`commands.rs:9-16, 59-65` versus `carried.rs:15-44`); `mcp_entry` versus `with_servers`.
- The hosted-versus-terminal MCP server args are chosen in claude only (`drive.rs:553-556`); opencode always posts the wake (`carried.rs:59`).
- `transcripts_of` and `launcher_environment` are exported for the daemon to apply to every engine (`ctxloom-daemon/src/lib.rs:156`, `launch_plans.rs:109`).
- Hook vocabulary:
  - Claude: `codec.rs:19-47` and `hooks.rs:14-47` are inverse tables. `HOME_EVENTS`/`CHILD_EVENTS`/`PER_PROCESS` overlap. Context-carrying events are listed in `codec.rs:51-58` and again in `drive.rs:227-229`.
  - Opencode: `lib.rs:53-67` lists 13 unified names against claude's 25, so `hook_losses` under-reports.
  - Tool classes: `matcher_of` versus `tools_of`.
- Target: one unified-event enum in surface-ports; each engine supplies one bidirectional table and one base-env const.
- Deletes: about 250 lines.

**S02-9. `AgentFeed` is three ports; the `Gate` is never checked** — VERIFIED (`Recorded::gate()` has no caller in `crates/`). `feed.rs:124-169` has five methods with default refusals. Implementers take disjoint subsets: Control (send/clear), `MessagingWake` (post_wake), `Claude` (context). A `WakeIssued` token is accepted by `send`. Target: `Recorded<G>` with one small trait per medium. Deletes `NoFeed` and the defaults. Rulings: rule 6, D25, 2026-12-04/05. Stored data: none.

#### 3. Dead code and one-caller list

- `crates/core/domain/runs/src/turns.rs:1-8`: empty module.
- `crates/adapters/driven/engine-claude/src/drive.rs:219` `COPY_IN_ALLOWLIST`: empty constant, still plumbed.
- `drive.rs:137-141` (and opencode `:103-107`) `ENDPOINT`/`BEARER`/`TLS_CERT` variables: "no host run sets", kept for M10b.
- `crates/adapters/driven/engine-opencode/src/drive.rs:114` `INTERACTIVE_ENV_ALLOWLIST`: equals `ENV_ALLOWLIST` plus three names.
- `crates/core/feed/agent-feed-port/src/lib.rs:95` `Recorded::gate`: no caller.
- `crates/adapters/driven/engine-mock/src/lib.rs:301` `Hooks` alias: for other crates' tests.
- `crates/adapters/driven/engine-claude/src/child.rs:139`: `if request.approval_prompt` is always true.
- Opencode `conversation.rs` reply accumulation: the recorder discards a child's answer (`recorder.rs:88`); only a Cut's output uses it.
- The dead runs facts and variants are under S02-4.

#### 4. Stale docs/comments

- `engine-claude/src/lib.rs:1-4` and `drive.rs:1-12`: say a child runs turn-as-command, a later turn is a new command with `--resume`, "nothing runs between turns". Children stream; only one-shots use `drive_turn`.
- `engine-claude/src/hooks.rs:120-122, 147-150, 202-203`: "`claude -p` fires them every turn". A streaming child fires them once per process.
- `engine-opencode/src/drive.rs:3`: "a child's turn is one `opencode run`". A child is `opencode acp`.
- `engine-opencode/Cargo.toml` and `host-launcher/Cargo.toml` descriptions omit the ACP child and piped/terminal launches.
- `engine-opencode/src/carried.rs:46-53`: `with_servers`' doc sits on `with_ctxloom`.
- `engine-test-support/src/spawning.test.rs:2`: "engine-opencode includes this same file". It depends on the crate.
- `run-ports/src/child.rs:4, 106-107`: "a process per turn"; "an interrupted one is `FailureClass::Interrupted`". It is `TurnOutcome::Cut`.
- `runs/src/lib.rs:6-7`: "carries ... its lock". The lock field is reserved.
- `runs/src/lease.rs:2`: "its launcher, then its runner". Holders are `daemon:`/`frontend:`.
- `runs/src/turns.rs:2`: a steer "may be queued". It joins.
- `runs.proto` `RecordRunnerLost`/`RecordLaunchOrphaned`/`TURN_FAILURE_CLASS_RUNNER_LOST`/`END_CAUSE_LAUNCH_ORPHANED`: lock-probing sweeps, superseded by leases.
- `docs/architecture.md` section 2: "`Recorded::gate()` says which" implies a check that does not exist.
- No file under `docs/*.md` describes the superseded turn model as current; `docs/decisions/daemon-night-20261110.md:35` records the hook-set question as "not changed".

#### 5. Rulings cited

- 51 / 58 / 26: a child's words are its hooks'/plugin's; streams give the outcome only. Cited in both `conversation.rs`, `drive.rs`, `hooks.rs`.
- 112: HOME is the session home. `drive.rs:15, 819`.
- 113: seeded `.claude.json`.
- 135 / 137 / 145 / 166 / 169: permissions verbatim; hooks file apart from `settings.json`; user settings as base. `drive.rs:30-46, 428-452`; opencode `home.rs:112-158`.
- 163: callback program name. All three engines.
- 167: opencode model seed.
- 168: advice is never a refusal.
- 2026-11-12: everything rides the launch.
- 2026-11-18: messaging-socket wake.
- 2026-11-30 / 2026-11-15: `session_end` is a log record only.
- 2026-12-02: `CHILD_DENIED`. Both `child.rs`.
- OD-4, OD-6, OD-38, Q12, 78b: our tools allowed; server shadowing; no-context; MCP timeout.
- D12 / D15 / D17 / D20 / D21 / D23 / D24: child port, deliveries, ACP, listener password.
- T10 / T21: one launch; nothing re-planned.
- Rule 6, D25, 2026-12-04/05: the feed token.
- 2026-11-04 item 16: facts are total; claims advisory.
- s4-Q3: no credential on a run.
- 73, 73a-h / 53 / 134 / 142 / 2026-11-21: pre-launch evidence and findings.
- P5 2026-11-27: leases, `NotifyHolder`.
- 2026-11-25 P3: launch spec on `RunEnqueued`.
- 93 / 95 / 100: lost/orphaned.
- 114: Stop ends a turn (host-launcher).
- OD-53: `Record*` naming.
- S-b: the turn gate.
- 69 / 79 / 80 / 82: opencode login and Windows.

#### 6. Coverage ledger

Read in full:

- **engine-claude:** `lib.rs` 264, `child.rs` 439, `conversation.rs` 477, `drive.rs` 857, `stream.rs` 99, `codec.rs` 482, `hooks.rs` 314, `advice.rs` 74, `commands.rs` 76, `messaging.rs` 86, `skills.rs` 78.
- **engine-opencode:** `lib.rs` 185, `child.rs` 712, `conversation.rs` 544, `drive.rs` 388, `stream.rs` 147, `codec.rs` 357, `home.rs` 190, `authored.rs` 118, `carried.rs` 116, `advice.rs` 66.
- **engine-mock:** `lib.rs` 305, `codec.rs` 78.
- **host-launcher:** `lib.rs` 275, `find.rs` 82.
- **engine-test-support:** `lib.rs` 9, `spawning.test.rs` 120.
- **agent-feed-port:** `lib.rs` 120, `feed.rs` 178.
- **runs:** `aggregate.rs` 1213, `state.rs` 199, `lease.rs` 163, `lib.rs` 61, `refusal.rs` 157, `rejection.rs` 293, `turns.rs` 8, `build.rs` 11.

Not read or only partly read:

- `engine-opencode/src/plugin.js` (306 lines of JS).
- Test files: only names grepped in `drive.test.rs`.
- `proto/ctxloom/runs/v1/runs.proto`: lines 74-240 and 464-800 read; the rest by outline only.
- Outside the slice, read at the cited sites only: `run-launcher/src/launch.rs:340-410`, `daemon-application/src/recorder.rs:55-125`, `run-ports/src/child.rs:1-135`, `run-ports/src/settings.rs:60-180`, `runs-application/src/facts.rs`.
- The concurrency-limits inventory has no entry naming these crates. The slice's sleeps and timers are `POLL` 10 ms and `DRAIN_GRACE` 2 s (both `child.rs`) and `WRITE_TIMEOUT` 5 s (`messaging.rs:28`).


---

#### S12 report: library "read model", content half

##### 1. Concept map
- **Reference**: names a bundle (class git/file/local/companion), an optional version, an optional `#kind/name` selector. It is carried as `String` everywhere and re-split at each use.
- **Bundle**: envelope plus items (fragment, command/"prompt", mcp, skill, hook, profile). Two carriers: a tree of files (`tree.rs`) and one inline document (`document.rs`); `loadout.rs` wraps the document carrier.
- **Profile**: a selection (bundles, tags, fragments, variables, hooks, masks), folded with its parents into `ResolvedProfile`.
- **Finding**: something a read noticed and went on from.
- **File-text planners** (`write/*`): pure text-to-text functions for each tree file, the config section merge, and the zip policy for skill packages.
- **Small leaves**: mustache substitution, premise index wording, distill state, token estimate, sha256.
- No events, streams or folds: nothing here is a read model (L2).

##### 2. Cruft items, ranked

**S12-1. A reference is a string, re-parsed by hand wherever it is used; three grammars and two fetch-address parsers. VERIFIED in slice; INFERRED for `deps` lock-key consequences (catalog matching of installed remotes not read).**
- Evidence, hand splits at `#`:
  - `crates/core/read-model/library/src/refs.rs:103, 552, 614, 626, 641`
  - `crates/core/read-model/library/src/profile.rs:458, 588`
  - `crates/core/read-model/library/src/compose.rs:286`
- Canonicalised again on every dedupe: `profile.rs:536-543`.
- `refs.rs:613 item_selector` is the weak twin of `Parts::parse`'s fragment, which is the root of 6b-F1.
- Legacy spellings, each parsed in more than one place:
  - `ctxloom:local@bundles/<n>`: `refs.rs:594` and `crates/core/read-model/library/src/catalog.rs:503`.
  - `:fragments/`, `:commands/`, `:mcp`: `compose.rs:286-290`.
  - Fetch address as a bundle reference (`https://h/r@bundles/x`): `refs.rs:518-577`, and again in `crates/core/read-model/deps/src/reference.rs:74-101` (reprise g884).
- The two fetch-address parsers already differ: `refs.rs:539` strips `.git`, `deps/src/reference.rs:71-73` keeps it "as written". So one profile entry can get a lock key (`RemoteRef.identity`) with `.git` and a catalog or dedupe key without it.
- Third grammar: AIP resource names. `crates/core/application/library-api/src/names.rs` (466 lines) maps them to and from references by string surgery. `parent_of` exists three times and `reference_of` three times (D10, 9-F2).
- `ItemKind` has four vocabularies for one kind: label `prompt`, directory `prompts`, selector `commands|prompts` (`refs.rs:717`), model type `Command`.
- Target: one `Reference { source, version, selector: Option<(ItemKind, Id)> }`, parsed once at the decode boundary (profile YAML, CLI argument, resource name) and carried typed. One canonical spelling. The resource name is a second `Display`/`FromStr` of the same value, in the same crate. One word for command.
- Deletes, about 320 production lines:
  - `canonical_spelling`, `bundle_ref_and_version`'s alias arms, `split_fragment_version`, `item_selector`, `is_fetch_address` as a reference form (about 110 in `refs.rs`).
  - `catalog.rs local_name`'s alias arm and `compose.rs`'s alias scan (about 15).
  - `deps/reference.rs fetch_address` (about 30).
  - `append_unique_refs` (about 10).
  - `reference_of` x3 and `parent_of` x2, plus much of `names.rs` (about 150).
- Rulings: refs.rs cites only Go parity (`remote.CanonicalSpelling` and others); OQ-4/5/6/16 and OD-40 are in `names.rs`.
- Stored data: profiles on disk using fetch-address, `:fragments/` or `ctxloom:local@` spellings need a one-time rewrite. Lock keys for `.git` URLs may change.
- Risk: medium (user-authored files).
- Test: a table of every accepted spelling asserting `Reference::parse(s)?.to_string()` is canonical and `parse(render(x)) == x`, plus `resource_name(parse(r)) == parse_resource(name)`. A profile test that `bundles: [ctxloom+local:mcp-tools]` is a whole bundle.

**S12-2. One item schema, three walkers, two strictness regimes; the skill descriptor is unmodelled. VERIFIED.**
- The key vocabulary (`document.rs:24-98`) is walked by:
  - `document.rs:161-245 check_vocabulary`, which refuses.
  - `loadout.rs:208-316 prune_run`, which prunes. It then re-serialises YAML and re-parses it through `parse_document` (`loadout.rs:126`), so the vocabulary runs a second time.
  - `tree.rs`, not at all: `MdItem::read` (`tree.rs:384-413`) and `mcp` (`:199-205`) read named keys and ignore the rest. No `mcp_target_fault` either (6b-F3).
- Field readers are duplicated: `document.rs:272-291 field/list_field/flag` versus `tree.rs:431-449 strings/string` (reprise g307, g387).
- Profile keys have three regimes:
  - strict in a file (`profile.rs:382`);
  - lenient inline, `strict=false` "as Go's does" (`document.rs:527`), where unknown keys are silently accepted because `check_vocabulary` has no `profiles` arm;
  - pruned in a loadout (`loadout.rs:245`).
  `hooks_config` refuses unknown keys in all three (`profile.rs:326`).
- The tree's envelope is parsed as a full document and inline items are then refused (`tree.rs:33-40`).
- `tree.rs` checks only that `SKILL.md` exists (`:252`). So `crates/core/application/library-application/src/items.rs:449-508` and `package.rs:400-413` each parse its front matter, with different failure behaviour (8b-F6).
- Skill `executable:` is read by `tree.rs:270` and by `write/skill.rs:53-65` (6b-F5).
- `no_distill` is read by `yamlx::boolean` and by literal `"true"` (`write/item.rs:116-125`).
- `document.rs:236` reports every hook's unknown key at site `` `hooks.pre_tool[]` `` whatever the event.
- Target: per kind, one `ItemSchema` (keys plus decode from a `Value`) used by every carrier; a `Mode { Refuse, Skip(&mut ignored) }` instead of a pruner and a `strict: bool`; an envelope schema of its own; `Skill { descriptor: {name, description, license, allowed_tools, body}, files, .. }` decoded once in the read; one `executable` reader.
- Deletes, about 280 production lines: `prune_*` (about 110), `tree.rs strings/string/parse_meta/split` (about 35), `inline_keys` (about 22), the `strict` parameter (about 25), the two `SKILL.md` parsers downstream (about 70), `executable_files` and `marked_no_distill` (about 22).
- Rulings: owner 2026-11-28 "tolerant of keys, strict of structure" for loadouts (`loadout.rs:6`); T27 (skill metadata inside the package; mcp is one file); T30 hard migrate (`document.rs:303`); owner 2026-11-12 (executable from metadata only).
- Stored data: none in shape. Trees with typo keys or two-target MCP files start being refused, or reported if the owner prefers `Skip`.
- Risk: low to medium.
- Test: for each kind, the same item given as a tree file, an inline entry and a loadout entry decodes to equal values. The same typo yields the same diagnostic code in Refuse mode and the same `IgnoredKey` in Skip mode.

**S12-3. Profile combination is written three times with three variable rules; three profile keys select a fragment. VERIFIED (`compose.rs` sites read at 100-200, not the whole file).**
- Evidence for the combiners:
  - `profile.rs:503-520 merge`: first parent's variable wins (`or_insert_with`).
  - `profile.rs:702-715`: the same thirteen-field fold inline, child overwrites (reprise g1109).
  - `compose.rs:121-152 Selector::settings/item_asks`: later profile wins, dedupe by raw string where the other two use canonical spelling (D13, 6a-F3).
- Tests pin the first two: `profile.test.rs:52` and `:243`.
- `bundles` and `bundle_items` are chained into the same expansion (`compose.rs:168-173`); only `whole_bundles` tells them apart. `fragments` is the third way to select a fragment, and the only one with a priority.
- `Profile` and `ResolvedProfile` are the same thirteen fields minus `description` and `parents`.
- Target: `Selection: Monoid` with one `combine(base, over)` (later wins for variables, union for lists keyed by typed `Reference`). Parents, the profile itself, and a list of profiles are all folded left to right. One key for item selection: `fragments: [{ref, priority}]`.
- Deletes: about 90 production lines (the inline fold, `Selector::settings/item_asks`, `append_unique_refs`, the `bundle_items` plumbing in six places).
- Rulings: none cited for precedence (Go parity only); owner 2026-11-17 for `ProfileHooks`.
- Stored data: the `bundle_items` key in profiles on disk moves to `fragments`. Variable precedence among sibling parents flips from first to last.
- Risk: medium (a visible behaviour change).
- Test: a property that `resolve(child with parents [a, b])` equals `combine(combine(resolve a, resolve b), own)`, and that selecting `[a, b]` equals a synthetic profile with `parents: [a, b]`.

**S12-4. Diagnostic boilerplate: 767 lines in this slice that a derive would generate. VERIFIED.**
- Repeating shape per enum:
  ```rust
  impl fmt::Display for X { fn fmt(..) { coded_diagnostic::display(self, f) } }
  impl std::error::Error for X {}
  impl Diagnostic for X {
      fn code(&self) -> &str { match self { X::Variant { .. } => code!("x-variant"), .. } }
      fn args(&self) -> Vec<(&str, Arg)> { match self { X::V { a, b } => vec![("a", a.as_str().into()), ("b", ..)], .. } }
  }
  #[cfg(any(test, feature = "test-support"))] fn x_samples() -> Vec<Box<dyn Diagnostic>> { one literal per variant }
  ```
- The code is always kebab `<prefix>-<variant>` and the arg name is always the field name.
- Counts (impl lines plus sample lines):

  | File | Enums | Variants | Impl lines | Sample lines |
  |---|---|---|---|---|
  | `error.rs` | Ref 3, Profile 11, Bundle 15, Catalog 9, Config 10 | 48 | 298 (43-67, 104-167, 219-317, 347-397, 443-501) | 221 (503-723) |
  | `findings.rs` | Found | 11 | 93 (159-251) | 55 (253-307) |
  | `write/archive.rs` | ArchiveError | 19 | 62 (106-167) | 38 (440-477) |
  | Total | 7 | 78 | 453 | 314 |

- So 519 of `error.rs`'s 727 lines are mechanical.
- Irregularities a derive needs attributes for:
  - a computed `near` arg (`error.rs:141, 273`);
  - one rename, `detail` to `ext_err_txt` (`:163`);
  - `Arg::Nested` causes;
  - two integer widenings.
- `RefError::plain` (`error.rs:28-41`) hard-codes English that the `.ftl` already holds.
- Target: `#[derive(Diagnostic)] #[diagnostic(prefix = "bundle")]` with `#[arg(rename)]`, `#[nested]`, and a `Sample` derive or `Arbitrary`-style default per field type.
- Deletes: about 750 lines here; repo-wide the same shape recurs (reprise g493, g700, g832, g935, g1257).
- Rulings: CLAUDE.md "Errors are localizable" (`error.test.rs:1`).
- Stored data: none if codes and args stay byte-equal. Risk: low.
- Test: the existing catalog test, unchanged, plus a snapshot of `(code, args)` for every sample before and after.

**S12-5. "Who plans a write": text planners live in the "read model", and one file change is restated in five types. VERIFIED for `write/*` here; INFERRED for the outer layers (headers and type definitions read, bodies not).**
- Layers:
  1. `library/src/write/*` (1,852 lines): text of one file.
  2. `crates/core/application/library-application/src/write/plan.rs`: `Plan` produces `Vec<ctxloom_ports::Change>` (Write/Remove/RemoveDir).
  3. `write/recording.rs` (611 lines): `Planned`, captured through recording ports.
  4. `crates/core/application/library-api/src/writes.rs:44-76`: `Shape` (Replace/Create/Trash/Move/Purge/Sequence). A multi-file plan is refused `OneChangePerCall`.
  5. `library_tree::Step` commands.
  6. `ctxloom_ports::Operation` (`operation.rs:63-93`), nearly variant-for-variant `Shape`; `writes.rs:136 operation()` converts between them.
- Tree layout is spelled three times inside this crate alone: reader literals (`tree.rs:171, 185, 200, 209, 235, 297`), `refs.rs:693 ItemKind::dir`, and the path builders in `write/item.rs:13-26`, `mcp.rs:27`, `profile.rs:17`, `skill.rs:24-31`. It appears again in `library-tree/src/name.rs kind_of` and `names.rs collection/kind_dir`.
- Two generation constants are untied: `write/envelope.rs:12 GENERATION` and `document.rs:21 CURRENT`.
- Target:
  - The crate becomes `library-format` (a codec): `decode(tree) -> Bundle` and `encode(edit, tree) -> TreeDelta`, with one `Layout` table (kind to directory, extension, distilled suffix, metadata file) used by both.
  - One `TreeDelta`/`Step` type, defined beside the library-tree aggregate and used from plan to adapter.
  - The use case returns the delta, so no recording ports are needed.
- Deletes: nothing in `write/*` bodies. `Shape` and its conversions (about 150), `Change` and `Plan` to `Planned` (about 250), and the recording ports shrink (hundreds, not measured).
- Rulings: S2, D4 (`write/mod.rs:1`); T28, T29, U3, U8 (`writes.rs`); rule 4.
- Stored data: none if `Step`'s proto is kept. Risk: medium to high (touches the write path).
- Test: a use case called with a tree returns a `TreeDelta`; the same value is asserted as the aggregate's command payload and as the adapter's input, with no conversion function in between.

**S12-6. Two in-place YAML editors and two `Value` types in one module; uncoded string errors on the write side. VERIFIED.**
- `write/section.rs` and `write/scaffold.rs` use `tidemark_files::{Value, Edit}`. `write/envelope.rs`, `profile.rs`, `skill.rs`, `item.rs` and `yamledit.rs` use `angzarr_yaml::edit::Document`.
- The leading `---` marker is handled twice: `section.rs:108-122 after_marker` and `yamlx.rs:13-24`.
- `unwritable` is written four times (`envelope.rs:42`, `profile.rs:78`, `skill.rs:96`, `section.rs:155`). Three of them put `{:?}` of `EditProblem` into a `BadValue` detail, with key `"/"` at `profile.rs:73`.
- `write/mcp.rs:156-171 parse_edited` returns English `String` errors and keeps a second MCP key list (`:143`) beside `document::MCP_KEYS`.
- 6a-F6 lives in `yamledit.rs`.
- Target: one editor behind one `edit(doc, &[Edit])`; a coded `Unwritable { file, problem }`; `parse_edited` goes through the S12-2 schema.
- Deletes: about 60 lines. Stored data: none. Risk: low.
- Test: each edit function over a document with a leading `---` and comments round-trips, and its failure has a catalog code.

**S12-7. `Finding` carries its message twice. VERIFIED.**
- `findings.rs:24-38` holds `cause: Report` and also `text` and `remedy`, rendered eagerly to en-US inside the core (`:41-49, 53-70`: a `Words` adaptor and a fake `FixOf` diagnostic to fetch `<code>-fix`).
- Callers dedupe by `contains(&finding)`, which compares rendered text too.
- Target: `Finding { kind, class, cause: Report, about }`; the remedy is a catalog convention resolved by the presenter.
- Deletes: about 45 lines. Risk: low. Stored data: none.
- Test: a `Finding` JSON has code and args only; the CLI text is equal to before.

**S12-8. Mustache: a 368-line hand port of Go's `cbroglie/mustache`, with a byte-index panic (6a-F1, still at `mustache.rs:152`). VERIFIED.**
- Every other index is guarded by an ASCII first byte.
- Target: keep the parser; take the first `char`, not `&tag[..1]`; make the standalone decision an enum of tag kind.
- Test: `substitute("{{é}}\n", ..)` returns its input and reports nothing.

##### 3. Dead code and one-caller list
- `frontmatter.rs:60 meta_path`: no production caller. Its doc describes an mcp sidecar that T27 removed.
- `frontmatter.rs:74 meta_path_for_name`: no production caller.
- `profile.rs:428 Profile::has_content`: tests only.
- `premise.rs:71 render`: tests only. `premise.rs:45 selection_instruction`: one caller (`library-application/src/items.rs:332`).
- `model.rs:23 content_hash`: accepted by both carriers (`document.rs:300`, `tree.rs:394`), never consumed, only stripped on write (`write/item.rs:128-139`).
- `Skill.path` (`document.rs:514`): the document form only; shown, never resolved.
- `write/mcp.rs:139 editor_text`: an alias of `content_file`, one caller.
- `write/mcp.rs:76 fault`: a one-line forwarder to `document::mcp_target_fault`, one caller.
- `write/mcp.rs:93-126`: the `content_entries`/`meta_entries` split is a leftover of the pre-T27 sidecar.
- `write/scaffold.rs:115 initial_config`: tests only (production uses `initial_config_with`).
- `write/item.rs:30 valid_name` versus `:43 valid_id`: two name rules. `require_id` is called "the one check" (`library-application/src/write/mod.rs:40`), yet `valid_name` still has five callers.
- `write/loadout.rs OwnLoadout/own/document`: a hand-built four-field mirror of `Bundle`. `own()` has one caller (`library-api/src/reads.rs:237`). The CLI rebuilds `OwnLoadout` from the wire to print it (`library-cli/src/read_back.rs:767`).
- `sha256.rs:7 digest`: one caller (`pin-changes/src/item.rs:14`).
- `deps/src/address.rs:82-89`: forwarders to `refs::repository_key` and `same_repository`.
- `profile.rs:21 MAX_DEPTH`: the cycle check already bounds the recursion; this is a give-up-after-N, acceptable.
- `Limits` (`archive.rs:46`): real adversarial-input limits, not bandaids.
- `#[allow(deprecated)]` at `archive.rs:301` is the only `allow` in the slice.

##### 4. Stale docs and comments
- `lib.rs:1-3`: says "The library read model... a pure projection"; the crate holds write planning, zip policy and scaffolding.
- `refs.rs:1`: cites `docs/reference-grammar.md`; there is no such file under `docs/`.
- `tree.rs:25-28`: says a tree holding an unclaimed file is refused; only files under the six kind directories are examined (6b-F4), and top-level strays or unknown directories pass.
- `document.rs:1-4`: says "and so are the older bundle files"; its only production callers are `parse_loadout` and the tree envelope.
- `write/mod.rs:11`: says scaffold holds "the registry's engines"; `scaffold.rs` has none.
- `write/loadout.rs:7-10`: says "until the owner rules, this carries its structure and none of the text"; an open placeholder (D8, D24).
- `frontmatter.rs:58-59`: describes `mcp/.postgres.meta.yaml`; `write/mcp.rs:3` says no sidecar.
- `sha256.rs:1`: says the digests are for "a skill's files and an assembled context"; the users are distill, the deps lock, pin-changes and recording.
- 53 comments cite Go parity ("as Go's decode reads it", "byte for byte"). Several pin compatibility behaviour that prototype mode would drop:
  - YAML 1.1 booleans (`yamlx.rs:79`);
  - a null list entry read as `""` (`yamlx.rs:41`);
  - the lenient inline profile.

##### 5. Rulings cited
- D4 (files are the truth), S1, S2: the crate's shape: `lib.rs:1, 24`, `write/mod.rs:1`.
- Rulings 110, 111, 117; owner 2026-12-02 (narrows 117): bare scaffold, no seeded remote: `lib.rs:16`, `write/scaffold.rs:5-8`.
- D24; s3-Q5 (owner-approved 2026-11-14); owner 2026-11-12: premise wording, and its last clause by surface: `premise.rs:1-18, 62-66`.
- T30, S51, ruling 128: the distilled form's source digest, no stored verdict, the distill prompt: `distill.rs:1, 72`, `document.rs:303`.
- T27: skill metadata inside the package; mcp is one file: `frontmatter.rs:72`, `write/mcp.rs:3`, `write/skill.rs:4, 33`.
- Owner 2026-11-12: executable comes from metadata only, never a mode bit: `write/skill.rs:6-9, 70`.
- Owner 2026-11-17 (step 10a U2): `ProfileHooks`, `GetLoadout`: `profile.rs:68`, `write/loadout.rs:3`.
- Owner 2026-11-28: a loadout is tolerant of keys, strict of structure: `loadout.rs:6`.
- OQ-5, OQ-6: the ID grammar: `write/item.rs:37-42`.
- Rulings 135, 137: an engine's `permissions` kept verbatim, in order: `write/section.rs:39-41`.
- Owner 2026-11-27: migration write-back only where a writer already rewrites: `write/section.rs:207`.
- Step 10c U6: init answers written in one create: `write/scaffold.rs:119, 129`.
- OD-9, OD-10: companion registration and state: `lib.rs:9`.
- CLAUDE.md "Errors are localizable": `error.rs:1-4`.
- "Hard migrate" (no reader of an older bundle shape): `document.rs:7-9`.

##### 6. Coverage ledger
Read in full, production (6,736 lines):

| File | Lines |
|---|---|
| `refs.rs` | 732 |
| `error.rs` | 727 |
| `profile.rs` | 761 |
| `document.rs` | 560 |
| `tree.rs` | 475 |
| `loadout.rs` | 410 |
| `mustache.rs` | 368 |
| `findings.rs` | 325 |
| `yamlx.rs` | 185 |
| `premise.rs` | 110 |
| `frontmatter.rs` | 103 |
| `distill.rs` | 95 |
| `sha256.rs` | 18 |
| `tokens.rs` | 15 |
| `write/archive.rs` | 481 |
| `write/section.rs` | 308 |
| `write/mcp.rs` | 175 |
| `write/item.rs` | 156 |
| `write/profile.rs` | 149 |
| `write/skill.rs` | 147 |
| `write/scaffold.rs` | 145 |
| `write/yamledit.rs` | 99 |
| `write/envelope.rs` | 89 |
| `write/loadout.rs` | 78 |
| `write/mod.rs` | 25 |

Also read in full: `lib.rs` (58).

Tests: grepped only for pinned precedence and legacy spellings (`profile.test.rs`, `refs.test.rs`, `compose.test.rs`, `catalog.test.rs`, `error.test.rs` headers); not read through.

Outside the slice, excerpts only:
- `compose.rs` 100-200, 255-330, 340-365
- `catalog.rs` 495-512
- `library-api/src/names.rs` 1-60, 440-460, and its function list
- `library-api/src/writes.rs` 1-140
- `library-api/src/served_writes.rs` 1-50, 245-260
- `library-application/src/write/mod.rs` and `plan.rs`, whole
- `library-application/src/items.rs` 445-510
- `library-application/src/package.rs` 380-436
- `deps/src/reference.rs`, whole
- `deps/src/address.rs` 78-96
- `ctxloom-ports` `Change` and `Operation` definitions

`content/bundles/v2`: no production occurrence in this slice. The crate's only hit is `testdata.rs:1`, in the other half. The sites are in other crates (`library-api/src/writes.rs:27 BUNDLES` and the rest of 8b-F7); the generation is baked into a path while `schema_version` already carries it.


---

#### S03 report: the daemon's application loop

##### 1. Concept map

- **Loop** (`Daemon::tick`): catch up nine `CatchUp<Held<M>>`, then run a pure planner (`session_policies::plan`) over the board and pending messages, then take each `Step`.
- **Planner** is a full rescan of every session, incarnation and ended turn each round. "Already did it" is an in-memory `done` set, not a fact.
- **Hosted child** = `Hosted{control, session flock, checkout}` in a map. Its launch is plan (`plan_child`), record (`child_spec`), enqueue, lease, loadout, spawn (`spawn_child`), `RunnerStarted`.
- **Run end ⇒ incarnation end + release** is written once per kind of host.
- **Liveness** in this slice is two systems side by side: leases (take, renew, lapse alarm) and session lock files (hold, "leave").
- **Held<M>** is a mutex-guarded model driven twice (kernel inline and `CatchUp`), with gap-fill and "behind" bookkeeping for the double drive.
- **OwedContexts** is a process manager with its own fold of library trees, sessions and projects.
- **scheduler-loop** is a second loop with its own `CatchUp`, reaching `Kernel` directly.
- **Lifecycle**: the drain is half here (`hand_over`, guided, drained) and half in root `serve.rs` (`Drain`, idle rule, frontends' timing).
- **Streams**: launch inputs sit on the owner's stream (`ChildLaunched`); turn, fed, lease and stop facts on the run's; loadout, clear-handed, title and incarnation facts on the session's.

##### 2. Cruft items, ranked

**S03-1. The plan's `done` set stands in for "this owed thing was settled". VERIFIED** (board internals INFERRED)
- Evidence:
  - `session-policies/src/plan.rs:253-263` rescans everything and filters by `scene.done`.
  - `notices` (`plan.rs:396-489`) re-emits a `Step::Send` for every ended turn of every incarnation of every child, forever. `launches` (`:310-314`) re-emits every open child's launch prompt.
  - `daemon-application/src/daemon.rs:267-271, 1371-1378, 1391` keep `done`, `refused` and `complained`; none is ever pruned.
  - A restart re-sends all history as keyed DUPLICATEs, so start-up is O(history).
  - [12-F1] is this concept failing: the `send:<message_id>` key carries no run.
  - `feed.rs:205` with `plan.rs:642` memoises `fed_key` "until its record is folded", though the fold is inline (INFERRED: `Edge::handle` not read).
- Target: every step's "owed" predicate is a projection query whose answer flips when the step's fact folds (notice told, prompt sent, clear handed, stop honoured). No memo. `refused` becomes "retry when this stream's sequence moved".
- Deletes: `done`, `complained`, `Taken::Done` semantics, `Step::key`, `Scene.done`, the `fed_key` memo; about 120 production lines, and [12-F1] by construction.
- Rulings: D28 (keyed policies, restart re-runs from 0), rule 3.
- Stored data: the board gains folds of existing events. Notices may need a recorded "told" marker if `MessageSent` ids do not suffice.
- Risk: medium; plan ordering (clear before feed before deliver) must survive.
- Test: fold `TurnQueued[m1]`, run ended, next run live; `plan()` with no `done` yields `Deliver{m1}` exactly once and none after `TurnFed` folds. A fresh daemon over a 1,000-turn history plans zero `Send`s.

**S03-2. "Run ended ⇒ incarnation ended, checkout/container/lock released" has five implementations here. VERIFIED**
- Evidence:
  - `daemon.rs:2325-2397` (`hear`, `exited`, `end_cause`).
  - `adopt.rs:128-246`, with its own hand fold of the run stream (`:69-85`) re-read from sequence 0 per adopted run per tick (`:171-183`) [3-F8, D4].
  - `lease.rs:88-129` (`follow_up_lapsed`) and `:150-198` (`reaped`).
  - `daemon.rs:901-968` (`sweep`).
  - The hosting-thread path for terminals and one-shots (`terminal.rs:10-17`; run-application not read).
  - The cause is a free string held in four in-memory sets (`drained`, `stopping`, `closing`, `restarting`, `daemon.rs:299-312`); the comment at `:308-311` admits the stream already holds three of them.
  - Cause literals are spread over `plan.rs:492-509`, `daemon.rs:33, 1622, 1831, 2111, 2395`, `adopt.rs:38-39`, plus `run-launcher/src/launcher.rs:64` and `run-application/src/one_shot.rs:53-54`. `rehosts` string-matches them (`plan.rs:523-528`) [D9].
- Target: one reaction keyed by run, for every run whoever hosted it: board says "run ended, incarnation open" ⇒ `Step::Settle`. The cause is an enum derived from `RunEnded.cause` plus the stop request's cause plus `restart_owed`. The release reads the workspace `RunnerStarted` recorded, not an in-memory `Placed`.
- Deletes: `adopt.rs` whole (251), `follow_up_lapsed`, `end_cause` and the four sets, `Hosted.checkout`/`Placed`/`Locks`, `LostCheckouts` duplication; about 450 lines, plus much of `adopt.test.rs` (808). Fixes [3-F6].
- Rulings: owner 2026-11-14 (adoption), OD-19, s4-Q11, ruling 2026-11-12 Q2 (WIP-safe), OD-54, S19.
- Stored data: `IncarnationEnded.cause` becomes an enum (upcaster for the string). Only `drained` needs a new recorded reason, as a stop cause.
- Risk: medium.
- Test: for each of {hosted child exits, frontend reports exit, lease lapses, daemon restarted mid-run}, the same `Settle` step appears and yields one `IncarnationEnded` with the expected cause and one release.

**S03-3. A hosted child's launch is mapped by hand three times and planned twice. VERIFIED** (sibling of the exemplar; extends [3-F11])
- Evidence:
  - `child_spec` (`daemon.rs:1718-1765`) builds a `run_launcher::Order` only to feed `spec_of`.
  - `spawn_child` (`:2140-2257`) builds a `LaunchRequest` from the same inputs, field by field.
  - `run-launcher/src/launcher.rs:675-726` (`prepare`) is the third copy, `Order` to `LaunchRequest`.
  - `git_user`, `child_environment` and `workspace_of` are each computed twice (`:1726/1804`, `:1733/2202`, `:1744/2194`).
  - The record says `runtime: "host"` (`:1758, 1852`) while `launcher_of` (`:2263`) picks the container.
  - The comment at `:1662-1664` ("every later step reads the record") is false: spawn reads `Planned` in memory.
  - The plan itself runs at LaunchChild (`ctxloom-daemon/src/launch_plans.rs:85`) and again at Start (`plan_child`, `daemon.rs:2013`).
  - `child_inputs(session, owner: Option)` (`:2079-2101`) has two modes because the inputs sit on the owner's stream.
  - `Step::Launch` with `Mint`, `launch`, `launch_failed` and the `launch:<child>` prompt step are the K2 saga that moves them across (`session-policies/src/lib.rs:379-456`, `plan.rs:285-340`).
  - A titler gets an empty environment for any session "no launch recorded" (`daemon.rs:492-502`).
- Target: per the ruling, `AgentLaunched` on the launched session's stream. One `Order` from the one planner; `spec_of(order)` records it; the host launches from the recorded spec (`request_of(spec, kind)`) whether child, one-shot or terminal.
- Deletes: `child_spec`, most of `spawn_child`, `Spawn`/`Ready`/`Planned`/`Child` structs, the `launch_from` mode, `Step::Launch` and its compensation; about 350 lines here plus about 120 in session-policies.
- Rulings: 2026-11-25 (inputs ride the event), T10 (one launch), T21, D18, rulings 53/73e, 78b, 112, 133-137, 2026-12-02 (the child's permissions document), 2026-11-16 (output folder), K2.
- Stored data: `ChildLaunched` to `AgentLaunched` (upcaster); `LaunchSpec.runtime` becomes truthful.
- Risk: high (re-host must re-plan, T21).
- Test: start a child on a container-minted session; the launch the fake runner received equals `request_of(recorded spec)`, and the recorded runtime is the container's.

**S03-4. `Held` is driven twice and locked. VERIFIED** for `held-projection/src/lib.rs`; the kernel's inline path INFERRED
- Evidence:
  - Module doc `:1-22` justifies both drivers by "what another process committed"; architecture rule 4 says the daemon is the one writer.
  - `Guarded.seen`, `Admitted::Gap`, `Fill`, `behind`, `GapUnfilled` and `Behindness` (about 230 lines) exist for the double drive; `daemon.rs:1283-1325` steps nine catch-ups per tick.
  - `Lock`, the `nesting` module and `guarded()` (`:229-321`) exist for the mutex.
  - The lock rule's cost in this slice is the copy-out sites: `daemon.rs:1036-1062, 1110-1133, 1392-1398, 2084-2096`; `rehost.rs:97-104`; `Scene.pending`/`unfed` (`plan.rs:218-225`).
  - `last_recorded` and `next_of` scan all of `seen` (`:395-415`) [3-F1].
  - A second mutex plus `Vec<Waker>` plus a `Changed` future reimplement a watch channel (`:199-213, 323-367, 418-438`) [3-F10].
  - `notify()` exists only for the lock-file wake (S03-5).
- Target: `Model: Clone`; the fold builds the next value and swaps an `Arc<M>` on a watch channel. Readers take a snapshot; they never wait and never exclude a fold. Replay once at start-up, inline thereafter. A failed inline fold is fatal to that model and triggers a re-replay.
- Deletes: about 400 of 609 lines here, the per-model `filled`/`behind`/`caught_up` wrappers (g373), `Folds` versus nine `CatchUp` fields, `step_the_other_models`, `any_handed`. Resolves T16 and [3-F2, 3-F3, 3-F4].
- Rulings: S32/T16 (both ways at once), 2026-11-29 (one lock at a time), 2026-11-30 (the `behind` warning). All three are superseded and need the owner's say.
- Stored data: none.
- Risk: clone cost (structural sharing per stream), and whether angzarr's inline dispatch can be the only driver.
- Test: a reader holding a snapshot across a slow await while 100 books fold; all folds complete, the snapshot is unchanged, a new read sees 100. A `project` that panics mid-book leaves the previous `Arc` in place.

**S03-5. Lock-file liveness is kept alive beside leases. VERIFIED** in slice
- Evidence:
  - `lease.rs:1-6` says "nothing here probes a lock", yet `:200-227` manufactures unheld lock files so the probe "reads it free".
  - `ChildHomes::hold_session`/`leave_session_lock` (`ports.rs:196-209`); `Hosted._session_lock`.
  - `daemon.rs:1620, 1653-1661, 2108` call `leave_lock` or take the lock.
  - `let_go` calls `index.notify()` (`daemon.rs:2068-2071`) because "a state is a lock's verdict".
  - `Frontended.lock_path` (`terminal.rs:287-289, 324`).
- Target: the lease (and the run's fold) is the one liveness answer [D3, T2, SETTLE].
- Deletes: about 90 lines here plus `Held::notify`; closes the lost wake-up at its source.
- Rulings: U6 (session lock held for a child's life), P5.
- Stored data: lock files stop mattering.
- Risk: `session remove`'s `NotProvenDead` must be re-based on leases.
- Test: a launch refused before any owner ran reads "ended" with no lock file on disk.

**S03-6. `OwedContexts` is a process manager with a private read model. VERIFIED**
- Evidence:
  - `owed.rs:113-128` folds every `SessionState`, each tree's path-to-sequence map and project harps.
  - That duplicates session-index (`harp_of`, g289, g1543) and library-checkout (`positions.rs` reads the same sequences from that model for `covered`).
  - `:237-241` pre-judges what "the session decides".
  - It is catch-up only, so it lags a tick and replays three domains at every start.
  - `pending.remove(0)` gives head-of-line retry [3-F9].
  - Its own `std::Mutex` is taken three times per told fact (`:407-425`).
- Target: with snapshots (S03-4) it is a step of the one planner reading library-checkout and the board: "live session whose loadout a tree change past its covered position touches".
- Deletes: about 330 of 439 lines, `positions.rs`, `Daemon.owed`/`owing`.
- Rulings: 2026-11-18, 2026-11-27, 2026-11-28 ("Rule 2 holds… decided in the session aggregate").
- Stored data: none.
- Test: change, then loadout; and loadout, then change; both yield one `RecordLibraryChanged`. A failing session does not block another's.

**S03-7. `OneShots` and `Terminals` are twins, and terminals poll. VERIFIED**
- Evidence:
  - `one_shot.rs:81-227` against `terminal.rs:114-272`: `Heard`, `Told`, `Created`, a `threads` vec, and a park/unpark rendezvous through `Arc<Mutex<Option<_>>>` (g1097, g1542).
  - `Frontended::start` and `Frontend::finish` poll `FrontendReports::seen` every 100 ms on a parked OS thread for the TUI's whole life (`terminal.rs:346-370, 404-413`), while `tail.rs` already offers `RunLog::grown`.
  - `STOP_GRACE_MS` and `START_WITHIN` are constants.
  - `Terminals.hosting()` is counted by the root, not by `Daemon::hosting()`.
- Target: one `Host` (thread, or better a task) per run of any kind, with the reply as a oneshot future; reports followed by `RunTail`.
- Deletes: about 250 lines, `Waits`, `FrontendReports`, `POLL`.
- Rulings: s4-Q7, s4-Q8 (TURN command; superseded by the one-process-model ruling), owner 2026-11-28 (the launch is a record).
- Stored data: none.
- Test: a terminal whose frontend reports exit resolves `finish` with no timer advanced.

**S03-8. The drain is two state machines with two clocks. VERIFIED** here; `serve.rs` read only at 1845-2020 (extends L1)
- Evidence:
  - `tick(draining)` or-ed with `self.handing_over` (`daemon.rs:1304`).
  - `hand_over_began` on `Monotonic` (`:772`) against root `Drain.began: Instant`.
  - The period is pushed in each round (`hand_over_within`, `serve.rs:1979-1987`).
  - `guided_once` and `guided` (`:323-327`) memoise a deterministic key (`drain:<child>:<incarnation>`).
  - The idle rule and frontends' timing are in root; `asked_to_stop` duplicates `run.state.stop_requested`.
- Target: a `Lifecycle{Serving, Draining{deadline}, Stopping}` value owned here; the root passes `now` and reads `should_exit()`.
- Deletes: about 80 lines here, about 150 in root.
- Rulings: OD-54, OD-3, s4-Q4/Q5, 2026-11-15 (the timeout re-read each round), 2026-12-03, M9.
- Test: a table over (phase, hosting, live runs, now) giving the action.

**S03-9. scheduler-loop is a second loop beside `Edge`. VERIFIED**
- Evidence:
  - `scheduler-loop/src/lib.rs:224-250` calls `kernel.handle_any` with a hand-built fact book and `Sampled` [3-F2 d].
  - It has its own `CatchUp` (`:102-107`) and its own task and wake in root.
  - `fire` re-parses the answer for `AlarmFired` only for a log counter (`:225-246`).
- Target: "alarms due at now" is a step of the one loop, sent through `Edge` with `sessions::fact_book`.
- Deletes: about 150 of 304 lines, and root `scheduling.rs`'s task.
- Stored data: none.
- Risk: lease-lapse latency is tied to tick cadence (the loop already wakes on a timer).
- Test: arm an alarm at t; `tick(now = t)` yields one `RecordAlarmDue` via the `Edge` fake.

**S03-10. Smaller duplicates. VERIFIED**
- Three identical four-variant delivery enums with two total maps (`daemon.rs:360-367`, `session-policies/src/lib.rs:137-144`).
- `Cover{domain, root, edition: None}` is built by hand 17 times in the slice. `KeyedFact::book` (`lib.rs:86-100`) re-implements `sessions::fact_book`. `request_stop` and `notify_frontends` duplicate each other (g758).
- `send`, `deliver`, `clear` and `hand_title` each re-spell "Projection or Downstream failure means it committed" (`daemon.rs:1570`, `feed.rs:146-154, 192, 251, 267`); one `Committed` classification on the edge's answer would do.
- `(self.say)(&format!(..))` appears 62 times, 14 of them repeating the release wording. `PoisonError::into_inner` appears 14 times.
- `feed.rs`'s `Right` enum mints tokens from nothing. `Right::Answered` fabricates `Recorded::answered(.., Applied)` (`:59`), and `one_shot.rs:171, 201` take a `Recorded` and drop it. The rule-6 token is ceremony at these sites: the type cannot prove the record preceded the feed.
- `migrate_feed_buffer` (`feed.rs:210-271`, 62 lines, plus the `store-migrations` domain) is a one-time data migration run from application start-up. Target: a stored-data upcaster or migration step outside the loop, deleted once every store carries the marker.

**S03-11. Engine knowledge in the neutral loop. VERIFIED**
- `recorder.rs:63-66` formats `"{dir}/{native_id}.jsonl"` (claude's transcript layout).
- `CHILD_ENGINES`/`CHILD_ENGINE` are tables in `plan.rs:68-72`, the latter used by the client (`daemon-api-client/src/caller.rs:1229`).
- `daemon.rs:2217` has "claude asks no permission over its stream: unused here".
- `owned: ["HOME","PATH"]` appears twice (`:1743, 2206`).
- This is [L6]. Target: the engine port answers `transcript_of(native_id)` and declares child support.

**S03-12. sessions-application is a residue crate. VERIFIED**
- It holds the importer's `Dispatch` port, `name_through`, a 10-line registry, a 3-try purge retry, and the types of daemon-api's destroy (`types.rs`, used only by `daemon-api/src/destroy.rs`).
- About 170 of `error.rs`'s 316 lines are hand `Display`/`Diagnostic` impls; a derive would cover them (likewise held-projection `:539-572` and scheduler-loop `error.rs`).
- Target: fold it into the sessions use-case crate that owns destroy.

##### 3. Dead code and one-caller list

- `session-policies/src/lib.rs:69` `Keyed::command_id`: no production caller.
- `lib.rs:132, 214` `RunGate.live`: always `true` (`plan.rs:620`); the name collides with `runs_application::RunGate` [12-F8].
- `scheduler-loop/src/lib.rs:84-96` `SchedulerLoop::new` and `Default`: production uses `sharing` only. `Tick.unread` and `Sent::Nothing` are consumed only by logging.
- `sessions-application/src/error.rs:21, 29` `NoCapturedTranscript`, `Identity`: no constructor found.
- `adopt.rs:123` `adopted_runs`: `cfg(test)` only.
- `watches.rs:43-57` `WatchPace`: a struct around one `Duration`, one construction site.
- `one_shot.rs:163` `create` is a pass-through to `hosted`; `create_handed` and `start` have one caller each.
- `reactions.rs:71` `fragment_name` (one caller, daemon-api); `:52` `loadout_of_assembled` (one caller, in root compose); `:40` a "moved" re-export.
- `owed.rs:69` `change_of` is `pub` with one in-file caller.
- `daemon.rs:700, 708` two setters for `hand_over_period`; `:714` the getter has one caller.
- `daemon.rs:1797` `depth: 1` is hard-coded for every hosted child.
- `Daemon` has 11 `Option` ports ("none: feature off") plus `unlaunched.rs` (32 lines); these look like test modes (INFERRED: `serve.rs:844` builder chain not read).
- `held-projection/src/lib.rs:365` `awaiting` is a test hook.

##### 4. Stale docs and comments

- `held-projection/src/lib.rs:4-5, 16-17`: "what another process committed"; rule 4 says none does.
- `daemon-application/src/lib.rs:17-19` and `daemon.rs:763`: say a hand-off is read, deleted and swept; inputs ride `ChildLaunched` (`ports.rs:62-65`).
- `lib.rs:20-23` and `one_shot.rs:1-2`: "the engine's TURN command"; superseded by the one streaming process model.
- `one_shot.rs:16`: `RunRecord::report`; the trait has `stop` and `noticed`.
- `terminal.rs:21-23`: a dead frontend is detected by "its session's lock free"; the code uses the lease alarm (`:400-402`).
- `daemon.rs:1859`: "its run lock says it is alive"; there is none. `:1929` says "its run's lock"; it is the session's.
- `daemon.rs:1520-1521`: the stop comment sits above the `Title` arm.
- `daemon.rs:1662-1664`: "every later step reads the record"; spawn does not.
- `plan.rs:2`: "the holder of the policy lock"; none in this slice.
- `plan.rs:20-21`: "the daemon counting its recent re-hosts"; the session counts (`rehost.rs:8-11`, S47).
- `plan.rs:556`: lists a step order the code does not follow.
- `session-policies/src/lib.rs:6`: "the daemon (a later part)". `:199-200`: "run on a `MessageSent`"; it runs every round. `:295`: "DRAFT (2026-11-19)".
- `owed.rs:6`: "decides nothing and holds no read model"; see `:113-128, 237-241`.
- `registry.rs:8-9`: names two aggregates; it registers four.
- `lease.rs:5, 30, 85, 125`: stray `\'` in doc text.
- `sessions-application/src/error.rs:18, 138` and `types.rs:22`: references to the Go predecessor.

##### 5. Rulings cited

- rule 6, 2026-12-04, 2026-12-05 (redesign): feed then record fed; the `Recorded` token; the buffer migration. `feed.rs`, `daemon.rs:514, 1536`.
- D28: keyed pure policies. `session-policies/src/lib.rs:1`, `title.rs`.
- T18: one launcher. T14: one store. S32: inline folds. `daemon-application/src/lib.rs`.
- P5: leases. `lease.rs`, `daemon.rs:895`.
- OD-54: drain guidance and period. OD-3, s4-Q4, s4-Q5: hand-over. OD-57 and S19: stop. OD-58: child engines.
- OD-59(2), 2026-11-16, H-Q5: the start-holds exception. `ports.rs:257`, `daemon.rs:970`.
- OD-19, s4-Q11, 2026-11-12 Q2: WIP-safe checkout release.
- 2026-11-14: adoption. `adopt.rs`.
- 2026-11-25: launch inputs ride the event (`ports.rs:63`, `daemon.rs:1662`); also ONE WRITER (`dispatch.rs:2`).
- T10: one launch. T21: settings re-read. T19, S18, S47, s4-Q9: re-host budget in the aggregate.
- rulings 53, 73e, 73: enqueue judged. 78b: owned HOME and PATH. 112: git user. 133-137 and 2026-12-02: permissions document. 37: trust boundary.
- 2026-11-16: output folder. 2026-11-18: client program; terminal wake; owed contexts (with 2026-11-27).
- 2026-11-28: the launch is a record; the distill answer.
- 2026-11-20: a stopped run is not re-hosted. 2026-11-15: drain timeout re-read; clears typed.
- K2, D29, D13/D14, D15, D2, M1, M9, D-N46/47/51, U4-U8.
- rulings 94, 98, 104, 152, H-Q8, S54: sessions-application.
- 2026-11-29: one lock at a time. `held-projection/src/lib.rs:231`.

##### 6. Coverage ledger

Read in full:
- daemon-application: `lib.rs` 79, `daemon.rs` 2410, `feed.rs` 271, `adopt.rs` 251, `rehost.rs` 135, `lease.rs` 339, `owed.rs` 439, `ports.rs` 347, `one_shot.rs` 231, `terminal.rs` 419, `tail.rs` 142, `recorder.rs` 139, `watches.rs` 96, `reactions.rs` 93, `reports.rs` 60, `positions.rs` 31, `unlaunched.rs` 32.
- session-policies: `lib.rs` 498, `plan.rs` 683, `title.rs` 129.
- sessions-application: `lib.rs` 68, `registry.rs` 25, `purge.rs` 50, `dispatch.rs` 72, `types.rs` 76, `projects.rs` 134, `error.rs` 316.
- scheduler-loop: `lib.rs` 259, `error.rs` 45.
- held-projection: `lib.rs` 609.

Not read: every `*.test.rs` of the slice (the `hosted.test.rs` `mark_migrated` workaround is known only from the duplication scan).

Read in part, outside the slice:
- `run-launcher/src/launcher.rs` 660-760 and `record.rs` 290-345
- `run-application/src/hosted.rs` 30-110
- `ctxloom-daemon/src/launch_plans.rs` 55-120, `serve.rs` 1845-1900 and 1960-2020, `scheduling.rs` 165-230
- `docs/architecture.md` 18-72

Not read at all: angzarr's kernel, `CatchUp` and `Edge::handle` internals, and the daemon-board and pending-messages bodies. Every claim that leans on them is marked INFERRED above.


---

### S15 report: library-cli and deps-cli

#### 1. Concept map

- **Request builder**: clap matches become a `v1::*Request` (target name via `library_api::names::*_target`, plus `Caller::of(globals, presentable)`).
- **Daemon port**: two `Served` traits (library 50 RPC rows + 9 hand methods; deps 14 rows + `move_bundle`), both implemented by one `DaemonServed` in `ctxloom-wiring/src/library.rs`.
- **Answer writer**: notices to stderr, then the message as v2 JSON or as text (`served` / `answer_written` in library-cli; `served` / `written` / `written_failed` in deps-cli).
- **Need presenter**: Edit need (editor round trip) and Confirm need (preview, ask, apply with etag, stale re-preview).
- **Text renderers**: library-cli turns the message back into a library-application view (`read_back.rs`), then renders it (`text.rs`); deps-cli renders straight from the message.
- **Inert text**: `inert.rs` (library) and `text::field` (deps), applied by hand per site.
- **In-process remnant**: `Library` + `Names` for profile import/export, skill import/export, bare `agent default`, and the preferred-format read.
- No aggregate or stream is owned here; both crates are pure frontends.

#### 2. Cruft items, ranked

**S15-1. The view round trip: message → library-application view → text. VERIFIED** (forward mapping in `library-api/src/resources.rs` seen only at `profile_shown`/`profile_hooks`/`kind_word`; the rest INFERRED from type-use counts).
- Evidence: `library-cli/src/read_back.rs:1-1112` rebuilds `ProfileShow`, `BundleShow`, `AgentShow`, `EngineRow`, `DryRun` and so on from `v1` messages so that `text.rs` can keep rendering the pre-daemon views. `read_back.rs:330` `hook` is the inverse of library-api `profile_hook` (g63); `not_carried` likewise (g451); `bundle_show` against `text.rs:62 row_of` (g175) and against library-application `show_of` (g280).
- Fields the message does not carry are filled with constants, so the code that reads them is dead: `is_remote: false`, `entry: ""` (`:260-262, 307`), `remote: ""` (`:86`), `origin: ""` (`:882`), `engines: {}` (`:455`), `session_home_by_agent: false` (`:525`), `located: None` (`:744`), `viewed: Nothing` (`:918, 932`), and seven `DryRun` fields (`:1098-1106`). `stale` and `premise` are computed (`:823-824, 841`) and `text::bundle_show` never prints them.
- deps-cli is the counter-example: `deps-cli/src/text.rs` (701 lines) renders from `v1` directly and has no read-back.
- Target: text is a function of the served message. The daemon ships display-ready fields (`id`, `bundle_id`, `short_reference`), so the client parses no resource names.
- Deletes: about 900 of `read_back.rs` (`flow`, `fields_view`, `profile_ask` survive in `text.rs`), about 60 of adapter closures in `noun/*.rs`. It also retires the ledger edge `library-cli -> library-application` for view types; the views themselves (library-application, outside this slice) become deletable.
- Rulings: owner ruling 2026-11-17 (text prints short references; YAML keys sorted), D10 (CLI is request and render), ruling 67/139 (permissions shown as written). Stored data: none. Risk: text is pinned "line for line" by `text.test.rs` (1,527 lines) and `read_back.test.rs` (451).
- Test: golden text per noun from a `v1` fixture, with no library-application type in the test's imports.

**S15-2. Fourteen hand parsers of resource names and references in the client. VERIFIED.**
- Response side: `noun/item.rs:228 bundle_and_item` and `noun/mcp.rs:112 bundle_and_server` (identical bodies, g328); `noun/skill.rs:108-109` and `:144-145` inline; `noun/profile.rs:110`; `read_back.rs:37 reference_parts`, `:138 skill_parts`, `:221 profile_parts`, `:672 server_parts`, `:416 id_in`, `:794 item_id`, `:206` (companions), `:738` (search); `deps-cli/src/text.rs:40 id_in` (copy), `:690`; `deps-cli/src/refresh.rs:60 id_of`; `noun/bundle.rs:214-217` cuts a full name back to an `under` at `/bundles/`.
- `parent_of` exists twice inside library-cli (`read_back.rs:28`, `text.rs:88`) and again in `library-api/src/names.rs:449` (g60, D10).
- Request side: `item.rs:295-296` drops the kind directory (17-F5); `skill.rs:83-89`; `mcp.rs:50 server_named` (`rsplit_once("#mcp/")`); `bundle.rs:78-81` reads the kind from the reference with a `"prompts"` alias; `item.rs:817-828 is_command`/`dir_of` holds a second alias table; `item.rs:170-177` builds a reference with `format!`.
- Target: one typed `ResourceName`/`Reference` (parse and display) in one client-visible names crate. The daemon resolves text to a name; the client forwards the text it was given.
- Deletes: about 120 lines. Rulings: OQ-2/3/4/16, U2 "one naming with the daemon's". Stored data: none. Risk: low.
- Test: a property test, `parse(display(name)) == name`, over every collection; `fragment create demo#commands/x` is refused.

**S15-3. Preview / confirm / apply is written five ways. VERIFIED** (session-cli copy seen by grep only).
- `write.rs:157-220 removal_served` (confirm need, etag, stale re-preview).
- `noun/agent.rs:198-281` re-implements it (`confirmed` copies `confirm_need` plus the answer; its own stale branch at `:234-243`).
- `noun/companion.rs:113-115` discards the answers ("its Confirm is answered by the apply itself").
- `deps-cli/src/lib.rs:378-403 remote_remove` has no terminal confirm and no etag, and prints its own copy of the preview words (`deps text.rs:143-147` against `write.rs:83-95`).
- `deps upgrade` and `deps pull` (`lib.rs:488-566`).
- "Is this answer a preview?" is inferred four ways: a Confirm need is present; `to` non-empty and `applied != true` (`agent.rs:284`); `applied != Some(true)`; or the flag the user passed.
- Stale is recognised by comparing the code string `"library-tree-plan-stale"` (`write.rs:142`), and the stale re-preview writes text to stdout under JSON (17-F8).
- `presentable()` says `can_ask: false` (`lib.rs:318-323`) while removals send no `Presentable` at all and still ask at the terminal.
- Same family as D14b and g415 (`session-cli/src/run.rs:661`).
- Target: every mutating response carries one `outcome` (applied / preview with needs and etag / unchanged). One client driver `apply_with_needs(ask)` owns confirm, edit, etag, stale re-preview and the `WOULD_CHANGE` exit.
- Deletes: about 150 lines here; the seven removal closures (about 18 lines each) become one line each.
- Rulings: 153 (exit 17), owner ruling 2026-11-18 evening (swap confirm), "Caller ruling, kept 2026-11-19". Stored data: none; proto response shapes change.
- Test: one table over all Delete/Update RPCs with a fake `Served`: off a terminal gives preview and exit 17; a yes gives apply with etag; stale gives a re-preview inside the one JSON document.

**S15-4. The editor round trip, seven copies, loses text on a refused apply. VERIFIED** for the CLI side (17-F3 covers the editor-process half, not re-read).
- Copies: `item.rs:322-331, 358-367` (create), `:444-456, 488-500` (edit), `config.rs:66-90`, `profile.rs:194-218`, `mcp.rs:166-189` (g300, g453).
- The edited text lives only in `answers`; when the apply is refused (stale etag, validation), it is dropped.
- Off a terminal the apply is still sent with no answers, relying on the daemon to answer the preview again.
- Target: one `edit_round` inside the S15-3 driver that keeps the text until the apply is Done, and on refusal re-opens the editor on it or writes a recovery file and names it.
- Deletes: about 110 lines. Ruling: step 10b U3, Caller ruling 2026-11-19. Stored data: none.
- Test: a fake `Served` whose apply is refused stale; the failure names a file that holds the edited text.

**S15-5. Fragment/command twins and the per-noun table. VERIFIED.**
- `noun/item.rs` writes every verb twice:

| Verb | Lines |
|---|---|
| show | 35-69 |
| list | 116-153 |
| create | 309-380 |
| edit | 427-515 |
| remove | 535-576 |
| distill | 597-630, 704-722, 749-767, plus `Either` 664-702, 811-814 |

  That is about 380 of 832 lines.
- `noun/bundle.rs:88-164` is a third per-kind dispatch, with a second renderer per kind (`read_back.rs:896-1061`): `bundle show b#skills/x` against `skill show`, `#mcp` (`GetMcpServer`) against `mcp show` (`ListMcpServers` with an id, `mcp.rs:29-38`), `#profiles` against `profile show`.
- `companion.rs:63-106` is an enable/disable twin.
- Of the 30 `answer_written` call sites, 28 pass `|m| take(&mut m.notices)` and 26 pass `|_| Exit::OK`. Forty sites spell `caller: Caller::of(cx.globals(), None), ..Default::default()`.
- A generic table would be: `Kind { word, dir, collection }` × `Verb { list, show, create, edit, remove, distill }`, with a trait generated from the `served_writes!` rows (`notices_mut`, `resource_name`, `applied`, `needs`, `etag`; `removal_responses!` at `write.rs:107-139` already does this for one verb). Estimated sizes: `item.rs` 832 → about 350; `bundle.rs:62-165` → about 30; companion → about 100; `commands.rs:250-322 item_writes` (matches `word` and `dir` separately) → about 40.
- Larger step: one `Item` resource with a kind field in the proto replaces the Fragment/Command RPC pairs (10 RPCs become 5; the daemon-side twins g25/g49 go too).
- Deletes: about 550 lines here. Rulings: owner ruling 2026-11-17 (the `bundle show <ref>` YAML views). Stored data: none (wire only). Risk: medium (public JSON type names).
- Test: one parameterised test per verb over `[fragment, command]` asserting identical text modulo the kind word.

**S15-6. Client-side library writes and reads with no intent. VERIFIED** (use-case bodies not read; see 17-F4, L5).
- `profile.rs:243-245` (export), `:265` (import), `skill.rs:159-161`, `:186`, `agent.rs:81` (`default_agent`), `lib.rs:438` (`preferred_format`, a client-side config resolve, D5 family).
- Their JSON is fabricated in the client with `applied: Some(true)` (`profile.rs:321-350`; the id is parsed from the destination file name at `:342-343`; `skill.rs:213-236`).
- `bundle import/export` are already served (`bundle.rs:402-461`), so the three nouns' import/export are twins on different sides of the daemon.
- These are the only users of `Names` (`lib.rs:97-109`), `catalog.rs` (85 lines), `crate::answer` (`lib.rs:624-640`), `finish_text`, `Notice::collapse_stale`, and the `library` parameter.
- Target: `ImportProfile`/`ExportProfile`/`ImportSkill`/`ExportSkill` served (the messages exist); `default_agent` and `preferred_format` come from served reads.
- Deletes: about 230 lines here, plus `DaemonNames` in wiring.
- Rulings: owner ruling 2026-11-14 (`named_parent`), D2's exception (export writes to the caller's cwd). Stored data: imports gain a library-tree intent.
- Test: `profile import` against a fake `Served` makes exactly one RPC and reads no filesystem.

**S15-7. Rules decided or fabricated in the client that the daemon owns. VERIFIED.**
- Distill: the client sets `applied = Some(true)` on the response after following the run (`item.rs:676-681, 776`). Status is `detail[0]` compared as a string (`:700, 727-730, 791-801`). `bundle distill` loops in the client and prints a fabricated `v1::Bundle` typed `GetBundleResponse` (`bundle.rs:192-277`, 17-F9), and reads `--again` as `force` (`:198`, 17-F1; the doc comments at `bundle.rs:185` and `item.rs:579` still say `[-f]`).
- `text.rs:313-325` emits `Notice::DistilledStale` in the text path only (17-F6).
- `context.rs:67-74 at_rest` rewrites the served message (renders the premise index, clears `premised`) before printing its JSON.
- `run.rs:47-70` builds `AppError::aborted` from findings; `deps lib.rs:512-525` builds `PullFailed`.
- `item.rs:101-105, 121-125, 140-144` and `skill.rs:45-52` make a second List call to count "in other bundles", with an error read as 0.
- Validation duplicated in the client: `profile.rs:362-382 Masked`, `search.rs:14-18`, `companion.rs:144-148`, `deps lib.rs:412-416`.
- Raw stderr strings beside typed notices, also under JSON: `item.rs:401-403, 516`; `deps lib.rs:461-466, 490, 543, 635`.
- Target: a `DistillBundle` RPC with a typed state enum; List responses carry `total_elsewhere`; the daemon returns the failure with the answer; every said line is a notice.
- Deletes: about 200 lines. Rulings: owner 2026-11-18 (the daemon hosts the distill run), ruling 114 (`hear_stops`), owner ruling 2026-11-18 night (assembly notices kept in JSON). Stored data: none.
- Test: JSON and text of `fragment show` on a stale item carry the same notice set.

**S15-8. Two `Served` RPC tables, a third and fourth copy of the proto rows. VERIFIED.**
- `library-cli/src/lib.rs:183-291`, `deps-cli/src/lib.rs:55-120`, the mirror macros in `ctxloom-wiring/src/library.rs:255-300, 421-424`, and every test fake.
- Shared helpers duplicated across the two crates (17-F7): `served`, `answer_written`/`written` (they disagree on whether JSON keeps the notices), `refused`, `IntoFailure`, `lift_failure`, `output`, `text_arg`, `Context`; `noun`/`one`/`yes` builders (g380, g403).
- Target: the frontends take the generated library client trait plus a five-method `Terminal` port (`edit_document`, `confirm`, `at_terminal`, `follow_run`, `hear_stops`), and share one `answer` module.
- Deletes: about 250 lines across both crates and wiring. Stored data: none. Risk: test fakes are rewritten.

**S15-9. Three per-verb format policies ("Go's format debt"). VERIFIED.**
- `served(.., explicit_json)` with `Context::answering` (`lib.rs:333-339`); `text_unless_asked`/`formatted` (`profile.rs:120-127`, copied inline at `mcp.rs:190-195`); `text_only` refusal (`write.rs:59-68`; `config edit`, bare `agent default`).
- `profile create` answers JSON off a terminal "as every verb's (smoke 2026-11-19)" while `profile edit` does not.
- `loadout` reads a `format` value the command does not declare (`companion.rs:144`; INFERRED that a global flag supplies it).
- Target: every verb answers its message under JSON. Deletes `words`, `explicit`, `answering`, `formatted`, `text_only`, `UnsupportedFormat` (about 80 lines). Ruling: OD-40. Risk: output-contract change for scripts.

**S15-10. Inert text is applied by hand; two rules and raw sites. VERIFIED** (extends 17-F2).
- `inert.rs:13-68` (ESC, controls, Cf/bidi, with a length cap) against `deps text.rs:21-32` (controls only; no bidi or zero-width; no cap). `ellipsize` is duplicated (`inert.rs:85` / `deps text.rs:650`); `short` is duplicated (`deps text.rs:35` / `pins.rs:66`).
- Raw sites beyond 17-F2: `text.rs:336-340` (premise text is bundle-authored); `:415-428` (`profile list` name, description, parents, while `profile show` escapes them); `deps text.rs:350-353` (constraint changes); `refresh.rs` throughout.
- `pub mod inert` has no user outside the crate.
- Target: an `Authored` newtype in ctxloom-presentation whose only `Display` is the inert one; proto fields of bundle- or remote-authored text map to it.
- Deletes: about 50 lines; adds the type.
- Test: every text renderer fed `\x1b[2J\u{202e}` in every string field prints no ESC or bidi character.

**S15-11. Ledger reasons that no longer match. VERIFIED.**
- `arch-rules.toml:286-288` `deps-cli -> deps-application` says "the rows it renders and its catalog". The code has one import, `AppError` (`deps lib.rs:27`), with three variants: `Output`, `PullFailed`, `DefaultNeedsName` (the last also misused as the unreachable noun-mismatch error at `:169`; library-cli uses `SearchNothing` for the same case at `lib.rs:467`).
- `arch-rules.toml:336-338` `library-cli -> isolation-api` says "read-back of worktree messages". The code has one call, `isolation_api::runtime_words()`, in a help string (`commands.rs:543`); the `Cargo.toml` comment on that dependency is also wrong.
- `arch-rules.toml:291-293` `library-cli -> library-application` names `Flags` as an import to move client-side; it already comes from `client_args` (`lib.rs:46`). The real remaining imports are about 60 view types, `Notice`, `AppError`/`WriteError`, `HOME_ONLY`, the hints, `passed_verbatim`, `config_yaml`, `loadout::document`, `Preview`, and `Library`.
- `arch-rules.toml:330-333` `deps-cli -> library-api` is accurate (`names::*_target`, `reads::said_all`/`reported`, `deps_wire::api::report_of`).
- Target: delete the first two edges (move three error variants and one word list); restate the third.

#### 3. Dead code and one-caller list

- `library-cli/src/lib.rs:495-559` `SERVED_VERBS`, `is_served_read`, `SERVED_WRITES`, `is_served_write`: no caller outside the file (65 lines).
- `lib.rs:106` `Names::named_parent`: implemented in wiring, never called through the trait.
- `lib.rs:247` `move_bundle` row: no caller in library-cli (deps-cli owns `bundle move`).
- `lib.rs:153-156` `Served::confirm` default `None`: only for fakes.
- `api.rs` (17 lines): a doc comment and a test module, no code.
- `catalog.rs:33-34` `shown_distilled`: test-only re-export. `catalog.rs:25 distilled`: one caller (the fabricated bundle-distill message).
- `text.rs:27 bundle_list`: one caller (`bundles`, `:58`); the `BundleList` hop exists only for the view.
- `text.rs:1125-1134` `dry_run_settings`: `agent` is unused; `place` is an identity closure with an ignored `_in_block`.
- `text.rs:445/623/1211` `bullets`/`plain_bullets`/`listed`: three near copies (g388).
- `text.rs:1008-1014`: no "bundle" group although `--kind bundle` is offered (`commands.rs:678`) and `kind_word` yields it, so bundle hits are counted and never printed (INFERRED: daemon output not read).
- `deps-cli/src/commands.rs:59-66` `remote show --recursive`: declared, never read.
- `commands.rs:228-234` `bundle import --yes`: accepted and ignored (documented).
- `commands.rs:730-793`: the `run` command's shape lives here, though only `--dry-run` is handled here (`--title` is read by run-cli).
- `commands.rs:694 many` against `:93 list_flag`: the same builder plus a short flag.
- `item.rs:818`, `bundle.rs:104`: `prompt`/`prompts` aliases.

#### 4. Stale docs and comments

- `lib.rs:1-5`: says "arguments in, answers out, no logic" and lists only reads, `bundle list|show|view`, `mcp server list|show`; the crate also does writes, `bundle mcp-server`, and has no `view`.
- `lib.rs:491-494`: "every other verb runs in process"; only five do.
- `api.rs:1-13`: "Converted so far: engine, agent, companion, config ... at T13 the same mapping moves into the daemon"; all are served.
- `noun/mod.rs:1-6`: branch ownership (B1/B2/B3) from the conversion project.
- `write.rs:1-3`, `text.rs:1-3`, `deps text.rs:1`, `pins.rs:1`: "the text Go printed" / "Go's renderers"; so do `inert.rs:1-2` and `item.rs:165`.
- `profile.rs:1-4, 129`: names a `modify` verb and "edit|edit"; `text.rs:1085` tells users to run `ctxloom profile create/modify` (`deps text.rs:163` says `create/edit`).
- `text.rs:268`: `bundle_view` is documented as "`bundle show`", the same as `:150`.
- `read_back.rs:677, 698`, `text.rs:954, 979`: "mcp server list"; the command is `bundle mcp-server`.
- `deps lib.rs:122-124`: the `IntoFailure` doc is attached to `refused`.
- `context.rs:26-28`: `REFRESHED` is marked "a DRAFT".
- Both `Cargo.toml` descriptions say "no logic".

#### 5. Rulings cited

- Owner ruling 2026-11-14: every dry run calls (and starts) the daemon and never mints a project id. `lib.rs:94-105`, `run.rs:5-9`.
- Owner ruling 2026-11-17: text prints short references; `bundle show <ref>` and `config show` are YAML from the message, keys sorted; a read never creates the bundles directory. `read_back.rs:112, 228, 244, 368, 670, 949`; `bundle.rs:63`; `config.rs:13`; `text.rs:25, 494`; `deps lib.rs:286`.
- Owner ruling 2026-11-18: `bundle edit` takes several mask paths in one step (`bundle.rs:316`); the daemon hosts the distill run (`item.rs:580`); swap confirm (evening, `agent.rs:191`); enable/disable companion and assembly notices kept in JSON (night, `companion.rs:60`, `context.rs:66`); `context refresh` (`context.rs:38`).
- Caller ruling, kept 2026-11-19: the editor needs the controlling terminal. `lib.rs:315`.
- Smoke 2026-11-19: JSON off a terminal for every verb. `profile.rs:63`, `agent.rs:50`.
- Ruling 67 / 139 / 135 / 137: permissions shown as written and passed unchecked. `agent.rs:317`, `text.rs:607, 721, 1147`.
- Ruling 72: dry-run settings with their source. `text.rs:1123`.
- Ruling 114: stops heard before the run starts. `lib.rs:166`, `item.rs:747`.
- Ruling 153: exit 17 (`WOULD_CHANGE`) for previews. `agent.rs:195, 257`; `run.rs:57`; `deps lib.rs:391, 561`.
- Owner ruling 2026-11-13: `session_home` precedence. `text.rs:1177`.
- OD-40, OD-39, OD-41/D16, D10, D12, D2's exception, E1/E2/E3, OQ-2/3/4/6/16/21, S51, steps 10a U2 / 10b U3, U9 / 10c U4, U13: cited throughout as the conversion plan's ids.

#### 6. Coverage ledger

Read in full:

| Crate | File | Lines |
|---|---|---|
| library-cli | `lib.rs` | 682 |
| | `api.rs` | 17 |
| | `catalog.rs` | 85 |
| | `commands.rs` | 797 |
| | `inert.rs` | 195 |
| | `read_back.rs` | 1112 |
| | `text.rs` | 1223 |
| | `write.rs` | 246 |
| | `noun/mod.rs` | 19 |
| | `noun/agent.rs` | 357 |
| | `noun/bundle.rs` | 465 |
| | `noun/companion.rs` | 174 |
| | `noun/config.rs` | 108 |
| | `noun/context.rs` | 78 |
| | `noun/engine.rs` | 36 |
| | `noun/item.rs` | 832 |
| | `noun/mcp.rs` | 219 |
| | `noun/profile.rs` | 402 |
| | `noun/run.rs` | 75 |
| | `noun/search.rs` | 36 |
| | `noun/skill.rs` | 240 |
| deps-cli | `lib.rs` | 692 |
| | `commands.rs` | 266 |
| | `pins.rs` | 176 |
| | `refresh.rs` | 66 |
| | `text.rs` | 701 |

Not read or partial:
- No `*.test.rs` file was read; statements about tests rest on file sizes and grep.
- Outside the slice: `ctxloom-wiring/src/library.rs` (lines 195-240 plus grep), `library-api/src/names.rs` and `resources.rs` (signatures and two functions), `arch-rules.toml` (the entries for these crates).
- `editor-process` was not re-read (17-F3 relied on).
- `git log` was not consulted for these paths.
- No threading, sleeps, polls or retries in either crate (confirms slice 17). Diagnostic boilerplate: one hand `Diagnostic` impl (`lib.rs:653-670`, 18 lines).


---

### S19 report: ctxloom-compose (outside daemon/), bin/ctxloom, bin/stub-companion

#### 1. Concept map

- **Wiring** (`lib.rs`): the process's env snapshot, filesystem, ctxloom home, user home, and project resolution (locate, read, mint, bind, register).
- **Use-case constructors**: `compose.rs`, `library_build.rs`, `setup.rs`, `containers.rs`, `sweep_config.rs`. This is the only part that is composition.
- **Client drivers of a daemon-hosted run**: `oneshot.rs` (`client_one_shot`, `client_follow`), `frontend.rs` (`client_terminal`), `signals.rs`.
- **Daemon-side run assembly, misfiled in `oneshot.rs`**: `runs_over`, `Driven`, `launch_engines`, `run_env`, the user-settings readers.
- **Hook-process clients**: `capture.rs` (facts, reach or hold), `hook_messages.rs` (context and ack), `hook_library.rs` (library reads), `hook_asks.rs` (statusline count).
- **Container lane adapters**: `container_launcher.rs`, `container_hosts.rs`, `host_tree.rs`, `devcontainer.rs`, `mount_selection.rs`, `project_maps.rs`.
- **Bin**: `main.rs` is composition only (catalog, stamp check, `Wired`); `stamp.rs` is shared with `build.rs`.

#### 2. Cruft items, ranked

##### S19-1. Three client drivers of one run. VERIFIED
- **Evidence:** `oneshot.rs:492-527` (`client_one_shot`), `oneshot.rs:533-585` (`client_follow`), `frontend.rs:82-147, 187-293` (`client_terminal`). Each builds its own runtime, calls `prepared` and `asked_of`, reaches, and installs signals its own way: `heard_stops` (`oneshot.rs:631-667`), `CommandStops` (`signals.rs:78-167`), `signals::forward` + `Heard` (`signals.rs:37-68`).
- All three install signals after or beside a blocking `prepared()`/reach, which is T15. `CommandStops` exists only because distill needed "heard from before the first call"; the other two still lack it.
- The frontend's follow loop (`frontend.rs:640-729`) re-implements the watch/resume/backoff that `run_control::client` owns (reprise g104, g671).
- `holder` is `frontend:<pid>` (`frontend.rs:208`) versus `daemon:<pid>` (`oneshot.rs:220`, whose `&Wiring` parameter is unused).
- **Target:** one `RunClient` in run-control: `CommandStops` installed first, then create or attach, then follow. The terminal mode adds a `Terminal` and lease reports as data. A stop heard before create cancels by the request id already minted.
- **Deletes:** `heard_stops`, `signals::forward`/`Heard`, `follow`/`heard_out`/`first`/`both`/`Over`, two runtime builders; about 330 production lines.
- **Rulings:** 114 (signals), U4/U5, T1. **Stored data:** none. **Risk:** medium (terminal SIGINT pass-through must hold).
- **Test:** a fake `Daemons` whose `create_run` never resolves; raise SIGTERM in each mode; each returns `Stopped`, and one `RequestStop` carries the minted request id.

##### S19-2. "Reach the daemon within a hook bound, deliver, else hold" written four times. VERIFIED
- **Evidence:**
  - `capture.rs:503-537` (`HoldingRecording::record`).
  - `frontend.rs:420-476` (`ReportAt::deliver`, a near copy, including the same "no ctxloom daemon could be reached or started within" string).
  - `frontend.rs:397-407` (`renewed`).
  - `hook_library.rs:89-103` (the same `remaining - DELIVERY_MARGIN, min SPAWN_WAIT` as `capture.rs:496-501`).
- The outcome renderers are duplicated and disagree in wording: `capture.rs:549-594` versus `frontend.rs:479-520`. Both are hard-coded English outside the catalog.
- `DaemonHookLibrary` and `DaemonHookContexts` are twin structs `{env, stamp, until}` with twin `starting_now` and twin `block_on(timeout(..))` (`hook_library.rs:107-158`, `hook_messages.rs:21-108`; reprise g1204).
- Seven production sites build a current-thread runtime per call.
- All of them reach before they spool, which is 10b-F2/T16.
- **Target:** one `HookSession {env, stamp, deadline, spool}` owning one runtime. Its `deliver(facts)` spools first and then tries to deliver (an outbox, as `hook_messages` already does through `Outbox`). The frontend's reports use the same object.
- **Deletes:** `ReportAt`, `renewed`, `reported_of`/`held_why`/`not_held_why`, `HookReach`/`DaemonReach`, one of the twins; about 260 lines.
- **Rulings:** S16, s4-Q14 H2/H3, 2026-12-05 R4 ("printed is a fact"), owner budget 2026-11-18 (20 ms). **Stored data:** none (the spool format is unchanged). **Risk:** medium.
- **Test:** a `HookSession` whose reach blocks forever, killed at the bound; the spool holds the fact.

##### S19-3. Endpoint-arrival hook path kept for an M10b that landed without it. VERIFIED dead; INFERRED consequence
- **Evidence:** `capture.rs:138-194, 242-280, 319-358` (`Unreachable`, `HookSink`, `refusal_text`, `HookRecording`); the `starts` and `trusts` flags at `hook_library.rs:29-35, 133-143` and `hook_messages.rs:66-70`.
- The only producer of `CTXLOOM_ENDPOINT` is `run_ports::hook_environment` (`run-ports/src/hook.rs:270-285`). It has no production caller, and its own comment says "flag it as dead code if M10b lands without calling it".
- The container launcher exists (`container_launcher.rs`) and never calls it.
- Unread step: how a contained child's hooks reach a daemon whose directory the mount plan marks sensitive (`mount_selection.rs:64`). I did not read the engine child path, so "contained hooks cannot deliver" is a suspicion only.
- **Target:** one hook transport (the user's daemon by discovery). If containers need an arrival, it is data on the same `HookSession`.
- **Deletes:** about 150 lines here, plus `hook_environment`, `cert_from_environment` and `LISTENER_VARIABLES` in run-ports, and a `workspace.test.rs` guard.
- **Rulings:** OD-13, s4-Q3. **Stored data:** none. **Risk:** low.
- **Test:** a contained child's hook fact reaches the store (currently unproven).

##### S19-4. Dead configuration path: user mount maps never reach a launch. VERIFIED
- **Evidence:** `project_maps.rs` (95 lines, "The one ProjectMapSource") has no production constructor; only its test builds it.
- `container_launcher.rs:148` passes `ProjectMaps::of(Vec::new())`, and `:147` passes only `RunShape::Project`, so the `Worktree` branch of `mount_selection.rs:174-177` is never taken.
- `MountSelection::check` (`mount_selection.rs:119-129`) is test-only, though its doc says "a dry run, `container check` and the plan-time refusal all call this".
- `HostTree::ensure_marker` (`host_tree.rs:86-99` plus the port method) has no production caller.
- `MountSelection.layers` is a `Vec<Box<dyn MountLayer>>` with one fixed entry (`:68`).
- **Missing concept:** the isolation-ports planner is fed by one caller with fixed inputs. `isolation.maps` is parsed (`library::config::isolation::maps_of`) and silently ignored at launch, the same class as 15-F1 (rules never called).
- **Target:** either wire maps (one `plan(run, maps_for(project))` call in the launcher) or delete the feature end to end.
- **Deletes if deleted:** `project_maps.rs` 95 (+92 test), `check`, `ensure_marker`, and the `MapsFor`/`bind`/`ProjectMapSource`/`RegisteredIds` half of isolation-ports (not counted here).
- **Stored data:** the `isolation.maps` config key. **Risk:** low (nothing uses it).
- **Test:** a launch in a project with a home-layer map yields a spec containing that mount (or the key is refused as unknown).

##### S19-5. `oneshot.rs` is three files; engine knowledge in the composition crate. VERIFIED
- **Evidence:** `oneshot.rs:94-216, 228-266` is the daemon's run assembly (callers are in ctxloom-daemon only). Its module doc points at `HostedOneShots` and `hosted_wiring`, which are not in this crate.
- `oneshot.rs:299-349, 673-717` resolves claude's and opencode's config, model and settings paths (`CLAUDE_CONFIG_DIR`, `XDG_CONFIG_HOME`, `XDG_STATE_HOME`). That is 10b-F4/L6. `user_files` re-reads the files `launch_engines` just read.
- Engines are constructed in three places with different program names:
  - `compose.rs:160-176` (surface registry, `running()`).
  - `library_build.rs:141-147` (`advising_engines`, `running()`).
  - `oneshot.rs:254-266` (the client's program plus user settings).
  - `declared_engines` (`library_build.rs:152-168`) joins two of them by name. In the daemon, advice comes from an engine calling the daemon's binary while the launch calls the client's.
- `containers.rs:152-156` hard-codes the engine-to-image-layer table, with `mock` in production.
- `Told` (`oneshot.rs:41-59`) exists because the use case asks an identity it was already given.
- `SessionDirs::new(same args)` is built three times (`:172, 191, 206`).
- **Target:** one `Engines` registry built once per (program, user home) that answers surfaces, advice, declared credentials, the image layer and "her settings files". The run assembly moves to ctxloom-daemon; `Runs` takes a `Project`.
- **Deletes:** about 120 lines here (`Told`, the duplicate constructors, the path resolvers moved into the adapters, `UserFiles`).
- **Rulings:** 163/164 (callback program), 167, 169, 168, 112, 2026-11-18 (client's program), 2026-11-19 (parks). **Stored data:** none. **Risk:** low-medium.
- **Test:** `Engines::for(program, home).get("claude-code")` yields the same object for advise, launch and declare; `CLAUDE_CONFIG_DIR` is honoured or ignored in exactly one place.

##### S19-6. Home, environment and project resolved by parallel rules. VERIFIED here; daemon side per D6
- **Evidence:** the client rule is `lib.rs:266-276`; the daemon rule is `daemon/mod.rs:303-311` (D6, 10a-F5).
- A third rule inside the slice: `setup.rs:56` uses `wiring.env().home()` for doctor, though `lib.rs:327-335` declares `user_home()` "the one place her home is resolved".
- `Wiring` has two constructors plus `with_user_home` (`lib.rs:266-310`) so the daemon can override both homes.
- The project id is minted in the client (`lib.rs:515-520` via `naming_registration`, before `CreateRun`) and again in the daemon over the client's environment (`oneshot.rs:378-384`, called at `hosted_oneshots.rs:200`). The project's harp is named by the daemon. That is two authorities and a client-side write (L5).
- Four registration methods (`lib.rs:530-570`) encode the read/mint/dry-run matrix through an `Err(ProjectUnnamed)` used as control flow (`:545`).
- `root_flag.rs:28-64`: `applied` and `data_dir_applied` are copies (reprise g1060).
- `process_env.rs` (44 lines) is a presence-only view over the env, built twice in `setup.rs:52, 117`.
- **Target:** one `Homes {data_dir, user_home}` resolver used by both client and daemon, carried in the request. `ResolveProject{root, mint: bool}` mints in the daemon; the client never writes `.ctxloom/project-id`.
- **Deletes:** `mint_project`, `naming_registration`, `library_registration`, `Minting`, `Minted`, the `bind_project` half, `tell_project`; about 110 lines.
- **Rulings:** 112, M4, 2026-11-13 (one project resolver), 2026-11-14 (a dry run never mints), 2026-11-19 and 2026-12-06 (rebind), 2026-11-29 (root override), step 10c U6. **Stored data:** none (the marker file keeps its shape). **Risk:** medium.
- **Test:** with HOME moved and no `CTXLOOM_DATA_DIR`, client and daemon agree on the home; a dry run in an unnamed project sends `mint: false` and no file appears.

##### S19-7. Adapters and parsers living in the composition crate. VERIFIED (extends 10b-F12/L1 with destinations)

| File | What it is | Belongs in |
|---|---|---|
| `container_launcher.rs` (436) | `RunnerLauncher` adapter with a process wrapper (10b-F7) | container-runtime, or a `container-launcher` adapter |
| `container_hosts.rs` (118) | Probing adapter; shells `id -u` (`:52-55`) and maps an `id` failure to `NO_ENGINE` (`:92-93`) | container-runtime |
| `host_tree.rs` (104) | `HostTree` adapter (reprise g4) | a driven adapter beside content-fs |
| `devcontainer.rs` (154) | JSONC parser and locator | container-application or a small adapter |
| `capture.rs` (594) | Sinks and recordings | hook-relay/hook-sink-grpc and runs-application |
| `frontend.rs` (909) | The frontend state machine | run-control |
| `checkout.rs` (103) | File adapter; mint race 10a-F6 | library-tree's adapter, minted via `write_atomic` of a temp file plus a hard link, or under the file lock |
| `library_build.rs:21-51` `PathSearch` | `Executables` adapter (reprise g296 duplicates companion-probe) | a driven adapter |

- The container lane speaks in strings: `Result<ContainerHost, String>` and the `errmsg::*` constants (`container_launcher.rs:33-58, 82`), against the "typed errors" rule. Tests compare the strings.
- **Target:** compose keeps constructors only.
- **Moves:** about 2,400 lines; **deletes:** about 80 (`errmsg`, the `refused` plumbing, the `id` shell-out) once typed.
- **Risk:** low (mechanical), but arch-rules need new edges.
- **Test:** an arch-rule test that `ctxloom-compose/src` has no `impl <port trait> for`.

##### S19-8. Image settings from two input sets. VERIFIED (confirms 10a-F4)
- **Evidence:** `containers.rs:131-143` calls itself "The ONE resolution", but its inputs differ per caller: the caller's `Flags` and env at `containers.rs:79-87`, versus `Flags::default()` and an empty env map at `ctxloom-daemon/src/containers.rs:66-80`.
- `:137` turns a config load failure into "no base".
- `container_hosts.rs:69, 76` builds `host_images` twice in one call.
- **Target:** `image_choice(project) -> ImageChoice` computed in the daemon only; `container build` asks the daemon for it.
- **Deletes:** the `ProjectImages` trait and `ChildProjectImages`, about 40 lines.
- **Test:** `build` with `--config-set isolation.base=X`, then a child start, both name the same image tag.

##### S19-9. Frontend structure justified by a constraint that no longer exists. Comment VERIFIED stale; removability INFERRED
- **Evidence:** `frontend.rs:108-115, 166-168, 766-768` say stderr's std lock is held by `main` for the whole command, so the follow and the asks watch must run un-spawned on the main-thread future. That is the reason for the hand-written `first`/`both` combinators (`:830-879`).
- `bin/ctxloom/src/main.rs:143-145` has passed bare handles since b7b54301a (2026-12-03): "The handles, never their locks".
- Unread step: whether `ctxloom_cli::run` locks internally.
- Also: `StopCause` is a one-variant enum (`:150-164`). `tell_of_asks` polls at 1 Hz because "no stream of asks exists" (`:59-65`), and each look runs a blocking probe (10a-F3).
- **Target:** `tokio::select!`/`join!`, or the S19-1 client; asks ride `WatchRun` as an event.
- **Deletes:** about 90 lines.

##### S19-10. Diagnostic and catalog boilerplate. VERIFIED
- **Evidence:** `error.rs` hand-writes Display/Error (7 lines), code/args (78) and samples (127), about 212 of 323 lines. `test_error.rs` adds about 45 of 69 and `unstamped.rs` about 25.
- Two hand lists of crates must stay in step: `catalog_sources` (`lib.rs:143-210`, plus ctxloom-wiring `lib.rs:95-110` and ctxloom-daemon `lib.rs:87-93`) and `diagnostic_samples` (`main.rs:68-117`).
- **Target:** `#[derive(Diagnostic)]` with `#[code("...")]` and a derived sample; one `CATALOG` per crate collected through a registry.
- **Deletes:** about 280 lines in this slice, plus about 120 of list.
- **Risk:** low; codes and FTL keys are unchanged.
- **Test:** the existing catalog test, over the derived samples.

##### S19-11. `setup.rs` builds the whole library four times and reads it in the client. VERIFIED
- **Evidence:** `setup.rs:70-105` makes four `library_build::build(wiring)?` calls (each builds its own Deps, ContentFs and ConfigFilesFs), one per doctor closure. `Auth::new` and `declared_engines()` are each built twice (`:51-54, 116-119`).
- Doctor reads the library in the CLI process while hooks are forbidden to (`hook_library.rs:1-9`), and the daemon reads it for runs. This is the D5/D5b family (client and daemon both build a Library from disk).
- **Target:** doctor is a daemon read (`GetDoctor`), or at least one `Rc<Library>`.
- **Deletes:** about 35 lines. **Risk:** low.

#### 3. Dead code and one-caller list

- `capture.rs:312` `harp_of`: no caller anywhere.
- `lib.rs:131` `run_id`, with `LibError::BadSession`: only the test verb `test_commands.rs:274` calls it; the production rule is `runs::run_root` (`runs/src/lib.rs:42`). The module doc at `lib.rs:6-7` still headlines it.
- `error.rs:32` `LibError::Output`: never constructed.
- `error.rs:71` `LibError::Scan`: one constructor, in `ctxloom-daemon/src/places.rs:543`, so it sits in the wrong crate's enum.
- `project_maps.rs` (whole file), `mount_selection.rs:119` `check`, `host_tree.rs:86` `ensure_marker`: test-only (S19-4).
- `container_launcher.rs:86-90` `impl ContainerHosts for ContainerHost`, and `:125` `with_unvalidated_flags` (an "after validation" bypass on a production type): test-only.
- `rebind.rs:20` `unbind_stale`: a one-line passthrough with one caller.
- `oneshot.rs:220` `holder_of(_: &Wiring)`: one caller; the parameter is unused.
- `frontend.rs:74` `run_runtime`: one production caller. `frontend.rs:69` `SESSION_STACK`: used only by ctxloom-daemon.
- `oneshot.rs:71-85` `OneShots::new` + `stamped`: every caller stamps; the empty-stamp state is unused.
- `capture.rs:283-307` `SessionIds`: one implementation (`RunIds`), and it ignores its `harp` argument.
- `compose.rs:82-100` `DepsPuller`, `RunStartPuller`: one caller each; two newtypes over one `Deps` for two pull modes.
- `main.rs:17` `#[cfg_attr(not(test), allow(dead_code))] mod stamp`: only `valid` is used at run time. Acceptable, since `build.rs` shares the file; reprise g339 notes the grammar is also in `run-ports/src/version.rs`.

#### 4. Stale docs and comments

- `frontend.rs:4-10`: describes "the DAEMON's half (`HostedTerminals`, `StoreReports`)"; neither is in this crate.
- `frontend.rs:108-115, 166-168, 766-768`: say `main` holds stderr's lock; `main.rs:143-145` says it does not.
- `oneshot.rs:1-9`: links `HostedOneShots` and `hosted_wiring`; absent here.
- `capture.rs:4-5`: `crate::InProcessCore`; it lives in ctxloom-daemon.
- `capture.rs:11-14` and `run-ports/src/hook.rs:272-275`: "kept for M10b's containers"; the container launcher landed without it.
- `lib.rs:4-9`: the crate doc lists `session_name`, `run_id` and `Wiring` as the crate's content; it is about 30 modules.
- `compose.rs:3-4`: "The CLI builds them in process (`commands.rs`)"; there is no `commands.rs` here (it is ctxloom-wiring's).
- `containers.rs:67-72`: "`container` use cases as the daemon runs them" and `:127-129` "The ONE resolution"; there are two input sets (S19-8).
- `mount_selection.rs:114-116`: "`container check` and the plan-time refusal all call this"; tests only.
- `mount_selection.rs:1-6`: "the keys directory ... the daemon directory" as the sensitive set; `held/` is absent (15-F5), and 10a-F8's account-home mismatch stands.
- `stub-companion/src/main.rs:17`: "depends on nothing but std"; it uses `file_system` and `os` (`:23, 94-96`).
- `signals.rs:7-9`: "its listener stopped"; no run has a listener (s4-Q3).

#### 5. Rulings cited

- **114:** SIGHUP/SIGINT/SIGTERM heard for the whole run; SIGINT is the terminal's in a session. `signals.rs:1`, `frontend.rs:30`, `oneshot.rs:490, 559`.
- **112:** the engine's HOME is the session home, `CTXLOOM_DATA_DIR` names ctxloom's home, and the git user is asked in her environment. `lib.rs:263`, `oneshot.rs:284`.
- **163/164 and 2026-11-12:** callbacks run the running binary by file name, without `.exe`. `program.rs:1-7, 41-44`, `compose.rs:159`, `setup.rs:60`.
- **2026-11-18:** a hosted run's program is the client's. `program.rs:53-55`, `oneshot.rs:135, 157`.
- **167/169:** opencode recent models; settings start from hers. `oneshot.rs:246-247, 294, 307, 336`.
- **168:** engines advise on a plan. `library_build.rs:121`.
- **2026-11-21:** a library without the remotes is unrepresentable. `library_build.rs:78-79`.
- **110/111:** built-in content. `library_build.rs:130`.
- **52:** no mock is registered without test-support. `compose.rs:158`.
- **59/60:** `sync.on_run`. `oneshot.rs:397`.
- **89/106:** the output dir root. `oneshot.rs:386`.
- **2026-11-12 (Q1):** checkouts live under ctxloom's home. `oneshot.rs:159`. Also project registration: `lib.rs:522`.
- **2026-11-13:** one project resolver. `lib.rs:400, 433`.
- **2026-11-14:** a dry run never mints; a naming command mints at the root. `lib.rs:250, 459, 479, 536`, `error.rs:43`.
- **2026-11-19:** rebind (`rebind.rs:1`, `lib.rs:487`); parks on a blocking thread (`oneshot.rs:225`).
- **2026-12-06:** taskloom's absence is no refusal. `rebind.rs:24`.
- **2026-11-29:** `CTXLOOM_ROOT` gives way unless pinned. `lib.rs:377`, `root_flag.rs:19`.
- **2026-11-16/17 (O3):** hooks read the library through the daemon. `hook_library.rs:1-2`.
- **2026-11-18 budget:** the lean hook RPC, under 20 ms. `hook_messages.rs:2`.
- **2026-12-05 R4:** at-least-once; "printed" is a fact. `hook_messages.rs:40, 135`.
- **2026-11-22/23/24:** bell for asks, no line; statusline count. `frontend_asks.rs:2-3`, `hook_asks.rs:2`.
- **87 / review finding 6 / s3-Q3:** `CTXLOOM_SESSION` names the session. `capture.rs:27, 288`.
- **s4-Q3, U7:** no run listener. `oneshot.rs:8`.
- **s4-Q14 H2/H3/H4, S16:** hold and hook bound. `capture.rs:17, 88`, `frontend.rs:197, 277`, `setup.rs:105`.
- **OD-13:** endpoint arrival. `capture.rs:12`, `hook_library.rs:8`.
- **OD-8:** one companion probe. `containers.rs:44`, `library_build.rs:113`.
- **OD-40, OQ-2/3:** library registration. `lib.rs:553-555`.
- **M3/M4:** stamp; account home. `oneshot.rs:67`, `lib.rs:307`.
- **S54:** project harp tries. `lib.rs:116`.
- **D5 Q4:** run id. `lib.rs:6`.
- **2026-11-27:** stamp forms. `stamp.rs:1`.
- **P5:** leases. `frontend.rs:732`.

#### 6. Coverage ledger

Read in full (production, 6,178 lines in compose):

| File | Lines |
|---|---|
| `lib.rs` | 596 |
| `capture.rs` | 594 |
| `frontend.rs` | 909 |
| `oneshot.rs` | 717 |
| `signals.rs` | 171 |
| `checkout.rs` | 103 |
| `compose.rs` | 230 |
| `container_hosts.rs` | 118 |
| `container_launcher.rs` | 436 |
| `containers.rs` | 164 |
| `devcontainer.rs` | 154 |
| `host_tree.rs` | 104 |
| `mount_selection.rs` | 183 |
| `project_maps.rs` | 95 |
| `library_build.rs` | 196 |
| `process_env.rs` | 44 |
| `program.rs` | 79 |
| `error.rs` | 323 |
| `frontend_asks.rs` | 60 |
| `hook_asks.rs` | 43 |
| `hook_input.rs` | 29 |
| `hook_library.rs` | 215 |
| `hook_messages.rs` | 150 |
| `rebind.rs` | 42 |
| `root_flag.rs` | 82 |
| `setup.rs` | 127 |
| `sweep_config.rs` | 57 |
| `test_error.rs` | 69 |

Bins, read in full: `bin/ctxloom/src/main.rs` 158, `stamp.rs` 207, `unstamped.rs` 57, `build.rs` 127, `bin/stub-companion/src/main.rs` 109.

Not read or partial:
- `store_verb.rs` (88): the `SeedArgs` clap fields were read, but the first read's output was truncated and I re-read only lines 40-88 in full, having seen 1-39 in a preview. It is test-support only.
- Tests: none read systematically. I consulted only caller greps into `*.test.rs` and `tests/container_child.rs`.
- Outside the slice, read in part only: `ctxloom-daemon/src/containers.rs` 1-95, `hosted_oneshots.rs` 186-225, `daemon/mod.rs` 296-318 and 975-1012, `ctxloom-wiring/src/sessions.rs` 415-460, `run-ports/src/hook.rs` 270-292, `runs/src/lib.rs` 36-50.
- Not read: `ctxloom_cli::run` (S19-9), the engine child and container env path (S19-3), and the isolation-ports planner internals (S19-4).


---

### S09 report: domain aggregates (sessions, approvals, trust, scheduler, scheduler-fixture, user-settings, store-migrations, distill-runs, declared-engines, env-template, isolation-axes)

Read-only; nothing built or run. The tree at 314589320 has no `AgentLaunched` or `OwnLaunched` anywhere (grep over `*.rs` and `*.proto`): the exemplar ruling is not implemented, and `ChildLaunched` on the owner's stream is still the only launch fact.

#### 1. Concept map

- **Session** (`sessions`, root = UUIDv5 of `projects/{p}/sessions/{s}`): identity, engine binding and rotations, kept, title, closed/reopened. On the same stream sit five things that are not its own: the run lifecycle mirror, its children, the terminal-wake journal, the client outbox status, and the whole hook transcript.
- **Name claims** (`session-names`, `project-names`, `approval-names`): three copies of one "a stream is a uniqueness lock" aggregate.
- **Project** (`projects`, inside the sessions crate): harp, registration, seal keys, and the session-removal saga.
- **Approval** (one stream per ask), **Trust** (one per project), **UserSettings** (one stream), **Scheduler** (one per target stream).
- **Once-markers**: `store-migration` and `distill-run` are the same one-bool aggregate; `OneShotHanded`, `ClearHanded` and runs' `TurnFed` do that job as events on other streams.
- **Pure values**: env-template, isolation-axes, declared-engines.

##### Sessions: every event (57), what it folds, and flags

| Event | Folds | Flag |
|---|---|---|
| SessionMinted | harp, project, dirs, engine, origin, started_at, depth, owner, workspace, runtime, title | Same job as ChildLaunched: a mint with an owner is a launch |
| ChildLaunched / ChildLaunchFailed / ChildEnded / ChildForgotten | `children` only | Another aggregate's entity; `children` is derivable |
| EngineSessionBound, SessionAdopted | native_id, transcript, rotations | own |
| KeptChanged | kept | own |
| TitleSet, RetitleRequested, TitleFailed | 9 title fields | TitleFailed is the titler run's fact |
| TitleRetryDue, OneShotHanded, ClearRequested, ClearHanded, ContextOwed | nothing | Event as wake-up or marker; "the read side's" |
| IncarnationOwed, RestartOwed, IncarnationEnded | incarnation, open_incarnation, restart_owed, rehosted_at, incarnation_lost_at, ended_at | Run facts on the session (D9) |
| EndRecorded | ended_at | Only caller is the test seed (`ctxloom-daemon/src/seed.rs:406`) |
| SessionClosed / SessionReopened | closed, cause, closed_by | own; docs still say "terminal" |
| MessageSent, MessagesDelivered | pending_messages, woken | Delivered only by a primary's hook; a child's delivery is runs' `TurnFed`/`MessagesJoined` (7b-F4, D1, D2) |
| WakeIssued / WakeDisarmed / WakeRedeemed | wake_outstanding, wake_unanswered, woken | The MCP poster's state; `woken` is client-supplied and derivable |
| WatchOpened / WatchClosed | watchers | A connection's liveness as events (a sixth liveness, D3) |
| OutboxDraining / OutboxFlushed / OutboxNoticeSaid | outbox | Client spool telemetry |
| LoadoutRecorded, ContextRedelivered | context (bundles, loaded_at, covered) | The run's plan on the session |
| 20 capture events + CaptureGapped | nothing | A transcript log riding the aggregate stream |
| StopOrdered, SessionEnded | nothing | Retired; kept as variants so old streams load |

The 20 capture events: PromptSubmitted, AssistantTextShown, ToolCalled, ToolStarted, ToolFailed, ToolDenied, TurnEnded, TurnFailed, SubagentStarted, SubagentStopped, Notified, EngineSessionEnded, ElicitationAsked, ElicitationAnswered, PromptExpanded, InstructionsLoaded, TaskCreated, TaskCompleted, Compacted, ConversationCleared.

**Commands (19):** MintSession, SetKept, SetSessionTitle, SuggestTitle, RequestRetitle, AdoptRotations, RecordEnd, CloseSession, SendMessage, IssueWake, DisarmWake, DeliverMessages, ClearChild, LaunchChild, ResumeSession, RehostSession, RequestRestart, EndChild, ForgetChild.

**Facts (36):** BindEngineSession, RecordTitleFailed, RecordAlarmReached, RecordChildLaunchFailed, RecordIncarnationEnded, the 20 capture facts, RecordCaptureGap, three RecordOutbox*, RecordContextRedelivered, RecordLoadout, RecordWatchOpened, RecordWatchClosed, RecordLibraryChanged, RecordClearHanded, RecordOneShotHanded.

**Client-supplied evidence the aggregate decides on:**
- `LaunchChild.trust` and `.delegation_limit` (L4).
- `IssueWake.woken`.
- `MintSession.depth` and `.owner`.
- `RehostSession.cause`: the caller's string decides whether the budget counts (`lifeline.rs:140-151`).
- `SendMessage.record_unwakeable`: a "daemon only" flag any caller can set.
- `RemoveSession.evidence`, whole, including `kept`, which the session stream already knows.
- `GrantTrust.etag` and `.current_etag`: both the client's.

#### 2. Cruft items, ranked

**S09-1. Child launch is four events on the wrong stream. VERIFIED in slice; INFERRED on purge and policy behaviour.**
- Evidence: `sessions/src/daemon.rs:194-273, 287-363`; `proto/ctxloom/sessions/v1/daemon.proto` (LaunchChild, ChildLaunched 10-16). `session-policies/src/lib.rs:394-436` copies ChildLaunched into `MintSession`. `daemon-board/src/lib.rs:387-401` finds a child's launch inputs by walking to its owner and scanning the owner's list.
- The saga (launch on owner, claim, mint, compensate with `RecordChildLaunchFailed`) and three maintenance messages (`EndChild`, `ForgetChild`, the failed fact) exist only to keep `children` true.
- New: the child's sealed environment (`ChildLaunched.env`) stays on the owner's stream after the child is destroyed. I did not read the purge path.
- New: a closed child that is resumed reopens, but nothing puts it back in its owner's `children` (no `SessionReopened` arm in `daemon::apply`), so cascade close and the delegation count would miss it. I did not read session-policies end to end. Same family as D1.
- Target: `AgentLaunched` is the mint, on the launched session's stream: optional owner, the plan inputs, the deliveries its engine takes. Owner-side checks (open, has a run, containment, limit, trust) are one daemon admission step that reads state and stamps nothing from the client. Children are an index of sessions by owner.
- Deletes: 4 events, 3 commands, 1 fact, `Child`, 6 refusals' client-evidence fields; about 260 domain lines plus policies and board code outside the slice.
- Rulings: D25, D26, D28, K2, M3, P3 (2026-11-25), today's AgentLaunched ruling.
- Stored data: ChildLaunched, SessionMinted and SessionState.children change shape; needs an upcaster under the 2026-12-04 ruling.
- Risk: owner-closed racing a launch moves from aggregate to gate; the daemon is the single writer.
- Test: fold AgentLaunched{owner: A} on B; the index says A's children = [B]. Close B, resume B: still [B]. Destroy B: A's stream holds no byte of B's environment.

**S09-2. One "message delivered" fact. VERIFIED for the aggregate.**
- Evidence: `wake.rs:59-113`. `pending_messages` shrinks only on a primary's hook; a child's grows for ever (7b-F4). "Pending" has two definitions (D1) and "fed" a third (D2).
- Target: `MessageDelivered{ids, by: hook|feed|join, run, turn}` on the recipient session, the only record of delivery. Pending = sent minus delivered, in one place.
- Deletes: `woken`, `IssueWake.woken`, the second closed-ness in pending-messages; about 60 lines here, more outside.
- Rulings: owner ruling 2026-11-18 (terminal wake), rule 6, 2026-12-05 (TurnFed).
- Stored data: MessagesDelivered, TurnFed, MessagesJoined.
- Test: MessageSent(m1) to a child, feed records delivery, the aggregate's pending is empty; then closed, reopened, MessageSent(m2): pending = [m2].

**S09-3. The run lifecycle is mirrored on the session by hand. VERIFIED in slice.**
- Evidence: `lifeline.rs` whole; `lib.rs:184-190`. `IncarnationOwed.reason` is a string enum where `"rehost"` drives the budget; `"wake"` is a literal at `daemon.rs:147` while the others are consts. `RehostSession` serves three jobs by cause string.
- Target: the session records only its intent ("a run is owed, why", an enum). One runs-to-sessions policy on `RunEnded` replaces the nine hand sends of D9. `ended_at` is read from the run.
- Deletes: `RecordEnd`/`EndRecorded`, `incarnation_lost_at`, the cause-string branches; about 80 lines.
- Rulings: 85, 101, 115, s4-Q5, s4-Q9, S47, T19, 2026-11-15, Stage 2a.
- Stored data: IncarnationOwed.reason.
- Test: a run ended by any path leaves `open_incarnation = None` with no application code naming `RecordIncarnationEnded`.

**S09-4. The capture transcript rides the aggregate. VERIFIED.**
- Evidence: `aggregate.rs:607-945` (20 near-identical handlers, reprise g5), `1168-1322` (20 appliers that fold nothing, each with a mutants skip), `lib.rs:146-168`.
- Target: its own domain and stream at the session's root, one generic applier-free fact path.
- Deletes: about 500 lines; replay and snapshot cost of the session stream falls (7b "replay cost").
- Rulings: 87a, s4-Q14.
- Stored data: the streams move; upcast or read both.
- Test: 10,000 capture facts, then SetKept: the session aggregate loads without touching them.

**S09-5. Titler state machine on the session. VERIFIED in slice.**
- Evidence: `lib.rs:366-500`, `retry.rs`, `state.rs:59-82`. `TitleRetryDue` folds nothing ("the record that wakes the daemon's round"). `OneShotHanded` is the same marker `distill-runs` keeps as a whole aggregate.
- Target: a purpose run keyed (session, purpose, attempt). Its existence is "handed"; its end is the failure; backoff lives on it. The session keeps `title`, `titled`, `title_generated`, `retitle`.
- Deletes: the `distill-runs` crate (about 100 lines plus proto), `OneShotHanded`, `TitleFailed`, `TitleRetryDue`, 6 state fields, `ArmsTitleRetry`; about 250 lines.
- Rulings: rule 6, D28 (2026-12-05), Q-R2.
- Test: a daemon killed after the titler answered launches no second titler, proved by a duplicate `EnqueueRun` alone.

**S09-6. Refusal and state boilerplate. VERIFIED.**
- Evidence: every refusal exists as a proto message, a rejection variant, a code arm, an args arm, a sample, a `TryFrom` arm, and a `refuse!` arm per command.
  - sessions `rejection.rs` 444 and `refusal.rs` 236; approvals 97 and 112; scheduler 59 and 61; trust 43 and 44; isolation `finding.rs` 124. About 1,220 lines.
  - `refuse!` is defined twice (`sessions/src/refusal.rs:29`, `scheduler/src/refusal.rs`).
  - Renames such as `SessionIsClosed`/`SessionClosed` and `UnnamedProject`/`ProjectNotNamed` exist because events and refusals share one proto namespace.
  - `sessions/src/state.rs` is 440 lines of hand conversion; `Snapshots` is implemented 8 times with the same doc.
- Target: derive the diagnostic from the generated refusal message; the generated anchor is the state.
- Deletes: about 1,000 plus 500 lines. Stored data: none. Risk: diagnostic codes must stay byte-stable.
- Test: the catalog test over generated refusals alone.

**S09-7. Upcast registries. VERIFIED for aggregate and policy; read models not read.**
- Evidence: `upcast.rs`. Nothing stamps a version (`FROM = UNSTAMPED`, `:36-40`), so every MessageSent, TitleFailed and SessionMinted is decoded twice and compared on every read by every reader, for ever.
- What each lifts:
  - MessageSent: retired inform becomes a wake plus a note.
  - TitleFailed: attempt 0 becomes 1; kind unspecified becomes needs-change. Redundant for the fold (`lib.rs:388` counts failures itself) and for `ArmsTitleRetry` (anything not Retryable arms nothing).
  - SessionMinted: empty workspace becomes `none`, the default `minted_workspace` (`lib.rs:239`) already writes.
- `StopOrdered` and `SessionEnded` are kept as live enum variants with appliers where a drop rule belongs.
- Target: the rewrite starts stamped at v1. One "retired types" drop list. Three registries, two retired events and the reserved fields go; about 330 lines.
- Rulings: owner ruling 2026-12-04 ("upcast, don't break; expected removed before release").

**S09-8. Stream naming is borrowed from sessions. VERIFIED.**
- Evidence: `sessions::root_of` or `parse_id` is the only reason approvals, trust, user-settings, store-migrations, distill-runs and library-tree depend on sessions (7b-F7).
- Five root derivations: `root_of(name)`; `project_id_root(id)`; approvals `ask_root` (session id as namespace); scheduler `ids::compute_root`; `command_id` ("ctxloom:command").
- Four resource-name parsers of unequal strictness: `SessionName`/`ProjectName`, `ApprovalName::parse` (no harp rule, `approvals/src/root.rs:48-63`), `TrustName`, and bare `format!("projects/{}")` at `sessions/src/projects.rs:209`.
- The fact-book builder exists as `sessions::fact_book`, `sessions::bind_book` (a hand copy, 7b-F3), `approvals::fact_book`, and about 9 more outside the slice (reprise g3, g41).
- Target: one `stream-names` value crate (namespace, typed names, roots, keyed command and fact books). About 150 lines in slice.
- Stored data: none if the derivations are kept byte-identical.

**S09-9. Smaller pairs. VERIFIED.**
- (a) Scheduler cover built per consumer: `sessions/src/retry.rs:72-88`, `approvals/src/expiry.rs:52-62`, `scheduler-fixture/src/lib.rs:133-141`, runs `lease.rs` (g148). The "ours, due, live" recheck is written three times. Target: `scheduler::arm(ctx, id, at)` and `cancel`.
- (b) Two name validators (7b-F5) and two `"ask-"` constants (`harp.rs:35`, `approvals/src/root.rs:8`).
- (c) Engine tables (L6): `deliveries.rs:13-24`; `approvals/src/options.rs:33-39, 46, 96` (claude tool names). Target: the adapter's deliveries are recorded at launch; the adapter builds an ask's options and excerpt.
- (d) Raw rule beside masked excerpt (7b-F2). Target: seal `rule` as environment values are.
- (e) Three name-claim aggregates; target one generic `Claim`. Two once-marker crates.
- (f) Projects aggregate inside the sessions crate; the removal is judged wholly on client evidence, and `SessionLockHeld` is never produced.
- (g) Trust `PlanStale` compares two client fields; the stamping it waits for ("D13") never came.

#### 3. Dead code and one-caller list

- `isolation-axes/src/table.rs:32` `decide`, `Demand`, `Facts`, `Plan`, and `finding.rs` `Finding`: no production caller outside the crate; only the catalog registration reads `Finding`.
- `sessions/src/projects.rs` `SessionLockHeld`: listed in `refuses`, never returned by `removal_refused` (7b-F8).
- `sessions.proto` `RecordEnd`/`EndRecorded`: only the test seed sends it.
- `StopOrdered`, `SessionEnded`: retired, never emitted.
- `ResumeSession.runtime`, `RehostSession.runtime`: "read by nobody yet".
- `ResumeSession` refuses `SessionUnknown`: `lifeline::resumed` never returns it.
- `sessions/src/context.rs:48` `drawn_on`, `retry.rs:27` `title_backoff_seconds`, `name.rs:141` `project_harp`, `upcast.rs:25` `INFORM_RECAST_NOTE`, approvals `ALLOW_SESSION`/`DENY_ALWAYS`: public, no external caller.
- `ApprovalIsSettled.option`: always empty (`approvals/src/refusal.rs`).
- `UserSettingsState.content_ids`: always empty (`user-settings/src/aggregate.rs:42`). `SettingsObserved.sealed` is dropped by the fold.
- `sessions/src/ids.rs:47-52` `request_id("")`: reads clock and RNG in a domain crate.
- `scheduler-fixture`: a test-only domain living in the production domain directory.
- `sessions/src/aggregate.rs:1414`: the mutants skip sits on the `one_shot_handed` fact handler, not on an applier. The doc at `:1324-1330` is detached from its handler at `:1404`.

#### 4. Stale docs and comments

- `sessions/src/lifeline.rs:5-12`: says a later incarnation is owed only by a resume; a message, a re-host and a restart owe one too.
- `sessions/src/state.rs:49`, `aggregate.rs:302`, `daemon.proto` CloseSession: "terminal"; `SessionReopened` reopens.
- `sessions/src/upcast.rs:6-9`: "a detector that tells a payload's version from its bytes"; there is none (commit 68d304cc1).
- `daemon.proto` LaunchChild 15-16: "nothing reads them yet, and a launch that names neither is accepted"; `daemon.rs:218-223` refuses an empty or unknown axis and enforces containment.
- `daemon.proto` RecordWatchOpened: watcher `mcp:<pid>`, close key `...:close:<n>`; code mints `mcp:<uuid v7>` and keys `...:close` (`sessions/src/lib.rs:644`, `daemon-api/src/watch.rs:152`).
- `sessions/src/projects.rs:66-69` and `projects.proto` RemovalEvidence: describe a held-lock judgement; locks are gone and the code has none.
- `sessions.proto:10-11`: "lineage, the lifeline and grants arrive with the slices that need them".
- `sessions/src/daemon.rs:104-109`: garbled ("a steer from a steer, urgent or interrupt").
- `sessions/src/aggregate.rs:11`: "every refusal is message-only"; they are typed.

#### 5. Rulings cited

- 2026-11-04 S5 Q1(b): a mint owes the first incarnation: `aggregate.rs`, `lifeline.rs`.
- 2026-11-04 S5 item 8: a bind is a fact keyed `bind:<session>:<native>`: `lib.rs`.
- 2026-11-04 S5 Q2(b): minimal lineage (`depth`): `state.rs`.
- 85, 101, 115: the run tells the session its end; no inbox; resume owes: `lifeline.rs`.
- 2026-11-12 slice 2 B3: roots are UUIDv5 of resource names; `NAMESPACE` never changes: `name.rs`, `names.rs`, `projects.rs`.
- 2026-11-15: no stop latch; an explicit resume reopens: `lib.rs`, `daemon.rs`, `lifeline.rs`.
- 2026-11-18: terminal wake, one outstanding: `wake.rs`.
- 2026-11-25 P3: launch inputs on the stream; user settings as a stream: `daemon.proto`, `user-settings`.
- 2026-11-27: the session decides what a library change owes; watches recorded (P5); env templates: `context.rs`, `state.rs`, `env-template`.
- 2026-12-04: upcast, don't break: `upcast.rs` (by commit).
- 2026-12-05 D28, rule 6: handed markers: `distill-runs`, `store-migrations`.
- D12, D25, D26, D28, K1, K2, M1 to M4, S-c, S-f, ruling 37: daemon model: `daemon.rs`.
- S47, T19, s4-Q5, s4-Q9: re-host budget: `lifeline.rs`.
- S42, S54, S55: harps, project names, titles. O2, D18: removal.
- 142, S23, S25, S26, Q2, Q5, Q6, Q7, P0, D16: approvals and trust.
- OD-1, OD-3, OD-4: scheduler.

#### Which aggregate should own each fact

| Fact | Now | Should be |
|---|---|---|
| Launch (owner, plan inputs, deliveries taken) | Owner session (ChildLaunched) plus child (SessionMinted) plus run (LaunchSpec) | Launched session: one `AgentLaunched` |
| Children of X | Owner's state | Derived index |
| Run owed / ended / restart | Session, mirrored by hand | Session holds the intent; the end comes from the run through one policy |
| Message sent | Recipient session | Same |
| Message delivered (hook, feed, join) | Session for a primary, run for a child | Recipient session, one fact |
| Wake journal, watchers | Session | Watcher or daemon runtime state; not events |
| Outbox phases | Session | Client telemetry, not a domain fact |
| Hook transcript | Session | Its own transcript stream |
| Titler / distill handed, failed, retry | Session, plus the distill-run domain | The purpose run's stream |
| Loadout, context covered | Session | Run (plan); the session keeps "covered" only if it stays the decider |
| Clear requested / handed | Session, folding nothing | Session, as a real state, or the run |
| Removal intent and steps | Project | Session (a final tombstone) or a removal stream keyed by request |
| Trust verdict | Trust, on client etags | Trust, with the etag stamped by the daemon |
| Ask options, rule, excerpt | Approvals domain tables | Built by the engine adapter; approvals keeps the vocabulary |
| Deliveries an engine takes | Table in sessions | Recorded on `AgentLaunched` from the adapter |

#### 6. Coverage ledger

Read in full:
- sessions: `aggregate.rs` 1479, `lib.rs` 697, `state.rs` 440, `rejection.rs` 444, `projects.rs` 494, `daemon.rs` 367, `upcast.rs` 312, `lifeline.rs` 237, `refusal.rs` 236, `name.rs` 181, `wake.rs` 147, `context.rs` 140, `names.rs` 124, `outbox.rs` 116, `retry.rs` 95, `harp.rs` 57, `ids.rs` 56, `deliveries.rs` 46.
- approvals: `aggregate.rs` 280, `options.rs` 187, `expiry.rs` 117, `names.rs` 95, `root.rs` 95, `lib.rs` 60, `state.rs` 58; `refusal.rs` 112 and `rejection.rs` 97 with comments stripped.
- trust: all six files (comments stripped on `refusal.rs` and `rejection.rs`).
- scheduler: `lib.rs`, `aggregate.rs`, `state.rs`, `delivery.rs`, `reached.rs`; `refusal.rs` and `rejection.rs` comments stripped.
- scheduler-fixture `lib.rs`; user-settings (4 files); store-migrations (3); distill-runs (3); declared-engines `lib.rs`; isolation-axes (4); env-template `lib.rs` 637 and `dotenv.rs` 94 (lines cut at 150 columns).

Protos: `daemon.proto` and `trust.proto` in full; `sessions.proto` lines 1-160, 360-384, 474-665; `capture.proto`, `projects.proto` and `runs.proto` by outline and targeted ranges; `outbox.proto`, `names.proto`, `approvals.proto`, `settings.proto` not read beyond greps.

Tests: not read; only header greps of `aggregate.test.rs` and `wake.test.rs`, and the two small test files that came through a glob.

Outside the slice, excerpts only: `session-policies/src/lib.rs:372-460`, `daemon-board/src/lib.rs:375-405`, `daemon-api/src/watch.rs:140-170`, `daemon-application/src/watches.rs:20-75`, `owed.rs:230-245`, `rehost.rs:20-34`. Caller counts are by grep.


---

#### S17 report: wire types, client adapters, the hold

##### 1. Concept map

- **Wire**: `daemon-proto` compiles the API twice (`ctxloom.v1`, which the core speaks, and `ctxloom.v2`, which clients send) with a generated bridge. Seven domain proto crates are identical 9-line `angzarr_build::wire` wrappers.
- **Call outcome**: `daemon_ports::Called` (6 variants) is what a call came to; `run_ports::Delivery` (8 variants) is what a held record's delivery came to. Three functions map answer to `Delivery`.
- **Two gRPC clients to one listener**: `DaemonClient` (typed service plus coordinator `Handle`/`HandleSync`) and `GrpcSink` (coordinator `Handle` plus the health probe).
- **The hold** (`fact-spool`): a per-session on-disk outbox of facts, gaps and keyed commands in one ordered file, with two lock files per session. It is client-side state owned by no aggregate.
- **Liveness**: a kernel flock on `projects/<id>/locks/<harp>.lock`, probed by acquiring it. The daemon maps the probe to `session_index::State` Live/Ended/Unknown.
- **Session directory**: `home/` (engine home written at launch) and `native/` (engine history). Nothing else is written by Rust.
- **`ctxloom-ports`**: 13 unrelated port traits plus one path rule.

##### 2. Cruft items, ranked

**S17-1. The whole API exists twice (v1/v2 twins plus a bridge). VERIFIED** (protos diffed, not read line by line).
- Evidence:
  - `proto/ctxloom/v2/{daemon,library,launch,needs}.proto` is 9,329 lines against v1's 9,208. After package renaming they differ by 603 lines: the service is named `CtxloomService`, and Get-style methods answer a `*Response` wrapper.
  - `crates/core/wire/daemon-proto/build.rs:309-489` checks shape equality and generates `Lifts`.
  - `src/bridge.rs:1-118` and `src/lifting.rs:1-266` re-encode and decode every message on both ends, and rewrite refusal type URLs between `ctxloom.v1.` and `ctxloom.v2.` (`bridge.rs:80-114`).
  - `daemon-client/src/lib.rs:140-148, 178-180` uses `ClientV2` for everything except lifecycle calls, which go through a v1 `first_client`.
  - `build.rs:23-25` says the first angzarr pass's Rust output is "left unused", so v1 is compiled twice and one output is dead.
- Lesson encoded: a lint-driven rename shipped as a second package so the breaking gate stays green.
- Target shape: one API package in the tree. If a successor must be served during a window, generate it from a rename table instead of a hand-copied 9.3k-line twin.
- Deletes: about 9,200 proto lines, `bridge.rs` and `lifting.rs` (384), about 180 lines of `build.rs`, the v2 module and `EnvVar` Debug twin in `lib.rs` (about 35), and `first_client`/`lifecycle`/`unliftable` in daemon-client (about 30). Tests: `bridge.test.rs` (108).
- Rulings: owner ruling 2026-12-05 ("v2 beside an unchanged v1", commits 282f875ac, cf936538d); OD-3 (lifecycle offers the first package alone).
- Stored data: a held `HeldBody::Request.type_url` names `ctxloom.v1.*Request`; JSON `type` names (`SchemaName`) are public.
- Risk: older session MCP servers rely on package negotiation (`Packages`, `ClientRevision*` refusals). This is an owner decision.
- Test: a descriptor test asserting exactly one `ctxloom.v*` service is compiled, and a round trip of a refusal whose type URL is never rewritten.

**S17-2. Two clients and three answer mappings for one listener (D11, 11-F8, 11-F6). VERIFIED** for both mappings and the flusher; whether the daemon actually answers UNAUTHENTICATED after a restart is inferred.
- Evidence:
  - `ctxloom-compose/src/capture.rs:197-239`: `DaemonSink` is a `GrpcSink` for facts plus a fresh `DaemonClient` per held command. Same endpoint, certificate and user bearer.
  - A held `Book` command and a fact both end at the coordinator's `Handle` (`daemon-client/src/lib.rs:272-277, 860-864`; `hook-sink-grpc/src/lib.rs:119-140`).
  - Mappings: `daemon-client/src/lib.rs:345-410` on top of `called` at `517-556`; `hook-sink-grpc/src/lib.rs:174-196, 269-352`; in-process `capture.rs:114-136`.
- What really differs between the clients: the bearer kind (run bearer for a container's env-named endpoint, user bearer otherwise) and bearer scrubbing in details. Nothing else.
- Divergences:
  - UNAUTHENTICATED is `Unavailable` (stays held) in daemon-client, whose comment at `341-344` explains why it must not be final. In hook-sink it is `Refused` (`289`), which `runs-application/src/hold.rs:704-710` turns into `Fate::SetAside`. The lesson was learned in one copy; a fact flushed against a stale discovery bearer is set aside for good.
  - daemon-client reads statuses with no keys (`Infrastructure::read(code, &[])`, `393, 543`), so it can never produce `Parked` or `NoSuchSession`. Such an answer to a held Book command becomes `Unavailable`, is retried forever and blocks the queue head (`hold.rs:700-703`). Whether the daemon ever gives a command that answer is inferred.
  - DEADLINE_EXCEEDED is `TimedOut` in hook-sink and `Unreachable` then `Unavailable` in daemon-client. Both are unsettled, so this one is harmless.
- Other copies: `RpcStatus` is defined four times (`daemon-client:414`, `hook-sink-grpc:67`, `daemon-proto/bridge.rs:61`, `daemon-api-grpc:624`), `ErrorInfo` three times. Thread plus current-thread runtime plus TLS handshake per call appears three times (`daemon-client:237-264`, `hook-sink-grpc:149-172, 391-432`; reprise g278).
- The daemon health probe lives in the hook sink crate (`hook-sink-grpc:354-432`, called from `compose/daemon/mod.rs:1258`).
- Target shape: one `daemon-client` crate with one channel constructor, one `block_on` helper, one `Status -> Answer` decoder, and one pure `Answer -> Delivery` in run-ports that all three sinks call. `health` moves there.
- Deletes: most of hook-sink-grpc (about 300 of 436), `delivery_of_called` and status structs (about 110), `DaemonSink`'s split (about 40).
- Rulings: 2026-11-08 item 9, 2026-11-09 items 16-17, rulings 35-37 (https only, pinned certificate), OD-55, s4-Q14 H3.
- Stored data: none. Risk: low; the table in the hook-sink module doc is the specification.
- Test: one table test over (code, reason key, typed refusal) to `Delivery`, run against the single function, with the fact path and command path asserting the same row.

**S17-3. `Called::Unreachable` means four things; there is no "unanswered" (11-F4). VERIFIED.**
- Evidence, all in `daemon-client/src/lib.rs`: dial failed, nothing sent (`158-164`); client-side timeout on a live call (`636-638, 1053-1055, 1087-1089`); transport error mid-call (`571-578`); a server-sent UNAVAILABLE or DEADLINE_EXCEEDED (`548-550`).
- Consumers treat all four as "no daemon, retry or answer None": `daemon-api-client/src/caller.rs:60-77`, `session_client.rs:260-349`, `ctxloom-wiring/src/top.rs:111-129`.
- Target shape: `Unreachable` (nothing was sent, always retryable) versus `Unanswered` (sent, outcome unknown, retry only keyed calls and never to re-reach). A server status stays a status.
- Deletes: little code; it removes a bug class. Stored data: none.
- Test: a fake server that sleeps past the deadline; an unkeyed write is not re-sent and the daemon is not re-reached.

**S17-4. Per-RPC boilerplate across port, client and tables (L10, g27, g204). VERIFIED.**
- Counts: 118 RPCs per service. 78 come from three tables (`daemon-proto/src/lib.rs:172-281`). 38 are hand-written in both `daemon-ports/src/lib.rs:37-437` (400 lines, 29 `unserved` defaults that exist for test fakes; 8 fakes implement the trait) and `daemon-client/src/lib.rs:643-1011` (369 lines, 38 `call!` uses).
- The only per-method variance is the deadline class (read, `destroying` at 10 sites, `until`, lifecycle), streaming or not, and whether notices are returned.
- The call body is written three times: `call!` (`606-641`), `library_write_calls` (`1037-1060`) and `library_read_calls` (`1064-1094`). They already differ: `call!` hears notices, the write macro does not.
- Streams: four bespoke traits and aliases (`daemon-ports:494-531`) and four identical `next` implementations (`daemon-client:1097-1163`) sit beside the generic `EventStream<T>`/`Streaming<W,T>` (`441-447`, `1015-1034`) that already serves two RPCs.
- Target shape: one RPC table with a deadline-class column, generated from the descriptors as `v2_unary!` already is; one generic stream.
- Deletes: about 330 in daemon-ports, about 420 in daemon-client. Stored data: none. Risk: low.
- Test: a descriptor test asserting every service method has a port method and a deadline class.

**S17-5. A held fact and a held command are one thing with two shapes. VERIFIED** in slice; `run-ports/src/held.rs` read at 60-200 only.
- Evidence: `HeldFact{external_id, book, incarnation}` against `HeldCommand{key, body: Book|Request}`; `HeldBody::Book` is "as `HeldFact::book`" (`held.rs:152`). `fact-spool/src/lib.rs:379-417` has `hold` and `hold_command` as near copies (g550). `frame.rs:222-290` maps both field by field. Two sink traits (`run-ports/src/sink.rs:60-81`) carry four stub implementations answering "takes no held command" (`capture.rs:106, 155, 275`).
- `HeldBody::Request` exists because session writes have two routes (L4): a domain command book, or a service RPC. `daemon-client:280-305` dispatches on three type names by hand.
- Target shape: one held record (key, envelope, offer, stamp) and one `Outbox` sink. With one write route, `Request` goes.
- Deletes: about 60 in fact-spool, about 80 in sinks and stubs, about 40 in daemon-client.
- Stored data: `HeldRecord` changes shape and needs an upcaster under the 2026-12-04 ruling.
- Rulings: s4-Q14 H1-H3, O8 (synced before answered), commit 9c994b6b7.
- Test: hold fact, command, fact; flush through one sink; assert order and one mapping.

**S17-6. Liveness: a probe that acquires what it reads, and a file standing in for a fact (D3, 4-F1, 20-F3). VERIFIED** for the adapter and its daemon callers; the read-model consumers were not read.
- Evidence:
  - `liveness/src/lib.rs:85-100` takes `LockKind::Exclusive` to answer. During a probe, a concurrent `hold` (at once or not at all, `104-117`) is refused, and a second probe reads `Held` for a dead owner.
  - `leave` (`67-75`, commit 61e4ceb43) creates an unheld file so that "ended before anything ran" reads Ended instead of Unknown. That encodes a fact as file existence.
  - For hosted sessions the daemon process holds the lock (`ctxloom-daemon/src/serve.rs:2663-2674`), so `Held` proves the daemon lives, not the engine.
  - `LockAt` (`131-150`) ignores its `harp` argument; `hosted_terminals.rs:108-115` has an `Unheld` no-op `SessionLock`.
- If liveness were folded: the lock file remains only as a frontend's mutual exclusion (one terminal per session), taken by the holder and never probed. `Liveness`, `LockState`, `probe`, `leave`, `SessionStates::state` and the Unknown state go.
- Deletes: about 70 of 154 here, plus callers.
- Rulings: "defect 1" (run holds its lock), P5 (a run's life is its lease's), step 10 U9, ruling 94b.
- Stored data: lock files become optional.
- Risk: a frontend killed with SIGKILL needs lease expiry to read Ended.
- Test: fold lease opened then ended to Ended with no lock file present; two concurrent state reads never refuse a launch.

**S17-7. The hold's upcasters transform nothing. VERIFIED** against `held.proto`.
- Evidence: `fact-spool/src/frame.rs:45-205` holds frozen `HeldFactV1`, `HeldCommandV1`, `HeldRecordV0`, `HeldRecordV1`, two `From` impls and a tidemark registry. Revision 0 and 1 are strict wire subsets of the current `HeldRecord` (same tags; a oneof arm and one string field added), so decoding the current message yields exactly what the chain produces.
- The magic byte does real work in the other direction: it stops an old binary from setting a newer record aside as corruption (`lib.rs:266-280`).
- Target shape: keep the format byte and the "legacy, rewrite" flag; drop the frozen types until a change is not wire-compatible.
- Deletes: about 150 production lines; the frame tests reading old shapes stay as decode tests.
- Rulings: 2026-12-04 "upcast, don't break", which says the point is to exercise tidemark. This is the owner's call.
- Stored data: none.

**S17-8. Lock-file reaping protocol (20-F5). VERIFIED.**
- Evidence: `fact-spool/src/lib.rs:210` drops the temporary flush guard before the `remove` runs, so the module doc's "each only while holding its lock" (`16-19`) is false. `reap` is called from six sites and exists only so lock files "do not pile up".
- `count`, `holds_command`, `discard` and `survey` each re-implement read-or-absent plus scan (g299, g607).
- Target shape: lock files are never unlinked inline; the daemon's start sweep removes orphans. One `scanned(path)` helper.
- Deletes: about 60. Stored data: none.
- Test: two takers on an empty root; exactly one gets `Some`.

**S17-9. session-files: Go-era layout and three ports on one struct. VERIFIED** for the adapter; no writers found by grep for the listed members.
- Evidence: `session-files/src/lib.rs:36-44` lists `EPHEMERAL = home, locks, work, scratch` and `SIDECAR = session.yaml`. Rust writes only `home/*` (`run-launcher/src/home.rs:72-102, 293`; `run-application/src/credential.rs:183`) and the engine writes `native/`. Locks moved beside the sessions (79e29cf3c) and worktrees live elsewhere.
- Files that duplicate facts: `last_active` (mtime of `native/`, `150-156`) duplicates the timeline's activity; `exists` (`201-207`, "defect 3") uses the directory as a harp claim beside the store's name claim.
- Three near-identical walkers (`newest_under`, `files_under`, `every_file`; g464); a five-times-repeated `io` closure and mkdir (g114, g165, g241).
- Target shape: a `SessionHome` writer port (write, seed, link) and a `SessionDisk` measure port; one walker.
- Deletes: about 90. Stored data: none.
- Rulings: 87a, 94b, 80, 112, 113, 167.

**S17-10. Diagnostics cross the wire as flattened string pairs and are re-typed by guessing (g182). VERIFIED.**
- Evidence: `daemon-ports/src/lib.rs:745-789` and `runs/src/rejection.rs:60-118` are two copies. They have drifted: the runs copy has no `Arg::Uint`. Both infer integers from "canonical digits" and nesting from dotted names.
- Target shape: one wire `Diagnostic{code, args: typed, nested}` message (`v1::Notice` is nearly it) with one decoder in `coded-diagnostic`.
- Deletes: about 90.
- Stored data: `Run.end_code` and its arg pairs in run events (`daemon-api/src/shown.rs:129`) would need an upcaster.

**S17-11. `ctxloom-ports` is a grab-bag. VERIFIED.**
- Contents: `ContentRepo`, `UserFiles`, `Executables`, `GitIdentity`, `ForeignWorktrees`, `ExportedVars`, `ConfigFiles`, `Scaffold`, `Editor`, `CompanionProbe`, `ProjectCache`, `Operations`, `LibraryScanner`. That is 13 traits over library content, config, git, the editor, init and the cache, with 21 dependent crates.
- It also holds a rule: `is_plain_relative` (`lib.rs:444-478`, 11 outside callers; D14c, L3).
- Two ways to write a tree: `ContentRepo::{apply, claim, remove_bundle, move_into}` (non-atomic, still called at 14 sites in `library-application/src/write/*`) beside the compare-and-swap `Operations` (L5).
- Target shape: `library-ports` (content, operations, scanner, config) and `host-ports` (editor, executables, git identity, worktrees, probe); one `RelPath` type in a domain value crate; tree writes go through `Operations` only.
- Deletes: about 40 here; mostly a move.

**S17-12. Well-known-type twins. VERIFIED.**
- Evidence: `daemon_proto::google::protobuf::{Any, Timestamp}` against `prost_types`; `wkt.rs` is 368 hand-written lines of JSON mapping. `Any` is copied field by field at `daemon-client:366-369` and `hook-sink-grpc:334-337`. `Called::Refused` holds the prost one, `Delivery::Unaccepted` the other.
- `build.rs:149-214` patches pbjson's generated source by string replacement. `build.rs:491-612` is a hand-rolled protobuf reader for one extension.
- Target shape: one `Any` in ports. Evaluating `pbjson-types` was not done.
- Rulings: 146, OQ-21, OQ-11.

##### 3. Dead code and one-caller list

- `daemon-proto/src/names.rs:18 with_unresolved_names`: zero callers outside its own test (55 lines).
- `daemon-proto/src/lib.rs:417 mod angzarr_v1 {}`: an empty extern-path target.
- `daemon-proto/src/lib.rs:407 descriptors()`: test callers only.
- `daemon-client/src/lib.rs:426 warnings_in`, `459 notices_in`, `517 called`: `pub` with no outside caller; the first two are one body (g789).
- `daemon-client/src/lib.rs:440-454 ServedBy`/`served_by`: no production caller found.
- `daemon-ports/src/lib.rs:534-539 HANDLE`, `HANDLE_SYNC`: used only by the trait defaults.
- `session-files/src/lib.rs:222 SessionRecords::append`: no production caller.
- `fact-spool/src/lib.rs:124 Spool::bounded`: test seam only. `:110 waiting`: one caller.
- `liveness/src/lib.rs:147`: `LockAt::hold` ignores its `harp` argument.
- `DaemonApi::get_run`: one caller, the server handler.
- `redeliver_context` beside `deliver_hook_context` ("the lean hook RPC, all in one call"): the older one is kept for `session_client.rs:245` and an internal call at `daemon-api/src/hook_context.rs:77`.

##### 4. Stale docs and comments

- `hook-sink-grpc/src/lib.rs:1-2`: says a client of "the run process's" Handle; it dials the daemon, or a container's env-named endpoint.
- `liveness/src/lib.rs:5-7`: says the lock is "INSIDE the session directory"; `:53-55` and `session_ports::lock_path` put it beside the sessions. `:1-2` cites the Go `sessionlock` on release/0.7.
- `daemon-proto/src/lib.rs:1-2`: "one versioned package"; there are two. `Cargo.toml` description says the same.
- `daemon-proto/build.rs:64`: "the five" files; seven are compiled.
- `daemon-ports/src/lib.rs:15-19`: "A domain WRITE is not a method of the service"; `SendMessage`, `CloseSession`, `StopSession` and `AnswerApproval` are. `:36`: "the ones not served yet are not here".
- `fact-spool/src/lib.rs:16-19`: "each only while holding its lock"; false for the flush lock (`:210`).
- `fact-spool/src/frame.rs:38-40`: `LEGACY_FORMAT` is documented as "written before commands" but is used as the floor of all formats.
- `session-files/src/lib.rs:8-11, 36-41`: Go's ephemeral members and sidecar.
- `run-ports/src/sink.rs:27`: `Unavailable` is documented as "no credential"; hook-sink maps that case to `Refused`.
- `daemon-api/src/destroy.rs:371` (outside the slice): tests for `transcripts/`, though ruling 87a says there is no transcript file.

##### 5. Rulings cited in this slice

- 2026-12-05: v2 beside an unchanged v1; clients send v2. `daemon-proto/lib.rs:18-20`, `bridge.rs:1-11`, `build.rs:37-41`.
- 2026-12-04: stored data gets tidemark upcasters. `frame.rs`, the `stored-data-upcasters.md` fragment.
- OD-55: warnings ride every answer's metadata. `daemon-client:9-12`, `daemon-proto/lib.rs:115-121`.
- OD-3: lifecycle calls offer the first package alone. `daemon-client:173-177`.
- 2026-11-18: one `Caller` at field 98 on every request, filled by the transport. `daemon-proto/lib.rs:283-290`, `daemon-client:46-49`.
- 2026-11-17: library read notices ride in metadata. `daemon-proto/lib.rs:146-154`.
- 2026-11-14: an unresolved name prints as `null`. `names.rs` (now uncalled).
- Rulings 146, OQ-21, OQ-11, OQ-1: proto3 JSON with proto field names kept.
- Ruling 132: the protos are the daemon's drafts.
- Rulings 35-37, 2026-11-08 item 9, 2026-11-09 items 16-17: https only, pinned certificate, bearer. hook-sink module doc.
- s4-Q14 H1-H3, H-Q1(b), O8, M8: the hold's file, never a silent drop, synced, modes. fact-spool.
- 2026-12-04 (two): the statusline counts the outbox from disk (`ctxloom-wiring/src/sessions.rs`); readiness goes NOT_SERVING on drain (`compose/daemon/mod.rs`).
- Rulings 87a, 94b, 80, 112: session-files; 112 also at `ctxloom-ports:147`.
- 2026-11-12: executability comes from the skill sidecar. `ctxloom-ports:121`.
- 2026-11-27 and 2026-12-06: project `.env` and `${file:}` secrets. `ctxloom-ports:256-276`.
- M5, M7, S11, S14, S16, T16, D12, U2-U5: daemon-ports method docs.
- 2026-12-03: the container verbs' table. `daemon-proto/lib.rs:205`.

##### 6. Coverage ledger

Read in full (production):
- `daemon-client/src/lib.rs` (1167)
- `hook-sink-grpc/src/lib.rs` (436)
- `fact-spool/src/lib.rs` (701), `frame.rs` (406)
- `liveness/src/lib.rs` (154)
- `session-files/src/lib.rs` (371), `error.rs` (73)
- `daemon-proto/build.rs` (612), `src/lib.rs` (437), `bridge.rs` (118), `lifting.rs` (266), `names.rs` (55), `packages.rs` (132), `wkt.rs` (368)
- the seven small wire crates, `build.rs` and `lib.rs` each (about 200 in total)
- `daemon-ports/src/lib.rs` (829)
- `ctxloom-ports/src/lib.rs` (482), `operation.rs` (174), `scan.rs` (48)

Not read or partial:
- No test file in the slice was read. Pinned oddities in tests are therefore not covered.
- Protos: `held.proto` read; the v1/v2 `daemon.proto` pair only diffed; other protos not read.
- Outside the slice, read in part to confirm paths: `run-ports/src/sink.rs` (full), `held.rs` (60-200), `infrastructure.rs` (`read` only), `ctxloom-compose/src/capture.rs` (90-290), `runs-application/src/hold.rs` (640-720), `ctxloom-daemon/src/serve.rs` (2440-2475, 2655-2685), `daemon-api-client/src/caller.rs` (40-100), `runs/src/rejection.rs` (60-125).
- Caller counts come from grep, not from reading the callers.
- Nothing was built, run, edited or written.


---

#### S18 report: client-side daemon machinery (`ctxloom-compose/src/daemon/`) and `ctxloom-wiring`

##### 1. Concept map

- **Instance**: one daemon per OS account = a flock, a discovery record and two pid files; today held by the supervisor only (T7).
- **Reach**: turn "a home" into "a callable daemon"; should be one state machine, is about nine entry points.
- **Daemon state**: one fact (absent / starting / serving / draining / stalled) in five vocabularies.
- **Compatibility**: "may this client use this daemon"; decided six ways.
- **Home**: data dir versus account dir versus the caller's HOME; three resolvers.
- **Caller context**: cwd, env, temp and user home of whoever asks; `Wiring` plays process, daemon and per-call caller.
- **Supervisor**: a pure restart/wedge machine (`supervise.rs`) plus pid signalling.
- **Hold flush**: the algorithm is `runs_application::Flush` (one); `flush.rs` is triggers, sinks, a latch and notices.
- **Command context**: missing; four process statics and about 26 `Wiring::new` calls stand in for it.

##### 2. Cruft items

**S18-1. Reaching the daemon is nine entry points over one state machine. VERIFIED** (reach/ensure/wait and every caller in the slice; `hook_library.rs` and `capture.rs` read at the cited lines only.)

Actual machine, `Reach::reach` (`crates/root/compose/ctxloom-compose/src/daemon/mod.rs:767-821`):

```
P1 serving_here: record -> health(1s) [+GetDaemon if Warming] == Ready, home == mine
   | DaemonNewer / DaemonOtherHome -> Declined
   found -> reconcile: Same|Permitted -> flush once -> DAEMON
                       Stopped -> poll live() every 20ms up to 8s -> fall through
                       Call error -> fall through;  busy -> Declined
ensure_by (:1547): P2 callable_health again
   Ready -> return
   Down  -> give-up record? GaveUp : spawn `daemon supervise` detached
   Warming|Stalled -> on_holder = true
   wait_for_daemon (:1941) loop:
       probe Ready -> Serving
       lost_lock && Down -> holder_left: take flock(0)
            held -> keep waiting;  free+give-up -> GaveUp;  free -> spawn (lock held) 
       !lost_lock && child exited: code 48 -> lost_lock = true; else Died(log tail)
       deadline -> TimedOut(phase);  note once;  sleep(backoff)
P3 serving_here again -> flush -> DAEMON (no reconcile)
   | None -> WaitExpired / GaveUp / Exited / NotStarted
```

- Evidence, the other entry points:
  - `started` + `reconciled` (`crates/root/lib/ctxloom-wiring/src/daemon/cli.rs:660-696`, `mod.rs:481-516`) [10b-F5].
  - `hook_daemon`, `hook_daemon_unprobed`, `hook_daemon_serving` (`mod.rs:1360-1393`) and `HookDaemons::reach` (`hook_library.rs:82-104`).
  - `Reach::serving` with `serving_patiently` (`mod.rs:585-596, 759-765`); `flush_holds` (`flush.rs:70`).
  - The supervisor's `seen` (`supervise_run.rs:71-83`) and `not_serving` (`cli.rs:268-281`).
- Predicates for "is one there": `listens`, `health`, `health_within`, `callable_health`, `live`, `ready`, `live_patiently`, `serving`, `serving_here`, `serving_patiently`, `serving_by`, `silent_holder`, `supervisor()`.
- Added to D12/T16:
  - **P3 skips reconcile.** A daemon of another stamp that won the lock during the wait is used unreconciled (`mod.rs:801-802`; same in `cli.rs:675`).
  - **"Who spawns" is arbitrated two ways.** First spawn: everyone spawns and the loser exits 48. Replacement: the client takes the flock, then spawns (`holder_left`, `mod.rs:1861-1876`).
  - **Probes take the exclusive flock.** `silent_holder`, `supervisor()`, `holder_left` and `lifeline_cut` all do, so two concurrent probers read each other as "held". This widens 10a-F2 (same class as T2).
  - **Blocking in the stop wait.** The 20 ms `Stopped` poll runs a blocking 1 s health probe inside an `async fn` (`mod.rs:789-793`).
- Target: `async fn reach(policy: Start | NeverStart, deadline) -> Daemon | Absent | Unanswered{phase, died}` (plus `Declined` for other-home, newer, gave-up, skew).
  - One `observe()` reads the lock (non-taking probe), the record, and one RPC returning liveness, readiness and phase.
  - State derives from the lock, never from the child's exit code.
  - It is spawn-if-lock-free; `Died` means "my child exited, lock free, nothing serving".
- Owner: `daemon-api-client` (core/application), which already holds `Backoff`, `reconcile` and the `Daemons` consumer. Ports: instance (lock + record), probe, spawner, clock. Compose keeps only the detached-spawn constructor. `wait_for_daemon` is already closure-injected, so the move is mechanical.
- Deletes: `serving*` ×4, `live_patiently`, `PATIENT_*`, `callable`/`says_draining`, `hook_daemon*` ×3, `HookDaemons` trust latch, `started`, `reconciled`, `Holder`, `holder_left`, `spawn_waits_on`, `SessionReach::off_the_workers`. About 450 production lines; roughly 600 of `mod.test.rs`'s 1,461 lines exercise these (line count INFERRED from names).
- Rulings: 2026-11-18 daemon-cluster cap (`mod.rs:523`), S16 hook bound, M11 (the lock says nothing of health), OD-3. Stored data: none. Risk: medium (start races); the gherkin daemon suite is the net.
- Test: fake instance, probe and spawner; script `[Absent, Starting×3, Ready]` and assert one spawn and `Daemon`. Script `Starting` forever and assert `Unanswered(Warming)` at the deadline with the future yielding (run under `tokio::time::pause`).

**S18-2. Exit class 48 is a signal, and at the supervised tier it is a dead and wrong class. VERIFIED** (local-instance read in a rust-support worktree copy, not the pinned checkout.)

- Evidence:
  - `supervise.rs:71-77` (`classify`) maps a server's exit 48 to `Exited::Held`, then `Ended::Held`.
  - `supervise_run.rs:310` then exits the supervisor as `DaemonInstanceHeld` while it holds the lock itself.
  - A `--supervised` server calls `attend_instance`, which never returns `Held` (local-instance `lib.rs:189-201`). So the `Unheld::Held` arm in `ctxloom-daemon/src/serve.rs:129-135` is unreachable.
  - Any REFUSED exit of the server therefore ends supervision as "lost the lock". The client then finds the lock free and respawns until `daemon_wait`. This is 10b-F1, one tier down.
- Target: the lock is the only "held" fact; exit codes mean clean or crash.
- Deletes: `Exited::Held`, `Ended::Held`, `spawn_waits_on`, the dead serve arm. About 40 lines.
- Rulings: 2026-11-18 cap. Stored data: none. Risk: low.
- Test: a server exiting 48 under `supervise::run` is `Crashed`, never `Ended::Held`.

**S18-3. Two process models for the server; pid files as a second liveness truth. VERIFIED for wiring; INFERRED for the server's side beyond `serve.rs:100-150`.**

- Evidence:
  - `Pace.supervised` (`mod.rs:49-51`) selects `attend_instance` versus `take_instance` (`files.rs:160-184`).
  - Production only ever spawns `supervise` (`mod.rs:1632`). Standalone `daemon serve` is started by tests only (grep: `daemon.test.rs`, `gherkin_daemon.test.rs`).
  - `supervisor.pid` and `server.pid` are read by `supervisor()` as "pid file plus anyone holds the lock" (`files.rs:216-219`) [10a-F2].
  - "Wait a grace, kill by pid, wait until gone" exists twice: `stalled::end` (`stalled.rs:46-73`) and `supervise::end`/`gone` (`supervise.rs:396-425`). `ended_supervisor` bends the first with an inverted `stalled` predicate (`cli.rs:354-366`).
  - Two wedge judges with equal 10 s graces kill the same pid: `Watch::judged` and `not_serving` [11-F3].
  - `pid.rs` shells out to `kill` and `ps`.
- Could supervisor and server be one process model: yes for the lock, no for the process.
  - Restart after abort or stack overflow, and the wedge kill, need a parent.
  - The server should inherit the locked descriptor (the T7 fix), so `--supervised`, `attend_instance` and `Instance{_locked: None}` go and standalone serve is the same code.
  - The supervisor's pid belongs in the instance record written under the lock, replacing both pid files and the lock-probe heuristic.
- Deletes: about 120 lines here, plus the rust-support `attend` path.
- Rulings: D14c (pid killed unverified, 2026-12-04), 2026-12-03/04 supervisor units U1/U2, 2026-12-05 home config before every start. Stored data: pid files go and the discovery record gains a field (tidemark step). Risk: medium.
- Test: T7's own test, plus "`daemon serve` started directly and under supervise hold the same flock".

**S18-4. "May this client use this daemon" is decided six ways. VERIFIED** (`client.rs:1-215` and `hold.rs:421-426` read.)

- Evidence:
  - Stamp equality, else stop-if-idle: `reconcile` (`daemon-api-client/src/client.rs:56-70`).
  - Offer versus `accepts`: `reconcile_session` (`:115-142`).
  - Stamp ordering: `command_flushes` (`runs-application/src/hold.rs:424`, surfaced as `Flushed::Older`).
  - Per-call header admission on the daemon.
  - Give-up record stamp versus the process-static `BUILD` (`mod.rs:409-441`).
  - Discovery format `DaemonNewer` (`files.rs:351-369`).
  - Hooks do none of the client-side checks.
- Missing concept: admission (offer/accepts) is the compatibility rule. The stamp answers only "may I replace an idle daemon with my newer build".
- Target: `admit(daemon, offer, own_stamp) -> Use | ReplaceIfIdle | Refuse`, called inside reach's `Ready` arm for every client kind.
- Deletes: `never_stops` forks, `reconciled`, `Flushed::Older`. About 80 lines.
- Rulings: M3 (2026-11-12), OD-3, OD-61/62, O3/O4 (2026-12-04), A1-A5 (admission headers). Changing a command's reconcile to accept-based needs an owner ruling. Stored data: none.
- Test: a table over (stamps, offer, accepts, hosting) asserting CLI, MCP, hook and flush get the same verdict.

**S18-5. Home has three resolvers and `Wiring` has four roles. VERIFIED.**

- Evidence:
  - Client: `ctxloom-compose/src/lib.rs:265-274`. Daemon: `daemon_home` (`mod.rs:307-311`). Test-support `account_home` is a third rule (`mod.rs:281-294`).
  - Added to D6: `spawn_daemon` sets cwd and the log from the client's home (`mod.rs:1688-1698`). With HOME moved, the daemon's stderr log and a freshly made 0700 directory land in a home the daemon does not serve.
  - `ctxloom-daemon/src/serve.rs:616` builds `DaemonFiles::new(fs, home)` with the lock under home rather than the account directory (use INFERRED).
  - `Wiring` constructions: `new`; `at + with_user_home(account)` twice (`supervise_run.rs:262-269`, `ctxloom-daemon/src/lib.rs:169-177`); `caller_wiring` (`mod.rs:2057`); `project_resolver`.
  - `project_resolver` is a fifth "caller's environment" construction: it filters `CTXLOOM_ROOT` by exact `OsStr`, where `caller_env` compares by flavor key (`mod.rs:1205-1215` versus `:2019-2023`) [adds to 1-F6].
  - `ConfigFilesFs::new` has four builders (`home_config.rs:19`, `library_build.rs:92`, `setup.rs:42`, `ctxloom-daemon/src/places.rs:144`).
- Target: `Home { data_dir, account_dir }` resolved once by one function both programs call. The client passes the resolved `data_dir` to the spawn explicitly. `CallerContext { cwd, env, temp, user_home }` is a separate type from `Home`.
- Deletes: about 90 lines; `DaemonOtherHome` remains only for two real homes.
- Rulings: M4 (one daemon per OS user), D-N45 (daemon env), ruling 112 (`CTXLOOM_DATA_DIR`), 2026-11-27 (no seal key crosses). Stored data: none. Risk: low.
- Test: with HOME moved and no `CTXLOOM_DATA_DIR`, `client_home(env) == daemon_home(env_the_spawn_passes)`.

**S18-6. No command context: four statics, about 26 `Wiring::new`, a runtime and a full reach per call. VERIFIED.**

- Evidence:
  - Statics: `FLUSHED_ON_THE_WAY_IN` and `SAID` (`flush.rs:216, 249`), `HEARD` (`heard.rs:25`), `NOTE_FORMAT` and `BUILD` (`mod.rs:1808, 409`).
  - `DaemonServed::wiring()` runs per RPC (`ctxloom-wiring/src/library.rs:133`), then `library_client` re-registers the project, `answered` builds a fresh runtime (`mod.rs:375`) and `Reach::reach` re-runs P1 and reconcile.
  - Ten client constructors differ only in scope: `client`, `client_reaching`, `client_for`, `client_through`, `library_client`, `preview_client`, `home_client`, `child_caller`, `approvals_caller`, `caller_in_project` (`mod.rs:880-1170`).
  - Thirteen hand-written forwarders beside the two macros (`library.rs:224-436`, about 130 lines) and four more in `isolation.rs:68-140`.
- Target: `CommandContext { home, caller, stamp, reach (one cached channel), notes }` built once in `Commands::run`. One `client(Scope::{Project(Minting), Home, Anywhere})`. Forwarders generated from one table.
- Deletes: about 350 lines. Rulings: OD-52/54/55 (warnings heard once), s4-Q14/H3 (flush once a process), 2026-11-14 (a dry run never mints). Stored data: none. Risk: low.
- Test: a counting probe; one `ctxloom bundle list` performs exactly one observe and one registration.

**S18-7. `flush.rs` is triggers and wording around the one `Flush`. VERIFIED** (`runs-application` `Flush` body not read.)

- Evidence:
  - `FLUSH_BOUND` (5 s) is sized by "one thread and one TLS handshake per fact" (`flush.rs:38-47`), which is the transport's cost, not the flush's [11-F6].
  - `StartFlush` is a daemon-side adapter in the client module (`flush.rs:115-168`), the one named exception to "the daemon reads no hold".
  - English reason strings are built in a root crate inside Diagnostic args (`why_set_aside` `:324-348`, `held_flushed` `:176-196`, both marked PROPOSAL).
  - 60 lines of Display/Error/Diagnostic boilerplate (`:430-495`).
- Target: notices become coded diagnostics derived on `SessionFlush`/`Left` in runs-application. Delivery uses one channel per reach, so the bound is a plain deadline. `flush.rs` keeps `on_the_way_in` and the two sink constructors, about 80 lines.
- Deletes: about 300 lines.
- Rulings: 2026-11-21 (`FLUSH_BOUND` five seconds, pinned by two tests), H-Q5 revised (client pushes), OD-59(2) (`StartFlush` allowed), H3 (never a silent drop). Stored data: none.
- Test: a ten-fact hold over one cached channel opens one connection.

**S18-8. `ctxloom-wiring` is not only composition. VERIFIED.**

By role, of 4,959 production lines:
- A driving adapter: `daemon/cli.rs` (781; clap verbs, six `Render` types, DRAFT English) and `test_commands.rs` (446).
- An application state machine: `supervise.rs` (429, pure and well shaped) with `stalled.rs`.
- Rules:
  - `commands.rs:386-417` (`answering`) keys output mode on noun/verb strings; `:505-512` decides that a `run` dry run is the library's.
  - `InitPulls` pulls dependencies in the CLI (`:49-56`) [11-F7, L5]; `wired()` builds `Deps`, `Library` and `Setup` in the client.
  - `library.rs:86` `minting(noun == "run")`; `library.rs:366-376` `bind_project` writes client-side (L5).
  - `sessions.rs:62-157` `TopAnswering` renders result words ("closed" / "already closed") and parses delivery (D14b's fifth site); `:167` `user_login` reads the trust actor from `USER` (L4 family).
  - `sessions.rs:419-423` decides "an endpoint in the environment means never spawn, never hold", a rule also computed in `hook_library.rs`.
  - `top.rs:76-93, 113-119` holds scope rules (D14b).
  - `mcp.rs:118` calls `engine_claude::messaging_wake`, and `test_commands.rs:432-433` names both engines (L6).
- `routing.rs` is honest (derived from declared nouns), but `run_noun` re-dispatches on literal nouns afterwards, so `Route` is half a router and `Owners::declared()` rebuilds every clap tree per run.
- Target: `daemon-cli` (driving), `daemon-supervisor` (application), rules to their owners. Wiring keeps `Commands` and port impls, about 1,500 lines. Stored data: none.
- Test: an arch-lint entry: `ctxloom-wiring` names no `engine_*` crate and no `clap::Subcommand`.

**S18-9. Daemon state in five vocabularies. VERIFIED.** `Health` (4), client `Phase` (`mod.rs:1750-1778`), supervisor `Phase` and `Seen` (`supervise.rs:81-94`), wire `daemon::Phase` and `daemon::Health`, and `cli.rs` `phase_word`. Each "health plus `GetDaemon` when warming" pair costs two TLS connections (`callable_health`, `seen`). Target: one `DaemonState` from one RPC. Deletes about 70 lines.

##### 3. Dead code and one-caller list

- `mod.rs:1327` `ready`: one caller, a test (`bin/ctxloom/src/daemon.test.rs:2814`).
- `drain.rs:21` `epoch_seconds`: no caller found.
- `cli.rs:118` `DaemonVerb::Ensure` (with `ensured`): tests only.
- `cli.rs` `Resolve`: tests only.
- `mod.rs:1572` `Health::Ready` arm: unreachable (returned at `:1559`).
- `mod.rs:1762` `Phase::of(Ready)`: unreachable in use.
- `sessions.rs:220-228` `session()`: pass-through to `session_on_use_cases`.
- `sessions.rs:262` `let _ = err;` (also in `top`): unused parameters.
- `supervise.rs` `Exited::Held`/`Ended::Held`: see S18-2.
- `files.rs:92` `DaemonFiles::new`: one caller (`serve.rs:616`).
- `mod.rs:1096` `resolved_parent`: one caller.
- `flush.rs:79` `flush_to`: thin wrapper.
- `commands.rs:455-468`: `take_said`/`take_heard` drained twice per run (`pending_with`, then again).
- Boilerplate: 14 Display/Error/Diagnostic impls in the slice, about 150 lines a derive would cover.

##### 4. Stale docs and comments

- `mod.rs:1-11`: lists `serve|status|stop|resolve` and "a client spawns it (`ensure`)"; clients spawn `supervise`, and `start`/`ensure` exist.
- `mod.rs:1670-1673`: "the daemon admits a client of its own version"; `:836-838` says the daemon never judges by stamp (admission by offer).
- `mod.rs:1045-1047`: `library_client`'s doc sits on `profile_loadout`.
- `files.rs:3`: "the stop request and the log"; there is no stop-request file.
- `library.rs:185-190`: the Edit doc sits on `confirm`.
- `sessions.rs:335`: "which `Commands::session` closes after"; nothing closes.
- `docs/architecture.md:261`: "`CRASH_CAP` crashes within `CRASH_WINDOW`"; the code counts crashes with no `HEALTHY_RESET` between (commit baa175b6e).
- `cli.rs:126`: the noun doc omits `start` and `supervise`.
- `lib.rs:36`, `:106`: "this crate's `ctxloom daemon stop`'s" messages; it also holds `RootOverridden`.
- `mod.rs:155` `SPAWN_WAIT` "a client waits"; only hooks use it, commands wait `CTXLOOM_DAEMON_WAIT`.

##### 5. Rulings cited

- D14c, 2026-12-04: kill by pid, identity unverified (`pid.rs`, `stalled.rs`, `cli.rs:571`).
- 2026-12-03/04: thin supervisor U1/U2 (`supervise.rs`).
- 2026-12-05: home config read before start (`serve.rs:104`).
- 2026-11-18: wait cap on a dead spawn; caller identity carried on every request (`mod.rs:523, 835, 855`).
- M3 / 2026-11-12: stamp reconcile.
- OD-3: MCP never stops a daemon.
- OD-52/54/55: warnings heard from answers.
- OD-59(2): `StartFlush`.
- s4-Q14 / H3 / H-Q5: hold flush on the way in.
- 2026-11-21: `FLUSH_BOUND`; one `DaemonList` schema.
- M4, D-N45: daemon home and env.
- 2026-11-27: no seal key crosses; harness spawn guard.
- 2026-11-14: a dry run never mints.
- 2026-11-29: `RootOverridden`.
- 2026-11-30: `approvals_caller` anywhere.
- 2026-11-25: launch inputs ride the event.
- 2026-11-19: runtime parks on the blocking pool; ack after flush.
- 2026-12-04: statusline counts the spool; draining reads NOT_SERVING.
- Rulings 112, 114, 128, 146, 152, 168.
- s4-Q13: hidden daemon child verbs gone.

##### 6. Coverage ledger

Read in full:
- `ctxloom-compose/src/daemon/` (3,462): `mod.rs` 2,069; `files.rs` 602; `flush.rs` 495; `giveup.rs` 95; `runtime.rs` 67; `heard.rs` 59; `home_config.rs` 43; `drain.rs` 32.
- `ctxloom-wiring/src` (4,959 production lines; the 7,900 in the brief counts tests): `daemon/cli.rs` 781; `commands.rs` 547; `sessions.rs` 530; `library.rs` 464; `test_commands.rs` 446; `daemon/supervise.rs` 429; `daemon/supervise_run.rs` 328; `interview.rs` 264; `top.rs` 225; `mcp.rs` 189; `isolation.rs` 177; `daemon/watch.rs` 166; `lib.rs` 114; `routing.rs` 89; `daemon/stalled.rs` 75; `daemon/stop_error.rs` 59; `daemon/pid.rs` 32; `keys.rs` 31; `daemon/mod.rs` 13.

Not read:
- No `*.test.rs` file in either crate; test claims come from grep and the review.
- `locales/en-US/messages.ftl`.
- The reprise JSON was not queried per group.

Followed outside the slice, partially:
- `ctxloom-compose/src/lib.rs:215-390`; `hook_library.rs:40-135`; `capture.rs:395-540`.
- `ctxloom-daemon/src/serve.rs:100-150, 608-620, 2501-2512` and `lib.rs:155-177`.
- `daemon-api-client/src/client.rs:1-215`; `runs-application/src/hold.rs:405-440`.
- rust-support `local-instance` `attend_instance` and `silent_holder`.


---

### S11 report: library "read model" (config half) and library-tree

#### 1. Concept map

- **Config** (`config/*`): a pure pipeline with no events and no I/O. Per file: text, YAML, generation upcast (7 to 11, tidemark), schema judge. Then ply layers, then the derived default layer, then the `#engine`/`#env` overlays, giving `Evaluated`. `engines.rs` reads an agent's `Effective` and `Drive` from it.
- **Content** (`model`, `catalog`, `compose`, `builtin`, `companion`): parsed bundles as values, a `Catalog` with lookups, and select/dedupe/bookend/assemble into a context `Package`. Also pure.
- So `read-model/library` is two pure domain libraries (config; content and composition) plus presentation (`typed.rs`, `show.rs`). It folds nothing (L2).
- **library-tree aggregate**: one stream per tree (`projects/{p}/checkouts/{c}/library`, or the home's, rooted on its harp). It owns:
  - the listing (`TreeObserved`, which also carries changed files' bytes);
  - write intents (`ChangeIntended`, `StepApplied`, `ChangeFailed`, `IntentSuperseded`);
  - trash slots, foreign-file records, `TreeInstalled`, `BundleExported`.
- Tree commands are judged on caller-supplied `Evidence` plus the record's copy of the listing. The disk is judged again by content-fs.

#### 2. Cruft items

**S11-1. One config resolver; today there are four entry paths (D5).** VERIFIED for `from_texts`, `load` 60-330 and `home_config.rs`; INFERRED for `project_maps.rs` beyond its call at :62.
- Evidence: the four paths are
  1. the run's loader, `crates/core/application/library-application/src/config.rs:67-152`, `judge_layer` 173-257;
  2. `from_texts`, `crates/core/read-model/library/src/config/evaluated.rs:381-397`, called from `auth-application/src/lib.rs:176` (doctor and AuthStatus);
  3. the daemon's `ctxloom-compose/src/daemon/home_config.rs:10-27`, which calls the loader with `&[]` environ and default flags, so `CTXLOOM_CONFIG__DAEMON__DRAIN_TIMEOUT` moves `config show` and not the daemon;
  4. `config/isolation.rs:38,88` `maps_of`/`wsl_distro_of`, which re-parse the home text, swallow read errors (`.ok()??`) and skip the schema.
- What `from_texts` skips: schema judging, the trust strip, home-only keys, env, `--config-set`, `check_variants`. Its layers are named `layer-0`/`layer-1`, so `is_default()` works but no layer is `home` or `project`.
- The layering rules live in the application crate, not beside the schema. `Ingredients::intake`'s `held` filter (`intake.rs:88-92`) is the designed hook for the trust strip; both callers pass a no-op (`config.rs:113,268`) and strip beforehand.
- `load` builds three `Evaluated` (files, +env, +flags), each two graphs, plus a fourth intake for errors, only to attribute schema violations to a layer.
- Layers as they should be stated once, lowest first:
  - per file: read, upcast to generation 11, refuse `auth: {env: [...]}`, schema-validate, secret-literal check;
  - project file only: refuse `HOME_ONLY`; if untrusted, `strip_project_only` (command, `session_home: host`, every `env`, `auth.*.file`) into `held_back`;
  - then `default` (derived from what is said plus `Declared`), `home`, `project`, `env` (`CTXLOOM_CONFIG__`), `--config-set`;
  - per-call top layers: `--engine`, `(engine)`, `agent write`.
- Target shape, in a pure `config` domain crate:
  ```rust
  pub struct Inputs<'a> { pub home: Option<&'a LayerText>, pub project: Option<&'a LayerText>,
      pub environ: &'a [(String, String)], pub config_set: &'a [String],
      pub project_trusted: bool, pub degraded: bool }
  pub fn resolve(inputs: &Inputs<'_>, declared: &Declared) -> Result<Resolved, ConfigError>;
  // Resolved { evaluated: Evaluated, held_back: Vec<HeldBack>, notices: Vec<ConfigNotice> }
  ```
  Run, doctor, AuthStatus, `config show` and the daemon (`project: None`) all call it. `maps_of`/`wsl_distro_of` become typed reads of `Resolved`'s home layer.
- Deletes: `from_texts`, `override_layers`, `Evaluated::new`, `NamedLayer`, `named_layers`, the `held` hook, the text re-parsers in `isolation.rs`, the triple evaluate. About 180 lines here and about 150 in `library-application/config.rs`.
- Rulings: 46 (project may not say), owner 2026-11-15 (daemon keys home-only), design r11 4.6, 2026-11-17 (`--raw`). Stored data: none. Risk: doctor output changes where it was wrong.
- Test: a table over (home, project, trusted, env, flags) asserting `doctor.effective(agent) == run.effective(agent)`; an untrusted project `auth.*.env` is absent from both.

**S11-2. "What an engine is" has no owner: `Declared` carries names only (L6, D5b, 6a-F4).** VERIFIED here; adapter side INFERRED from the review.
- Evidence, all in `crates/core/read-model/library/src/config/`:
  - `engines.rs:154-161` `accepted_variables`; `:167-174` `builtin_variables` ("a mirror ... until the adapters declare it");
  - `:181` `AuthSource::required(engine != "opencode")`;
  - `defaults.rs:29-34` `command` (claude-code is `claude`); `:42-44` `permissions` (`acceptEdits`);
  - `declared.rs:14` `DEFAULT_ENGINE`;
  - `engines.rs:432-447` gives `"none"` and `"login"` meaning by string.
- `DeclaredEngine` (`core/domain/declared-engines/src/lib.rs`, 54 lines) holds `name` and `auth_types: Vec<String>` only.
- Target shape: the adapter declares `DeclaredEngine { name, command, default_permissions, auth: Vec<AuthType { name, kind: None|Login|Variables(Vec<String>), required }> }`. The config crate reads only that. The default engine is a composition fact. `LEGACY_TOKEN` (`generations.rs:162`) stays frozen by ruling.
- Deletes: about 60 lines here, plus the adapters' private lists (`engine-claude/src/drive.rs:193`, `engine-opencode/src/drive.rs:42`) and the drift test against fixtures.
- Rulings: 2026-12-06 (frozen token table; every engine key agent-overridable), 69/79 (opencode keyless), 133-139. Stored data: none. Risk: low.
- Test: for every adapter, `doctor ready == run credential check passes` over (config, exported names).

**S11-3. The git-era observation path is retired but still present; half of `observe` is unreachable in production.** VERIFIED: grep finds `RecordTreeObserved`, `observation_book` and `observation_key` only in tests outside the crate.
- Evidence: production records only `RecordTreeListed` (`library-api/src/observe.rs:445-456`). `listed` (`library-tree/src/aggregate.rs:842-863`) converts it to a `RecordTreeObserved` with `head_after: ""`, `tree_after: ""`, `baseline: false`. So in production:
  - `moved` (`:453-459`) is never true;
  - the `same && fact.baseline && stale` branch (`:279-282`) is dead;
  - `ChangeStatus::Renamed` (`:257-262`, `state.rs:227-235`) is never produced by `listing_changes`;
  - `External`, `Library.head` and `Library.tree` are always empty.
- `listed_as_held` (`observe.rs:30-35`) still tests `head.is_empty() && tree.is_empty()` to detect a git-era stream.
- `HomeRepositoryMade` is applied as nothing (`aggregate.rs:961-968`, `state.rs:144`).
- Target shape: one observation fact (the listing) and one event. No head, tree, External, rename or `baseline` flag on the fact; the first listing is the baseline.
- Deletes, about 190 production lines: the `handles_fact(RecordTreeObserved)` handler, `observation_key`/`observation_book` (`key.rs:17-32,119-146`), the head/tree/External/Renamed arms, and their proto fields. A large share of `aggregate.test.rs` (1,789 lines) drives the dead fact.
- Rulings: git-free 2026-11-18; 2026-11-25 (stream holds the content); L4/L5/L16; QUESTIONS A. Stored data: `TreeObserved` and `LibraryState` lose fields (reserve them). An upcaster or a one-time re-baseline is needed for git-era streams, and `HomeRepositoryMade` needs a tombstone upcaster. Risk: medium, because of old streams.
- Test: fold listing A then listing B; state equals listing B, and the events hold no head or rename fields. A git-era snapshot upcasts to a state the next listing treats as unbaselined.

**S11-4. Two freshness judges and two etag functions; the record is a cached copy of the disk (T17, 20-F1, g180, 9-F3).** VERIFIED both sides.
- Evidence: the aggregate judges `base_oid`/`bases` against its own listing (`aggregate.rs:120-155`). content-fs then judges the same bases against the disk (`content-fs/src/operations.rs:432-445`) with a private `etag_of` (`:487-500`) that does not sort; `key.rs:51-67` does.
- The same path-NUL-oid-NL digest is written three times in `key.rs` (17-32, 51-67, 73-88) and once in content-fs.
- "At or under a path" is hand-written at `state.rs:101,110,166` and `aggregate.rs:160,329,411`.
- T17 exists because a stale listing can overwrite the copy.
- Target shape: a `Listing` value (path to content id, sorted by construction) with `under(path)`, `etag()` and `diff(&other)`, in a pure value crate that content-fs may see (L3). The scanner, `fresh_under`, `changed_since`, `etag_at` and the fact keys all use it.
- Authority: the disk's compare-and-swap under content-fs's lock decides staleness. The aggregate's check becomes an early refusal against a record that only ever advances (a listing with an old `base_cause` records nothing, per T17's fix).
- Deletes: about 70 lines across the two crates, and the bug class.
- Rulings: 2026-11-18 (content id is ctxloom's SHA-256), a87bec5d6 (CAS on content ids). Stored data: none; fact keys keep their format. Risk: low.
- Test: T17's and 20-F1's tests, plus a property test that `Listing::etag` is order-independent.

**S11-5. `dirty` and `resources` are one listing folded twice; names and docs are git's.** VERIFIED.
- Evidence: `state.rs:58` `dirty` is documented as "what git saw differing from head" but is the whole listing (`listed()` :155). `:66` `resources` is the same paths with a sequence and tombstones. `fresh*` reads `dirty`; `one_file`, `present` and `absent` read `resources`. `StepApplied` updates both (`:283-293`).
- The docs say "the sequence is the path's etag" (`state.rs:22`, `lib.rs:10-13`), but etags are content ids. The only reader of sequences outside the crate is `daemon-application/src/positions.rs:17-20`.
- `anchor`, `from_anchor` and `wire` are three hand marshallers of one struct (`state.rs:356-507`, about 150 lines).
- Target shape: `files: BTreeMap<Path, Entry { sequence, content_id }>` with an empty id as tombstone; `DirtyPath` renamed `FileId`; `Library` snapshot via one conversion (anchor and wire are the same proto message).
- Deletes: about 150 lines. Stored data: snapshot shape (purged per build already, 82c03536c); events unchanged. Risk: low.
- Test: after any event sequence, the listing derived from `files` equals what the old `dirty` held.

**S11-6. `Step` is five `Option`s, not a sum.** VERIFIED.
- Evidence: every handler writes `Step { replace: .., create: None, trash: None, r#move: None, purge: None }` (`aggregate.rs:596-602, 635-641, 686-692, 724-730, 806-814`). `leaves`, `overtakes`, `step` and the folds are if-let chains with a silent fall-through for an empty step.
- Target shape: a proto `oneof`, which is wire-compatible for existing singular message fields, and one `match`.
- Deletes: about 60 lines and the "step with nothing or two things" state. Stored data: none on the wire. Risk: low.
- Test: an exhaustive match compiles; decoding an old `ChangeIntended` round-trips.

**S11-7. The aggregate decides on evidence it cannot check, and holds frontend vocabulary (L4 family).** VERIFIED.
- Evidence:
  - `judge` (`aggregate.rs:93-116`) refuses on the caller's `evidence.builtin`, `plan_rejection` (a pass-through code and args) and `tree_reads`;
  - `PurgeTrash.age_days` is the caller's clock (`:781-790`, 9-F4);
  - `FOREIGN_WRITERS` (`:39-46`) is a table of CLI verb strings gating foreign steps;
  - `bundle_of` (`:83-89`) hard-codes `content/bundles/v2/` (8b-F7).
- Target shape: plan failures never reach the aggregate; the application refuses them. Built-in is a property of the path. Slot age comes from the page time of the purge command against `trashed_at`, which is already in state. "May write foreign" is a field stamped by the daemon-side planner, not a verb whitelist.
- Deletes: `Checks`, `judge`, `PlanRejected`, `TREE_UNREADABLE` and the `evidence` fields, about 80 lines. Stored data: commands only, no events. Rulings: L14 (decided on evidence) is what this reverses, so it needs the owner. Risk: medium.
- Test: `PurgeTrash` of a 6-day slot is refused with no age in the command.

**S11-8. Catalog provenance is three side maps; item twins.** VERIFIED for structure; the `source_of` effect is INFERRED.
- Evidence: `catalog.rs:40-51` keys `origins`, `companions` and `builtins` by name beside `entries`, kept in step by hand (`with_companions` :147-163 retains, pushes and inserts). `source_of` (:182-188) credits anything that is not a companion as `ctxloom+local:`, remote installs and built-ins included (same family as 8b-F2).
- `read_fragment`/`read_command` (:375-452) and `list_fragments`/`list_commands` are twins (g207).
- A third legacy-reference parser sits in `local_name` (:502-508, `ctxloom:local@bundles/`), beside `compose.rs:286-295` (6b-F1).
- `compose::load` (`compose.rs:598-626`) re-parses a reference that `select` already canonicalised, and turns typed errors into English strings.
- Target shape: `Entry { name, origin: Local | Builtin | Remote(RemoteOrigin) | Companion(bin), bundle }`; one `read(kind, ask)`; one reference type parsed once at the edge.
- Deletes: about 120 lines. Stored data: none. Risk: low.
- Test: `source_of` for each origin; `bundles: [ctxloom+local:mcp-tools]` selects its fragments.

**S11-9. Presentation and duplicate value types inside the "domain".** VERIFIED.
- Evidence:
  - `config/typed.rs` (292 lines) is a hand-written YAML emitter with Go's quoting rules;
  - `schema.rs:35-64` `Violation::text` builds English ("as Go words it") outside the coded-diagnostic catalog, and `validate_at` returns `String` errors (:947-962);
  - `engines::Sourced<T>` (:42-59) re-wraps `ply::Sourced` with a layer string;
  - there are two approval-timeout defaults (`defaults.rs:19` `"5m"`, `engines.rs:38` 300 s) joined by `span_of`'s silent fallback (:673);
  - `model.rs:9` uses `angzarr_yaml::Value` while config uses `tidemark_files::Value`;
  - `engines::is_env_name` duplicates `env_template::is_variable_name` (g222), and `schema.rs` already uses the latter;
  - there are two walkers of "where an env lives" (`schema.rs:892-920`, `engines.rs:691-742`).
- Target shape: violations are coded diagnostics; the YAML printer moves to presentation; one `Sourced`; one timeout default (the default layer's); one YAML value type.
- Deletes: about 120 lines here; about 300 more move out. Risk: low. Rulings: none.

**S11-10. Generations (asked).** VERIFIED.
- This is upcasting of the config file's shape: one newtype per generation, `From` steps, a tidemark `Registry`, in memory only, per file, before layering. It is the right single mechanism.
- Cruft is small: `loaded()` (`generations.rs:389-397`) repeats the registry as a `match` with `Box<dyn Any>`; `refuse_ambiguous_auth` is a pre-step outside the registry (`read.rs:59-61`); `lift_image_base` drops a non-string (6b-F6).
- `OLDEST = 7` keeps four steps (about 250 lines) alive. Raising it is an owner call (stored data: users' `config.yaml`).

#### 3. Dead code and one-caller list

- `config/evaluated.rs:79-85,308-316` `Effective` and `Evaluated::effective`: no caller; shadowed by `engines::Effective`.
- `config/evaluated.rs:420-441` `override_layers`: no caller (6a-F2).
- `config/evaluated.rs:37-38` `LAYER_HOME`, `LAYER_PROJECT`: unused; roles come from `intake::HOME`/`PROJECT`.
- `config/evaluated.rs:91` `EvaluateError::Config`: never constructed.
- `config/evaluated.rs:145` `Evaluated::new`: one production caller (`library-application/src/config.rs:720`, the empty config).
- `config/isolation.rs:88` `wsl_distro_of`: no production caller.
- `config/engines.rs:262` `Effective.runtime_at`: no production reader outside.
- `config/engines.rs:548-558` `Drive::default`: a launch with an empty command.
- `config/defaults.rs:86` `engine_of(_agent, ..)`: unused parameter.
- `config/intake.rs:88` the `held` parameter: always a no-op.
- `compose.rs:660-703` `Ingest` and `identity_key`: `pub`, used only by `assemble`.
- `library-tree/src/key.rs:17,119` `observation_key`, `observation_book`: tests only.
- `library-tree/src/aggregate.rs:829` `RecordTreeObserved` handler: tests only.
- `library-tree/src/aggregate.rs:961` `HomeRepositoryMade`: never emitted.
- `library-tree/src/aggregate.rs:870,894,912,926` `let _ = ctx;` in four handlers.

#### 4. Stale docs and comments

- `read-model/library/src/lib.rs:1`: "the library read model ... a pure projection"; it holds write planning and config rules.
- `config/mod.rs:1-3`: describes Go packages as the source.
- `config/schema.rs:1009` `SECTIONS` is 20 keys while `root()` has 21 (`daemon` missing, 6a-F5); `field_order` doc says "`None` for a position" but returns an empty `Vec`.
- `config/schema.rs:299,301` cites `super::span` and "approver" keys that do not exist.
- `config/engines.rs:104-116` `Override` doc mentions "else the project key", described three ways across the file.
- `library-tree/src/lib.rs:14-15`: "Nothing here holds a file's text"; `TreeObserved.contents` holds file bytes (ruling 2026-11-25). Same file: "nothing sends them before 10b".
- `library-tree/src/state.rs:20-22,56-57` and `key.rs:1-7`: git ids, "differing from head", sequence as etag.
- `proto/ctxloom/library/v1/library.proto:38-45`: observation by `rev-parse`/`status`/`diff-tree`, contradicted by the same header at :52-63.
- `runs-application/src/user_gate.rs:57`: lists `RecordTreeObserved` as a live fact.
- `library-api/src/writes.rs:894`: mentions `RecordHomeRepositoryMade`, which is gone.

#### 5. Rulings cited

- 46: what a project layer may not say (`strip_project_only`): `engines.rs:676`.
- 57: an agent's per-engine block, `run --engine`: `engines.rs:286`, `schema.rs:463-486`.
- 59, 60: content_form, statusline and sync words; companion state: `schema.rs:356,367`, `companion.rs:67`.
- 66: env merged per key: `engines.rs:266,564`.
- 78b: owned env names judged at launch: `schema.rs:845`.
- 106: `output.dir`: `schema.rs:409`.
- 110, 111, 117, 123, 127, 128: the built-in bundle, read-only, read through the catalog: `builtin.rs:1-45`, `rejection.rs:21`.
- 112: an engine's HOME is its session home (`DEFAULT_ENV`): `engines.rs:640`.
- 133-139 (134, 135, 137 named): permissions verbatim, no engine-neutral permissions: `engines.rs:17`, `defaults.rs:38`, `schema.rs:378,465`.
- OD-9, OD-10: a companion by name, with state: `mod.rs:31`, `companion.rs:1`.
- OD-41, D16: approval_timeout, `now` is zero: `engines.rs:36`, `defaults.rs:17`.
- Owner 2026-11-12 (`premised`); 2026-11-13 (session_home is the agent's); 2026-11-15 (drain_timeout home-only); 2026-11-17 (`--raw`; E2 index as data); 2026-12-01 (`infrastructure`).
- Owner 2026-12-06: every engine key overridable by an agent; frozen `LEGACY_TOKEN`.
- Design r11 4.6: home-only isolation keys.
- T30, S51: distilled freshness.
- D24 (premise index), D28 (`non_tty_format`).
- library-tree: L1, L2, L4, L5, L10, L12, L13, L14, L15, L16, L17; G4, G12; T26, T28, T29, D14; U3, U4, U8, U10, U13; AIP-155.
- library-tree owner rulings: 2026-11-16 (per-resource sequence), 2026-11-18 (git-free; content id), 2026-11-25 (stream holds the content).

#### 6. Coverage ledger

Read in full, `crates/core/read-model/library/src`:
- `config/`: declared.rs 96, defaults.rs 109, engines.rs 746, evaluated.rs 445, fixture.rs 82, generations.rs 409, intake.rs 117, isolation.rs 96, mod.rs 44, read.rs 87, schema.rs 1034, show.rs 88, typed.rs 292, value_ops.rs 56.
- builtin.rs 120, catalog.rs 557, companion.rs 103, compose.rs 718, lib.rs 58, model.rs 171.

Read in full, `crates/core/domain/library-tree`: aggregate.rs 1008, state.rs 512, key.rs 150, name.rs 130, refusal.rs 97, rejection.rs 130, lib.rs 51, build.rs 10, Cargo.toml.

Followed outside the slice, in part:
- `library-application/src/config.rs` 60-330 and 690-743 of 743;
- `ctxloom-compose/src/daemon/home_config.rs`, whole;
- `auth-application/src/lib.rs` 150-182 and 318-372;
- `library-api/src/observe.rs` 22-45 and 372-470;
- `content-fs/src/operations.rs` 396-500;
- `declared-engines/src/lib.rs`, whole;
- `library.proto` header 14-66, 228-262 and a message outline only.

Not read:
- every `*.test.rs` in the slice (fixture use and counts came from grep and reprise);
- `locales/*.ftl`;
- `git log` bodies beyond one summary listing;
- `project_maps.rs` beyond its call site;
- the engine adapters (S11-2's adapter side rests on the review's 6a-F4 and 19-F1).


---

### S16 report: ports crates (run-ports, isolation-ports, deps-, scheduler-, session-, surface-, tasks-ports)

#### 1. Concept map

- **Engine launch**: one engine process as a value (`Launch`), built by one planner (run-launcher `launch_of`), started by a launcher. Today three engine traits and five launcher entry points serve three process models.
- **Child conversation**: `ChildControl` + `AgentFeed` + `ChildObservation`; the engine adapter owns pipes and threads (D8, 15-F2).
- **Outbox**: `HeldFacts`/`Batch` hold, `FactSink`/`CommandSink` deliver, `Delivery` is the answer; `Infrastructure` is the status table.
- **Sealing**: `Sealing` (application-facing) over `ProjectSecrets` + `Sealer` + `KeysSeen` + `ProjectFacts`.
- **Mount plan**: a pure function (`plan`) over `HostTree`, layers, user maps and the sensitive set; `ensure_and_replan` writes one level.
- **Surfaces**: `EngineSurfaces::plan` produces claims, `SurfaceStore` delivers them, `HookCodec` is the hook wire.
- **Deps**: `Remotes`, `Forge`, `DepsFiles`, `RemoteLibrary`; cache paths as data.
- No aggregate or stream is owned here. These crates hold traits, value types, and about 3,700 lines of rules.

#### 2. Cruft items, ranked

**S16-1. Three engine traits and five launcher methods serve three process models; the `-p` half is retired.** VERIFIED for the port and its call sites; adapter bodies are S14's.
- Evidence:
  - `run-ports/src/engine.rs:399-471` (`Engine`), `child.rs:173-210` (`ChildEngine`), `launcher.rs:166-255` (`Running`, `Parks`, `RunnerLauncher`).
  - Serving only the one-shot `-p` model: `Engine::drive_turn` (one caller, `run-launcher/src/launch.rs:376`), `Engine::finish_turn` (one caller, `run-launcher/src/launcher.rs:504`), `TurnRequest.prompt/resume`, `TurnOutput`, `TurnLaunch`, `LaunchEvent`, `Limits`, `Parks` (one impl, `ctxloom-compose/src/daemon/runtime.rs:47`), `RunnerLauncher::launch`, `LaunchKind::OneShot`, `Stdio::Piped`, `Launch.stdin`.
  - Serving the streaming child: `ChildEngine::{command, stdio, start, permissions_document, deliveries}`, `launch_piped`, `start_child`, `PipedProcess`, `ProcessControl`.
  - Serving the human terminal: `drive_interactive`, `launch_terminal`, `Running`.
  - `TurnRequest` (`engine.rs:214-242`) and `ChildSpec` (`child.rs:50-77`) share nine fields; `run-launcher/src/launch.rs:350-400` builds both from the same data.
  - `TurnCommand` and `Launch` are the same five fields twice (`launch.rs:145-175` converts both ways).
  - `RunnerLauncher::start`/`start_child` (`launcher.rs:226-254`) are default methods that refuse each other's kinds at run time.
- Target shape: ONE `Engine` port, pure.
  - Data: `name`, `declared`, `credentials`, `advise`, `deliveries`, `permissions_document`.
  - `prepare(home request)`, with `merges` and `workspace_patterns` folded into its request and answer.
  - `command(&Spec, Mode::{Conversation, Terminal}) -> Command`, one spec type.
  - A protocol codec: encode send/interrupt/clear, decode a line to `ChildObservation`s.
  - ONE child host owns pipes, threads and end-with-grace (fixes 14-F1 and D8 by construction). A one-shot is a conversation fed one message and ended at its `TurnEnded`.
  - The launcher shrinks to `find_program`, `spawn_piped(&Launch)`, `spawn_terminal(&Launch)`.
- Deletes: about 330 lines in run-ports. INFERRED elsewhere: both engines' `drive_turn`/`finish_turn`/`stream.rs` result parsers, `run-launcher/src/launcher.rs:470-600`, `BlockingParks`.
- Rulings: s4-Q8 (`launch.rs:39`, superseded by today's one-process-model ruling), T10, D15/D23, owner 2026-11-19 (`Parks`).
- Stored data: `ctxloom.v1.Launch.Kind` ONE_SHOT and `STDIO_UNSPECIFIED` remain on the wire as retired values.
- Risk: opencode's one-shot result and failure classing must be reproduced from ACP observations.
- Test: a scripted peer plays one conversation; a "one-shot" of prompt P yields the same recorded run facts as a child sent P then ended, and its permissions document carries the child deny list.

**S16-2. The user-map half of the mount planner is not wired; `check_source` and two traits have no production caller.** VERIFIED by reading and grep.
- Evidence:
  - `ctxloom-compose/src/container_launcher.rs:148` passes `ProjectMaps::of(Vec::new())` and always `RunShape::Project`.
  - `HomeProjectMaps` (`ctxloom-compose/src/project_maps.rs`) is constructed only in its test; `RegisteredIds` has no production impl; `ProjectMapSource` has one impl and no consumer.
  - `MountSelection::check` has test callers only; `RunShape::Worktree` is never constructed outside `mount_selection.rs:174`.
  - `sources.rs` (187 lines: `check_source`, `SYSTEM_ROOTS`, `Platform`) is uncalled (15-F1).
  - This refines 15-F1: the missing refusal is real in `plan`, but no map reaches `plan` from a launch today. It becomes exploitable the day maps are wired.
- Target shape: one `MountPlan::of(input, rules, tree)` that runs the source check on every non-implicit source and returns socket covers as plan output. Wire maps through it, or delete the map half until the feature lands.
- Deletes if deferred: about 330 lines of `maps.rs` (`map_mounts`, `refuse_reserved`, `shows_as_is`, tier 2, `DroppedMap`), `project_maps.rs` traits and `bind` (about 60), `sources.rs` (187), compose `project_maps.rs`, library `isolation::maps_of`; about 600 production lines plus the larger part of `maps.test.rs` (874).
- Rulings: G8b (the one constructor of `UserMap`). Stored data: none.
- Risk: low; the code is unreached.
- Test: `plan` with a map of `/run/user/1000` and an engine socket under it refuses `mount-exposes-engine-socket`. A workspace test asserts the launch path's maps come from `ProjectMapSource`.

**S16-3. Ports hold rules because adapters may see only ports (L3), quantified.** VERIFIED.
- run-ports, about 1,850 of 5,236 lines:
  - `argv.rs` 186, `program.rs` 126, `host.rs` 113, `tool_homes.rs` 62, `git.rs` 43.
  - `env_apply.rs` 165, `permit.rs` 86, `settings.rs:129-175` (credential policy), `hook.rs` 348.
  - `infrastructure.rs` 177, `version.rs` 117, `discovery.rs:105-198` (file codec and upcaster), `tls.rs` 141.
  - `lease.rs` 42, `wake.rs` 38, `closed.rs` 26.
- isolation-ports, about 1,500 of 2,465 non-test-support lines:
  - `maps.rs` 600, `layers/*` 273, `sources.rs` 187, `ensure.rs` 145.
  - `host_tree.rs:67-110`, `images.rs:69-123`, `project_maps.rs:140-169`.
- surface-ports, about 400: `json.rs` 220 (a JSON document library), `tool_view.rs` 123, `Hook::installed_as`/`json_members`.
- The dodge: `run-ports/src/lib.rs:54-55, 67-71` re-export `declared_engines` and `env_template`. Three files use the re-exports (both engines' `drive.rs`, compose `library_build.rs`).
- `MountLayer` (`layers.rs:125`) is a trait whose three impls all live in the ports crate: a planner strategy, not a port.
- Where each rule belongs (a pure ring, `crates/core/value/`):
  - `launch-rules`: argv, program, host, tool_homes, git, env_apply, permit, credential policy, the `CTXLOOM_*` variable names, `name_the_run`.
  - `mount-plan`: maps, plan_types, chosen, layers, sources, walk, images' pure half; `HostTree` is its one input seam.
  - `rel-path`: see S16-6.
  - `stamp-version`: `newer`, `up_to_date`.
  - `surface-json`: `Json`, tool_view.
  - `declared-engines` and `env-template` move there from core/domain.
  - `infrastructure.rs` belongs with the wire contract (core/wire or daemon-api-contract); `discovery.rs` belongs beside `local-record`.
- arch-rules.toml change:
  - Add `[roles."core/value"] allow = ["core/value", "core/wire"]`, rule "pure data and functions; no trait an adapter implements, no I/O".
  - Add `"core/value"` to core/domain, core/read-model, core/ports, core/application, the four adapter roles that list core/ports, and the root roles.
  - Drop `"core/domain"` from `core/ports` if nothing else needs it (unverified).
  - Drop `declared-engines` from `reached`; delete the two re-exports.
  - The no-move variant: a class `values = [...]` and `"@values"` on `adapters/driven`.
- Deletes: nothing net; about 3,700 lines move and run-ports becomes about 3,000 lines of traits and values.
- Stored data: none. Risk: mechanical.
- Test: an arch-lint case that `engine-claude -> env-template` passes and `engine-claude -> sessions` fails.

**S16-4. Sink ports are synchronous over async transports, and `CommandSink` is a parallel trait with three stub impls.** VERIFIED (extends 15-F4, D11).
- Evidence:
  - `sink.rs:60-83`: both traits are sync with `within: Duration`.
  - Three thread-plus-new-runtime bridges: `ctxloom-compose/src/capture.rs:62-100` (`EdgeSink`), `hook-sink-grpc/src/lib.rs:209-216`, `daemon-client/src/lib.rs:234-250`.
  - Every consumer bounds `S: FactSink + CommandSink` together (`runs-application/src/hold.rs`, 11 sites).
  - Three of the five production `CommandSink` impls only return `Unavailable` (`capture.rs:102-111, 154-160, 272-279`).
  - `Edge` (async) is a third way to deliver the same book.
- Target shape: one async `Outbox::deliver(&HeldEntry, offer) -> Delivery`; the caller owns the deadline. "This sink takes no commands" becomes a `Delivery` the flush handles once.
- Deletes: about 120 lines (three bridges, three stubs), plus the fact/command twin test fakes (`flush.test.rs` has six pairs).
- Rulings: s4-Q14, H-Q5, OD-59. Stored data: none.
- Risk: the hook process must still bound its total time.
- Test: a hold of fact, command, fact flushed through one fake sink delivers in held order with one call each and no thread spawned.

**S16-5. The env-named arrival is kept for a feature that has not landed; its write half is dead and its read half is live.** VERIFIED by grep; that `.plan/container-network.plan.md` is the M10b successor is INFERRED from its name.
- Evidence:
  - `hook.rs:276 hook_environment`: no caller.
  - `hook.rs:88-196` (`Dial`, `parse_endpoint`, `EndpointError`): no user outside the file and its tests; `discovery.rs:29` uses `local_record`'s parser instead (15-F7).
  - `bind.rs` (`BindPlan`): no user. `tls.rs:25-74` (`CertNames`): no user; the daemon uses `local_tls::CertNames`. `cert_to_env_value`: used only by the dead function.
  - `Arrival::Ip` is never constructed; every caller passes `Loopback`.
  - Readers still honour the variables: `ctxloom-compose/src/capture.rs:183-188`, `ctxloom-wiring/src/sessions.rs:426-435`.
  - `hook.rs:15-17` says "flag it as dead code if M10b lands without calling it"; `container_launcher.rs` exists and does not call it.
- Target shape: delete it; the container-network design reintroduces what it needs against `local-record`.
- Deletes: about 330 production lines (hook.rs about 150, tls.rs about 100, bind.rs 23, `Arrival`) plus about 300 test lines.
- Rulings: OD-13, M10b, s4-Q3, owner 2026-11-09 items 33-37. Stored data: none.
- Risk: a hook with `CTXLOOM_ENDPOINT` set today delivers there "alone, never to the daemon" (`hook.rs:34-36`); removing the readers changes that.
- Test: a workspace test that no production source reads `CTXLOOM_ENDPOINT`.

**S16-6. Relative-path rules: five in the ports ring alone.** VERIFIED (extends 15-F6, D15).
- Evidence:
  - `run-ports/src/records.rs:41` (`check_rel`).
  - `deps-ports/src/cache.rs:13` (`CachePath::new`, per segment).
  - `ctxloom-ports/src/lib.rs:444` (`is_plain_relative`, strict Windows rules; not my slice, lines 440-482 read).
  - `isolation-ports/src/host_tree.rs:71-76` (`Component::Normal` only).
  - `Workspaces::place_files` ("not plainly relative is refused", implemented at `worktree-git/src/workspace.rs:339`).
  - Five "rel + bytes + executable" structs: `HomeFile`, `PlacedFile`, `SkillFile`, `Claim::Whole`, `RepoTree` plus an executable set.
- Target shape: one `RelPath` newtype (parse once, strictest rule) and one `TreeFile { rel: RelPath, bytes, executable }` in `rel-path`.
- Deletes: about 60 lines here; six adapter predicates (D14c).
- Stored data: none. Risk: the strict rule rejects names the lax ones accept (`:` in a skill file).
- Test: one table of names over `RelPath::parse`; every port signature takes `RelPath`.

**S16-7. Ports with no consumer, and traits with one implementation and no fake.** VERIFIED by grep.
- `tasks_ports::Tasks::deferred` (`tasks-ports/src/lib.rs:31`): no production caller. compose `rebind.rs` uses `TaskloomCli` concretely and takes only `TasksError` from the crate.
- `TokenSource` (`token.rs:9`): one impl, called concretely (`ctxloom-daemon/src/serve.rs:952`).
- `ProjectStores` (`session-ports/src/lib.rs:26`): one impl, no generic consumer.
- `SettingsFiles` (`user_files.rs:37`): one impl, in compose; no fake.
- `ProjectMapSource` and `RegisteredIds`: see S16-2.
- `ChildEngine::deliveries` (`child.rs:185`): no production caller. The domain reads `sessions::engine_deliveries` (L6); `ctxloom-daemon/src/lib.test.rs:246` pins the two tables equal.
- `HostTree::ensure_marker`: test callers only.
- Target shape: delete the trait or make it the single source (`deliveries` should feed the capability evidence).
- Deletes: about 120 lines here plus the taskloom `deferred` path (INFERRED size; adapter not read).
- Rulings: owner 2026-11-04 (tasks). Risk: low.

**S16-8. Test fakes inside ports crates.** VERIFIED.
- `run-ports/src/scripted.rs` (229), `process.rs:102-164` (`NeverStarted`), `sealing.rs:210-236` (`TestSealing`), `scheduler-ports/src/fakes.rs` (94), `isolation-ports/src/tree_fake_test_support.rs` (129), `user_map_test_support.rs` (26).
- All are cfg-gated, so none ships. But 12 crates enable `run-ports/test-support`, and `Edge` has nine hand-written test impls with no shared one.
- Target shape: fakes move to `adapters/test-support` (already "sees only ports") or a `core/test-support` role, with one `MemoryEdge`.
- Deletes: about 540 lines leave production crates. Risk: none.

**S16-9. Diagnostic boilerplate.** VERIFIED.
- 16 hand-written `Diagnostic` impls with `Display` and `diagnostic_samples`: about 560 lines in run-ports, 330 in isolation-ports, 100 in surface-ports, 130 in tasks-ports.
- Target shape: a derive (`#[diagnostic(code = "...")]` per variant; fields become args; samples generated).
- Deletes: about 900 of about 1,100 lines.

**S16-10. Smaller pairs.** VERIFIED unless marked.
- Held session lock twice: `session_ports::Held` and `run_ports::HeldLock` (`session_hold.rs`).
- Clocks: `scheduler_ports::Clock`, `daemon_application::WallClock`, `runs_application::HookClock`.
- `KeySet.announced` (15-F8) is process state inside a value.
- `Engine::prepare` and `EngineSurfaces::plan` deliver one `Inputs` two ways (INFERRED: only claude's `prepare` read, `drive.rs:241-320`).
- `HeldFact` and `HeldCommand` share stamp, session, id, `held_at` and `offer`, and already sit in one `HeldEntry`.
- Empty-string optionals: `Launch.session_lock`, `TurnRequest.model/effort`, `EngineSettings.command`, `Credentials.user_dir`.

#### 3. Dead code and one-caller list

- `run-ports/src/hook.rs:276 hook_environment`: no caller.
- `run-ports/src/hook.rs:110 parse_endpoint`, `:90 Dial`, `:161 EndpointError`: tests only.
- `run-ports/src/hook.rs:77 endpoint_url`: one caller (`serve.rs:1050`).
- `run-ports/src/hook.rs:210 Bearer::compose`: callers are the dead function and `capture.rs:184`.
- `run-ports/src/bind.rs:13 BindPlan`; `tls.rs:25 CertNames`; `tls.rs:80 cert_to_env_value`: dead.
- `run-ports/src/edge.rs:14 Arrival::Ip`: never constructed.
- `run-ports/src/launcher.rs:135 LaunchEvent`, `:151 TurnLaunch::events`: tests only. `TurnLaunch` itself is used only by `run-launcher/src/fakes.rs`.
- `run-ports/src/held.rs:269 GapWhy::of_word`, `:186 HeldCommand::of_book`, `:212 HeldCommand::of_request`: tests only (production builds struct literals, `daemon-api-client/src/caller.rs:769, 843`).
- `run-ports/src/child.rs:185 ChildEngine::deliveries`: tests only.
- `run-ports/src/launch.rs:42 LaunchKind::Editor`: never constructed as the domain value; `launch.rs:401` refuses it; the editor launch is built as the wire message directly (`library-api/src/served_writes.rs:138`).
- `run-ports/src/engine.rs:445 Engine::feed`: one caller (`daemon-api/src/reactions.rs:338`).
- `run-ports/src/settings.rs:133 referenced_names`: one caller (`engine-claude/src/drive.rs:785`).
- `run-ports/src/argv.rs:40 MACOS_ARG_MAX`: not re-exported though its siblings are.
- `isolation-ports/src/sources.rs` (whole file); `project_maps.rs:133 RegisteredIds` (`id_at` has no caller anywhere); `host_tree.rs:44 ensure_marker`; `plan_types.rs:77 RunShape::Worktree`.
- `session-ports/src/lib.rs:100`: `#[allow(dead_code)]` on a guard field (benign).
- `tasks-ports/src/lib.rs:31 Tasks`, `:16 DeferredTask`: no consumer.

#### 4. Stale docs and comments

- `run-ports/src/engine.rs:3-11`: says a turn is one command and "there is no engine process between turns", implemented by `engine-claude` and `engine-mock`. Children are long-lived, and engine-mock implements no `Engine` (14-F10).
- `run-ports/src/launcher.rs:3-5, 18-20`: says "a child agent on claude runs turn-as-command" and "stopping a turn from outside is not in this port yet". `ChildControl::interrupt`/`end` exist.
- `run-ports/src/lib.rs:1-6`: lists five ports; the crate exports about 25 traits. `Cargo.toml` description names three.
- `run-ports/src/hook.rs:12-17` and `tls.rs:5-7`: "KEPT for M10b"; the container launcher landed without them.
- `run-ports/src/sink.rs:1-5`: "the in-process `Edge` is one implementation"; `Edge` is a different trait, bridged by `EdgeSink`.
- `run-ports/src/permit.rs:1-3`: the title describes retired permits.
- `isolation-ports/src/project_maps.rs:4-6`: "called from one place (the containment gate's G8b)"; that place is never constructed in production.
- `isolation-ports/src/layers.rs:124`: "one place (`targets::selection`)"; it is compose `mount_selection.rs:68`.
- `isolation-ports/src/lib.rs:1-2`: "nothing here does I/O"; `ensure_leaves` creates directories through `HostTree`.
- `session-ports/src/lib.rs:8`: `Liveness` "whether a session's owner is running"; `session_hold.rs:3-4` says the lock "tells no process whether a run is alive" (D3).
- `surface-ports/src/lib.rs:4`: names `engine-claude` and `engine-mock` only.

#### 5. Rulings cited

- s4-Q8: a one-shot is the engine's turn command: `launch.rs:39` (superseded today).
- T10: one `Launch`, one `launch_of`: `launch.rs:1`, `launcher.rs:221, 239`, `child.rs:166`.
- D15/D23, D12, D16/D17/D17a, D28: long-lived child, deliveries, clear by rotation, turns keyed by message ids: `child.rs`.
- Ruling 51: a child's words are its hooks' to record: `child.rs:14`.
- Owner 2026-11-19: a turn waits on a parked thread: `launcher.rs:176`.
- Ruling 114: SIGTERM, 5 s, kill: `launch.rs:28, 61`.
- Rulings 112, 113, 135/137, 145, 163, 168, 169: session home is HOME; trust seeding; verbatim permissions; advice is never a refusal; user settings are never printed: `engine.rs`, `host.rs`, `git.rs`, `tool_homes.rs`, `surface-ports/src/lib.rs:80`.
- 2026-11-08 item 8 and ruling 80: credential handing, link or copy: `engine.rs:310-353`, `login.rs`.
- Rulings 44/46/48: `settings.rs:2`. Ruling 78b: derived owned names: `permit.rs:20`, `env_apply.rs:12`.
- 2026-11-27 (env templates) and 2026-12-06 (`${file:}` secrets): `env_apply.rs:1`, `layers/secrets.rs:2`.
- 2026-11-12 Q1/Q3: worktrees under home, workspace files: `isolation-ports/src/lib.rs:82`, `engine.rs:205, 463`.
- s4-Q3, OD-13, M10b, 2026-11-09 items 33-37: no per-run listener; env arrival kept: `hook.rs`, `tls.rs`, `bind.rs`, `future.rs`.
- s4-Q14, H-Q1, H-Q4, H-Q5, OD-59, 2026-12-05 R4: the hold: `held.rs`, `version.rs`, `sink.rs:40`.
- Owner 2026-11-14 and 2026-11-17: one infrastructure status table: `infrastructure.rs`.
- D18, D27, T12, D29: discovery file, certificate lifetime, user bearer, token digest: `discovery.rs`, `token.rs`.
- 2026-11-25 and 2026-11-27: one seal key per project: `sealing.rs:4`.
- 2026-11-18: terminal wake: `wake.rs`. OD-38: `engine.rs:239`, `surface-ports/src/lib.rs:225`. OD-41/T21: `settings.rs:43-61`. OD-6/T20: `surface-ports/src/lib.rs:85`. T16: `edge.rs`.
- G8b: opaque `UserMap`: `project_maps.rs`. 87/87a, 94b, D26: `hook.rs:53`, `session-ports/src/lib.rs`. 2026-11-04: `tasks-ports/src/lib.rs`.

#### 6. Coverage ledger

Every production file below was read in full; no `*.test.rs` was read.

- **run-ports (5,236)**: lib 195, argv 186, bind 23, child 297, closed 26, discovery 215, edge 92, engine 559, env_apply 165, future 10, git 43, held 533, hook 348, host 113, infrastructure 177, launch 204, launcher 259, lease 42, login 40, permit 86, process 168, program 126, records 100, scripted 229, sealing 281, session_hold 41, settings 180, sink 85, tls 141, token 15, tool_homes 62, user_files 40, version 117, wake 38.
- **isolation-ports (2,620)**: lib 280, chosen 71, container_releases 21, ensure 145, host_tree 161, images 202, layers 234, layers/git 151, layers/secrets 67, layers/session 55, maps 600, plan_types 224, project_maps 177, sources 187, worktree 45, tree_fake_test_support 129, user_map_test_support 26.
- **deps-ports (341)**: lib 298, cache 43.
- **scheduler-ports (121)**: lib 27, fakes 94.
- **session-ports (182)**: lib 182.
- **surface-ports (1,039)**: lib 578, error 118, json 220, tool_view 123.
- **tasks-ports (181)**: lib 38, error 143.

Read outside the slice, excerpts only: `arch-rules.toml` (whole), `run-launcher/src/launch.rs:350-385`, `engine-claude/src/drive.rs:241-335`, compose `capture.rs` sink impls, `mount_selection.rs:36-160`, `project_maps.rs:20-100`, `container_launcher.rs:136-180`, `ctxloom-ports/src/lib.rs:440-482`, `worktree-git/src/workspace.rs:335-347`.

Not done: `git log` was consulted for one file only, and the reprise JSON was not queried. Caller counts are from grep over `crates/`, not from a build.


---

#### S21 report: setup/key/container/surface frontends and deps

Note on scope: `deps-files` production is 1,067 lines, not ~9,300; the slice is ~8,760 production lines in total.

##### 1. Concept map

- **Deps decision** (pure): closure walk → pins → `plan::relock` / `plan::upgrade` / `plan::reconcile` in `read-model/deps`. It has no events and no fold (L2).
- **Deps effect**: `lock.yaml`, `remotes.yaml` and `cache/bundles/<repo>/<bundle>/<sha>/` (marked by `.identity`). Stored as files; the only facts are the library-tree sequence on the checkout stream (`RunSequence`, `RecordTreeInstalled`).
- **Deps answer**: `views.rs` structs → `library-api/deps_wire` → `v1` → `v2` lift.
- **Frontends**: clap shape, a `Served`-style trait, text render, and a per-crate `CliFault`.
- **Init**: daemon `InitProject` preview/apply, plus client-side rules, a client-side pull and a client-side bind.
- **Surface**: `Materialize`, `Uninstall` and `UpdateConfig` are served; `hooks`, `materialize --diff` and `util config-write` run in process.

##### 2. Cruft items

**S21-1. A deps write is restated in six layers; the "plan" is recovered by recording an imperative run.** VERIFIED for slice files, `daemon-api/src/deps_writes.rs` and `ctxloom-daemon/src/deps.rs`; `library-tree` steps and `Operations::CreateDir` not read.
- Evidence, in order of restatement:
  1. `read-model/deps/src/plan.rs:133,193,315` decides.
  2. `deps-application/src/pull.rs:74-168` and `upgrade.rs:42-109,188-221` execute imperatively against `DepsFiles`.
  3. `deps-files/src/installed.rs:50-85,221-247` and `lib.rs:113-156` really write.
  4. `deps-files/src/recording.rs` (226 lines) fakes the same port to capture `Recorded`.
  5. `ctxloom-daemon/src/deps.rs:357-435` turns `Recorded` into `DepsPlanned`, asking git again for each tree id (`:388`).
  6. `daemon-api/src/deps_writes.rs:206-296,528-734` turns `DepsPlanned` into `RunSequence` plus `Shape`.
- The recorder loses the order the use case wrote in; the sequence imposes its own (trees, lock, trash, foreign).
- Drift already present:
  - (a) `recording.rs`/`installed.rs:267-274` `replaced` excludes the same sha, while the real `install` removes it too (`installed.rs:74-80`).
  - (b) `deps pull --reinstall` over the daemon probably rewrites nothing: an existing tree is "a step done" (`deps_writes.rs:712`). INFERRED.
  - (c) The direct writers save through tidemark, keeping bytes the write does not change (`lib.rs:107-156`); the daemon replaces `lock.yaml` and `remotes.yaml` whole from `Recorded` text. INFERRED: `carry_out`/`make_step` not read.
  - (d) A retry of a `Done` request re-runs the whole plan, network included, only to rebuild the answer (`deps_writes.rs:377-382`; D7).
- Target: `deps::plan(ask, lock, registry, closure) -> DepsPlan { registry', lock', installs[(slot, sha, tree, tree_oid)], removes[], answer }`, pure over a read-only `DepsFiles` and `Remotes`. One applier: the daemon's sequence.
- Deletes: `recording.rs` (226); the write half of `DepsFiles` and `ProjectFiles` (`install`, `write_tree`, `prune`, `remove_empty_parents`, `write_stamped`, `holds_no_document`; ~190) with its fake twins (~80 in `fakes.rs`); `prunable`/`replaced`/`install_path`/`files_below` shims (~90); `deps.rs::planned` (~80); ~150 of `deps_writes.rs`. About 650 production lines, ~450 test.
- Rulings: step 10c U4; owner 2026-11-12 (executable bit); owner 2026-11-18 (library git-free). Stored data: none (the same `RunSequence`). Risk: medium; pull's report counts (`installed`/`reinstalled`) must come from the plan.
- Test: `plan(Pull)` over a fake remote returns installs before the lock and writes nothing; apply it twice with `--reinstall` and assert the tree bytes were rewritten.

**S21-2. Three writers of `lock.yaml` and `cache/bundles`; ONE should remain** (18-F1). VERIFIED.
- Evidence: the daemon sequence (S21-1); run start at `ctxloom-daemon/src/hosted_oneshots.rs:179,195` → `compose.rs:26-30,94-99` `RunStartPuller` → `pull.rs:68` over the real `ProjectFiles`, inside the daemon but bypassing its own sequence; CLI init at `setup-cli/src/lib.rs:839-842` → `ctxloom-wiring/src/commands.rs:49-55` → `compose.rs:84-89`.
- `Mode::Missing` (`closure.rs:83-87,282-288,457-460`) exists only for the run-start writer.
- Two identical one-method traits bridge the init pull: `setup_cli::Pulling` (`lib.rs:111-114`) and `setup_application::Puller`, glued by `InitPulls`.
- Target: the ONE writer is the checkout's library-tree sequence; the one plan function is S21-1's. Run start submits `plan(PullMissing)` through `deps_write`. Init's re-run pull becomes a `PullDependencies` call, or a step of `InitProject`, so `InitProjectResponse.pull` is the daemon's.
- Deletes: `Pulling`, `InitPulls`, `DepsPuller`, `pulled()` and its text branch (~70), plus the direct writers counted in S21-1.
- Rulings: ruling 146 (init answers one message; today the client patches `pull` and `additional_remotes_note` into it, `lib.rs:835-842`). Stored data: none. Risk: run start gains a stream write, so "is a pull pending" must not block a run.
- Test: two hosted runs start after `project clean`; exactly one sequence installs each tree and both plans see it.

**S21-3. "Install the pinned tree" twice, "what would move" twice** (D14, 18-F3, 18-F4). VERIFIED.
- `pull.rs:210-237` refuses a tree with no `bundle.yaml`, and its failure blocks the lock entry (`installable`, `:337-349`).
- `upgrade.rs:188-221` `move_trees` has no check; a failed read is only a `TreeNotMoved` notice, and the lock is already saved (`:99`).
- New since the review: over the daemon the sequence order hides "lock first", but a failed `move_trees` records no install while the lock still moves. That contradicts `deps_writes.rs:20-22` ("never leaves a lock naming a tree that is not there").
- "Installed" has two predicates: `bundle.yaml` (`installed.rs:43-46,147`) versus `.identity` (`:125-139,308-327`). An upgraded tree lacking `bundle.yaml` is prunable but never "installed", so every pull reinstalls it.
- Check versus upgrade: `check.rs:65-69` resolves the lock's `requested_version` and ignores `held`; `closure.rs:345-350` resolves the manifest constraint and freezes held. `check_reference` (`check.rs:194-238`) is a third rule: no pin test, no closure narrowing.
- `first_pins` (`pull.rs:286-318`) and `disclose` (`upgrade.rs:114-165`) are twins (reprise g633).
- Target: check is `plan(Upgrade, apply = false).moved`, projected; one `install(pin) -> Result<Tree>`, with the lock built only from installs that succeeded.
- Deletes: `check.rs` `latest`/`refresh_all`/`closure_lock` (~110), `move_trees` (~35), one disclosure twin (~35).
- Stored data: none. Test: a table over (held, manifest constraint ≠ locked constraint, tag pin) asserts `check.updates` equals `upgrade(false).changes` identities.

**S21-4. Init rules live in the CLI** (18-F5, D15). VERIFIED for the CLI; daemon side per 18-F5 plus `daemon-api/src/init.rs:271-291`.
- `lib.rs:484-497`: engine validated against the build's own list before any call.
- `:785-790`: `--engine` on an existing project is refused only here, after a preview.
- `:450-480`: the CLI rewrites the daemon's runtime `Choose` (text and choices) from its own container probe; `:501-515` is a CLI-only runtime gate.
- `:558-590`: the default-remote rule and the `personal`, `personal-2` naming.
- `:831`: `bind_project`, a client-side taskloom write with no intent.
- `:839-842`: `pull` and the remotes note are patched into the served message.
- `interview` is launched at two sites (`:848`, `:886`).
- Engine knowledge (L6): `fault.rs` `TokenNotExported` hard-codes `CLAUDE_CODE_OAUTH_TOKEN` and `claude setup-token`; `text.rs:130` hard-codes `claude-code`.
- Doctor: the report is assembled client-side from three sources and spliced before a row found by name (`lib.rs:253-297`, the `"engine-ingestion"` literal at `:290`).
- Target: `InitProject` owns every refusal and need; the preview carries the container capability, and the request carries remotes as typed (the daemon names them). `RunDoctor` answers every row, with the container probe behind a request flag.
- Deletes: ~230 lines of `lib.rs`, 7 `CliFault` variants (~60), and the `ContainerReach`, `Pulling` and `Initializing::bind_project` ports.
- Rulings: 146, owner 2026-11-19, 2026-11-13/14, 128, 64, 152/153. Stored data: none. Risk: the probe takes seconds, so keep it lazy.
- Test: `InitProject { engine: "bogus" }` and `{ engine, existed }` are refused by the daemon with typed refusals; a CLI test with a fake daemon asserts no local rule fires.

**S21-5. surface-cli is half a client; `set_statusline` is production-dead** (18-F6, L5, 19-F7). VERIFIED.
- In process: `hooks_list` (`lib.rs:236-243`), `materialize_diff` (`:329`) and `config_write` (`:387`, an unlocked write of a foreign file).
- `in_process.rs` (68 lines, `cfg(test)`) is a fake daemon whose `update_config` calls `Setup::set_statusline`. That is the only caller in the workspace (`setup-application/src/manage.rs:261`, `library-application/src/package.rs:221,550`).
- The `--undo` preview is fabricated client-side (`:259-274`) instead of using `validate_only`.
- `--surface` is parsed, then discarded (`:315-319,339`), and the daemon parses it again.
- `world.test.rs` (320 lines) copies `setup-application/src/fakes.rs`, which is exported under `test-support` (reprise g15, g22, g86, g97, g186, g335).
- Target: three RPCs (`ListHooks`, `DiffMaterialize`, `WriteForeignConfig` as a foreign step). surface-cli depends on `daemon-proto` only.
- Deletes: `set_statusline` ×3 (~45), `in_process.rs` (68), `world.test.rs` (320 test), the `Setup` parameter and `IntoFailure` (~20).
- Stored data: none. Test: surface-cli builds without `setup-application`.

**S21-6. Answer shapes: stringly views, then a second mapping.** VERIFIED.
- `views.rs` (340) derives `Serialize` with renames and skips. Production JSON never serializes them; only `views.test.rs:19` and `upgrade.test.rs:116` do.
- `status: &'static str` words (`"added"`, `"pulled"`, `"not_tracked"`); `UncheckedRow.reason` is a string that `library-api/src/deps_wire/dependency.rs:288-292` matches back into `Notice::CheckUnparseable`/`CheckUnresolvable`, which deps-application declares but never constructs (`error.rs:342-348`).
- Always-empty fields: `Browsed.warnings` (`registry.rs:217`), `Discovered.errors` (`discover.rs:81`), `CheckedRef.refresh_failures` (`check.rs:236`).
- `saying()` is 55 lines doing one notice prepend per variant (`deps_writes.rs:754-809`).
- `DepsAsk` mixes writes with calls that write nothing, so `called()` needs an "unreachable" arm (`deps.rs:303-313`), and there is an `is_pull` flag where `Hold` counts as a pull (`deps_writes.rs:396-399`).
- Target: plan answers are typed enums (or the `v1` messages directly); split `DepsAsk` into `DepsWrite` and `DepsCall`; notices are a field of one envelope.
- Deletes: serde from views (~70), `saying` (~50), `check_warnings` (~25), three dead fields.
- Stored data: none (the wire is unchanged).

**S21-7. Frontend boilerplate, four crates.** VERIFIED.
- `CliFault::Output`, `output()` and `failure()` are copied in setup-cli, key-cli and container-cli (reprise g392); surface-cli classifies the same failure as `SetupError::Request` (`lib.rs:139-149`); deps-cli uses `AppError::Output` (18-F8).
- Hand-written `Diagnostic` impls (`code`, `args`, samples): setup-cli `fault.rs` 179, key-cli 67, container-cli 54, deps-files `error.rs` 157, deps-application `error.rs` 653. About 1,100 lines that a derive (`#[code("…")]` with fields as args) would cut to ~250.
- `AppError::Output` and `DefaultNeedsName` are CLI faults inside the application enum, constructed only by deps-cli; `MoveStranded` is constructed only by daemon-api.
- key-cli builds its own tokio runtime and has three near-identical arms (`lib.rs:108-148`; reprise g169), while its siblings take a sync `Served` trait.
- Target: `cli_support::output_failure`, one `Served` shape, and a `Diagnostic` derive.

**S21-8. Filesystem helpers in deps-files** (D14c, g4, g163, g193, g233). VERIFIED.
- Four absence rules in one crate: `read_text` (NotFound is None, else error; `lib.rs:99-105`), `kind_of` (any error is None; `:177`), and `is_installed`/`exists` (`unwrap_or(false)`). An unreadable marker is "not a tree" for `find` but an error for `prune`.
- `collect` twice (`installed.rs:178-217`, `local.rs:51-85`); the path-relative join three times (`installed.rs:194-200,251-258`, `local.rs:66-72`); `prune`/`prunable` twins.
- Three relative-path predicates guard one cache: `climbs` (`local.rs:19`), `CachePath::new` (deps-ports), and the "parser has cleaned it" assumption (`cache.rs:92`).
- Target: `Fs::read_opt`/`kind_opt` in rust-support, one `RelPath`, one walker. Deletes ~120 here.

**S21-9. Container naming drift (thin CLI; rules per 19-F5).** VERIFIED for the CLI.
- `--container-tool` (docker|podman) is sent as `runtime` and the `[engine]` argument as `backend` (`lib.rs:98-100,115`), while "runtime" elsewhere means host/container-rootless.
- Build help says "auto-detected" and prune help says "the first available one" (`commands.rs:49,80`): the two rules of 19-F5, documented as a feature.
- Target: one `ContainerTool` resolver in the daemon and one field name. The CLI is otherwise sound.

##### 3. Dead code and one-caller list

- `deps-ports` `DepsFiles::exists` (impls at `deps-files/src/lib.rs:248`, `recording.rs:219`, and the fake): no caller.
- `setup-application/src/manage.rs:261` `set_statusline`: test-only caller (S21-5).
- `deps-application/src/error.rs:342-348` `CheckUnparseable`/`CheckUnresolvable`: constructed only in library-api.
- `error.rs:40,90` `DefaultNeedsName`, `Output`: deps-cli only. `:93` `MoveStranded`: daemon-api only.
- `publish.rs:18` `BUNDLES_IN_REPOSITORY`: re-declares the `deps_ports` constant that `pull.rs:221` uses.
- `registry.rs:23` `done()`: one-line wrapper.
- `setup-cli/src/lib.rs:393` `token_guide()`: wrapper for one variant.
- `surface-cli/src/lib.rs:52-65` `IntoFailure`: one impl, one caller.
- `library.rs:60` `RemoteLibrary::within`: delegates to a pure function; one caller (`library-application/src/profiles.rs:119`).
- `key-cli/src/lib.rs:106` `shown = "this project"`: a constant threaded through three renderers.
- `deps_writes.rs:625` `intend_pull`'s `_root`: unused parameter.

##### 4. Stale docs/comments

- `setup-cli/src/lib.rs:1-2`, `surface-cli/src/lib.rs:1-2`, `container-cli/src/lib.rs:1-2`, `key-cli/src/lib.rs:1`: say "no logic"; setup-cli and surface-cli hold the rules in S21-4 and S21-5.
- `surface-cli/src/lib.rs:2`: says `manage uninstall|hooks|statusline`; they are `project` verbs.
- `container-cli/src/commands.rs:40-42`: "The engine is validated before any daemon is touched"; nothing is validated client-side.
- `deps-application/src/views.rs:1-4`: "deps-cli maps each… until that mapping moves into the daemon (T13)"; it has moved (`ctxloom-daemon/src/deps.rs` via `deps_wire`).
- `deps-files/src/lib.rs:9-10`: "replaces… in one rename"; the code removes the old trees and then renames (`installed.rs:74-84`).
- `deps-files/src/lib.rs:3-5`: the tidemark "saved over" guarantee holds only for the two bypass writers.
- `deps-files/src/installed.rs:249-250`: the doc of `find` is attached to `relative`.
- `deps_writes.rs:20-22`: lock-after-trees guarantee; false for an upgrade whose tree read failed (S21-3).
- `key-cli/src/lib.rs:17-20`: the purge sentence is said twice.
- `deps-application/src/lib.rs:10-12`: "`upgrade` is the one thing that moves a pin"; pull's reconcile also removes pins (`pull.rs:139-141`).

##### 5. Rulings cited

- Step 10c U4 (deps planned where the caller stands, over a recording store): `deps-files/src/lib.rs:13,70`, `recording.rs:1`.
- Step 10b U9 (clean; local bundle move): `setup-cli/src/lib.rs:48,117`, `publish.rs:185`.
- Step 10c U5/U6, D1 (doctor and init reads through the daemon): `setup-cli/src/lib.rs:54,76,120,129,247,406,680,758`.
- Step 10c U10 (foreign writes): `surface-cli/src/lib.rs:67`.
- Owner 2026-11-12 (executable = sidecar declaration; mode never read back): `cache.rs:113`, `publish.rs:97`, `pull.rs:323`, `installed.rs:204`.
- Rulings 110, 111, 117 (the built-in bundle counts as local): `closure.rs:40`.
- Rulings 152, 153 (exit classes; preview exits WOULD_CHANGE): `error.rs:23,118`, `setup-cli/src/lib.rs:229,376`, `surface-cli/src/lib.rs:354`.
- Ruling 146 (init answers ONE message): `setup-cli/src/lib.rs:716`.
- Ruling 128 (interview prompts through the project catalog): `:139`.
- Ruling 64 (a file-only engine authenticates no child): `:859`.
- Owner 2026-11-13/14 (init names its project): `:86`.
- Owner 2026-11-19 (init answers one message; `--remote` naming): `:531`.
- Owner 2026-12-03 (container work is the daemon's): `container-cli/src/lib.rs:48`.
- Rulings 94b, 98, 99 (purge-only verbs; self dev-dependency): `arch-rules.toml:265-270`, key-cli `Cargo.toml`.
- OD-40, B4, T13, OQ-15: `views.rs:3-4,256`. T26: `deps_writes.rs:18`.

**Stale ledger entries in `arch-rules.toml`:**
- `:306` setup-cli → deps-application: no production use (L9 confirmed).
- `:321` setup-cli → reclaim-application: now a dev-dependency only, with no `kind = "dev"`; clean renders `v1::CleanResponse`.
- `:346` setup-cli → isolation-api: reason says "read-back of worktree messages"; the only use is `runtime_words()` in help (`commands.rs:68,118`).
- `:316` setup-cli → init-application: its "retires" condition (questions served by the preview) is already met; what remains is the interview, the terminal ports and constants.
- `:366` surface-cli → surface-api: a normal dependency used only by `cfg(test)` `in_process.rs`.
- `:326` surface-cli → setup-application: omits `config_write` and `SetupError`-as-CLI-fault.

##### 6. Coverage ledger

Read in full:
- **setup-cli**: `lib.rs` 991, `commands.rs` 135, `text.rs` 167, `fault.rs` 179.
- **key-cli**: `lib.rs` 171, `commands.rs` 70, `text.rs` 51, `fault.rs` 67.
- **container-cli**: `lib.rs` 195, `commands.rs` 110, `text.rs` 95, `fault.rs` 54.
- **surface-cli**: `lib.rs` 412, `commands.rs` 150, `text.rs` 105, `in_process.rs` 68.
- **deps-application**: `lib.rs` 173, `cache.rs` 127, `check.rs` 243, `closure.rs` 491, `discover.rs` 88, `error.rs` 653, `library.rs` 150, `listing.rs` 144, `publish.rs` 312, `pull.rs` 434, `refresh.rs` 127, `registry.rs` 232, `upgrade.rs` 226, `views.rs` 340.
- **deps-files**: `lib.rs` 255, `installed.rs` 344, `local.rs` 85, `recording.rs` 226, `error.rs` 157.
- **Outside the slice, in full**: `daemon-api/src/deps_writes.rs` 813, `ctxloom-daemon/src/deps.rs` 439.

Skimmed or partial:
- `deps-application/src/fakes.rs` (937, test-support): outline only.
- `surface-cli/src/world.test.rs`: first 80 lines plus outline. `views.test.rs`: in full. All other tests: not read.
- `read-model/deps` `lib.rs` and the `plan.rs` signatures/docs; `pin-changes/src/lib.rs` head; `deps-ports/src/lib.rs` signatures.
- `compose.rs:15-125`, `ctxloom-wiring/src/commands.rs:30-60`, `hosted_oneshots.rs:165-200`, `daemon-api/src/init.rs:268-292`, `deps_wire/dependency.rs:270-300`.

Not read: `container-application` (19-F5 cited as is), `library-tree` step handling, `Operations::CreateDir`, `carry_out`/`make_step`. The concurrency inventory has no entry for these crates. No builds or binaries were run and no files were written.


---

#### S20 report: session frontends (session-cli, mcp-server, hook-cli, run-cli, ctxloom-cli, ctxloom-presentation)

##### 1. Concept map

- **Verb**: a session command (launch, send, clear, close, stop, restart, keep, title, retitle, answer, trust). Each is one `Caller` method, reached from three surfaces: clap (`session-cli/src/run.rs`), the top screen (`Effect` to `TopAnswers` to wiring) and MCP (`tools.rs::dispatch`).
- **Answer**: the daemon's proto message, printed through `Speaker` (envelope, `ctxloom.v2` lift) by the CLI and as raw `ctxloom.v1` serde JSON by MCP.
- **Watch**: `WatchTop` feeds the screen model (`Screen`, pure) and its two displays (ratatui, text seam); `WatchSession` feeds the wake poster.
- **Need/Answer**: the daemon's question protocol (preview, etag, answers). Really used by `DeleteSession` and `GetTrust`/`GrantTrust`; faked client-side for close.
- **Terminal wake**: a client-held delivery state machine (`Waker` + `wake.rs`), because a terminal session's engine is not hosted by the daemon.
- **Hook**: relay only. The engine codec and the recording are injected; the crate itself computes only the statusline.
- **Speaker**: the one writer, with four modes (Document, Stream, Protocol, Log).

##### 2. Cruft items (ranked)

**S20-1. The terminal wake is a second delivery process model, held in the client.** VERIFIED for `wake.rs` and `waker.rs`; INFERRED for the daemon side (`IssueWake`/`DisarmWake`/`WatchSession` handlers and `caller_wake.rs` not read).
- Evidence: `mcp-server/src/wake.rs:42-130`; `daemon-api-client/src/waker.rs:1-153`; `ctxloom-wiring/src/mcp.rs:88-110` (`--no-wake`, `without_message_notes`, `engine_claude::messaging_wake`); `mcp-server/src/lib.rs:66-88,101-105,121-139`.
- What it encodes: the MCP server process is the delivery agent for terminal sessions, with its own fold (`woken_for`, `armed.seen`, `heard_once`), a 60 s timer and three dropped `disarm_wake` errors (16-F1, 12-F2). "Hosted child versus terminal primary" is carried by a hidden flag plus a builder toggle.
- Lessons in the code: `waker.rs:12-14` (signal lags the issue, so `seen`), `:17-18` (a gone poster's wake is disarmed at first signal), `wake.rs:102-105` (DUPLICATE is never posted).
- Target: the daemon owns every AgentFeed (rule 6). A terminal session registers its messaging socket at bind, and the daemon posts the wake and times it itself. One delivery path, where "hosted" is data.
- Deletes: `wake.rs` 134, `waker.rs` 153, `caller_wake.rs` 162, the `Server` wake/notes plumbing ~45, wiring ~25: about 520 production lines, about 700 test lines.
- Rulings: owner 2026-11-18 (terminal wake), rule 6 R3 (`3bba6e14c`), AgentFeed `Recorded` token (`4ae9e32ae`).
- Stored data: `WakeIssued`/`WakeDisarmed` change issuer (the daemon, not a client command); `SessionSignal.woken/wakes/outstanding_wake` are no longer needed on the wire.
- Risk: the socket must be reachable by the daemon (same host today; a containerised primary needs a path map).
- Test: fold `MessageSent(wake)` on a bound terminal session with a fake AgentFeed; assert exactly one post, and a disarm fact after 60 s of a paused clock, with no client connected.

**S20-2. "A close that takes children must be confirmed" is built client-side from N reads (D14b, 16-F2).** VERIFIED.
- Sites: rule at `daemon-api-client/src/caller.rs:527-576` (breadth-first `GetSession` per descendant; constructs a `v1::Need` in the client); MCP `mcp-server/src/tools.rs:520-531`; CLI `session-cli/src/run.rs:235-241` (never asks); TUI `screen.rs:902,937-953,1496-1501` (`close <harp>? [y/N]`, children not named); wiring `sessions.rs:121-131`.
- Added to the review: `elicit.rs` (113), `tools::answers` and `Elicit` (~45), `lib.rs:258-280` exist in production for this ONE site. Their other two users are test-only tools (`tools.rs:23-31,636-697`), which alone keep `Caller::delete_session`/`create_fragment` (`caller.rs:578-616`) alive.
- Target: `CloseSession{validate_only}` answers `needs` and an `etag` over the open-descendant set; the apply carries etag and answers, as `DeleteSession` does (`run.rs:551-573`). The CLI asks at a terminal, the TUI shows the daemon's question text, MCP elicits.
- Deletes: `close_needs` 50, plus one of the three frontends' confirm paths (~30).
- Rulings: D16, S40, step 10c U11.
- Stored data: none (request/response fields only).
- Risk: low.
- Test: preview a close of A (child B); launch C under B; apply with the old etag is refused `close-plan-stale`.

**S20-3. `child_repurpose` is a three-command saga in the client.** VERIFIED.
- Evidence: `caller.rs:1099-1126` (clear, then title, then send, each its own daemon round trip, with keys derived from one id); `tools.rs:617-634`. A failure after the clear leaves a cleared child with no task and nothing recorded as owed.
- Target: one `RepurposeChild` command on the session aggregate (or a daemon-side process manager), atomic or resumable there.
- Deletes: ~30 client lines, and removes a partial-failure class.
- Rulings: "DRAFT, for the owner's approval" (`tools.rs:85-88`).
- Stored data: a new command; the events can stay `Cleared` + `Titled` + `MessageSent`.
- Test: a daemon that dies after the clear, then restarts; the task is still delivered without the client.

**S20-4. One resource, two JSON renderings; the stub `Session`.** VERIFIED.
- Evidence: the CLI lifts to `ctxloom.v2` (`run.rs:313-324`, `ctxloom-presentation/src/lib.rs:32-37`, commit `9931e95de`). MCP prints the `v1` message's serde directly (`tools.rs:382-384,465-475,516,530`), so enum names differ between `session show --format json` and `session_show`.
- `Written.session` for send and repurpose is `v1::Session{name, ..default}` (`caller.rs:835-838,1118-1121`), printed as if projected (16-F6).
- MCP also appends ad hoc second content blocks (`{"message_id"}`, `{"clear_id"}`, `{"repurpose_id"}`, `queued`: `tools.rs:389-396,540,632`).
- Target: every write answers one typed `v2` response (`session`, `id`, `applied`, `queued`) from the daemon; both frontends print it through the same lift.
- Deletes: `answered_id`, the stub construction, `AlreadyClosed` (`run.rs:181-184`, `error.rs:92-113`); ~60 lines.
- Rulings: 146, OQ-21.
- Stored data: none.
- Risk: MCP output shape changes for agents.

**S20-5. Per-verb hand boilerplate: about 14 sites a verb, "what was done" typed twice.** VERIFIED.
- For `close`: `lib.rs:143-145`; `run.rs:151,235-241,327`; `caller.rs:874` (method), `:1421` (trait), `:1459` (forward); `screen.rs:156` (Effect), `:187` (Confirm), `:902`; `bindings.rs:63`; `screen_run.rs:163-166,431-434`; wiring `sessions.rs:121-131`; `tools.rs:41,83,191,520`; `tools/child_close.md`.
- Nine write verbs across three surfaces is about 110 hand-written sites.
- Outcome sentences are duplicated: `run.rs:211-260,332-337` versus wiring `sessions.rs:86-141` ("its run asked to stop", "already closed", "{id} recorded").
- `ChildWrites`, `AgentDescriptions`, `ApprovalAnswers`, `TrustWrites`, `SessionReads`, `SessionRemovals` each have one production impl (`Caller` or `Client`); they exist as test seams (`run.test.rs:87,950,2401`).
- `TopAnswers` has seven default methods returning "cannot be ... from here" (`screen_run.rs:133-171`) and one production impl.
- Target: one verb table (name, args schema, client call, outcome message id), from which clap, the MCP tool list, the TUI effect and the outcome text are derived. Outcome words become catalog ids on the daemon's answer.
- Deletes: ~350 production lines across session-cli, wiring and tools.rs.
- Risk: medium (macro or table design).
- Test: for each table row, the CLI text, the TUI status line and the MCP text come from the same message id.

**S20-6. Name resolution and session reads: two clients, four resolvers (16-F5).** VERIFIED.
- Sites: `Caller::target` `caller.rs:383`; `client::session_named` `client.rs:268` (its doc admits "the same reading `Caller::target` gives it"); `top.rs:204-215` (string `format!` and `split("/sessions/")`); `transcript list --session` filtered client-side with a fabricated `SessionNotFound` (`run.rs:804-816`).
- `harp_of`/`last` have four copies with two fallbacks: `run.rs:340`, `render.rs:39` (`unwrap_or(name)`) versus `approvals.rs:128`, `screen.rs:420` (`unwrap_or_default`); `top.rs:371` is a fifth, inline.
- `EVERY_PROJECT` is declared in `caller.rs:41`, `session_client.rs:22` and the daemon's `server.rs:38`.
- Reads go through `Client` for the CLI (`session_client.rs:398-507`) and `Caller` for MCP (`caller.rs:425-520`).
- MCP's `parent` alias is resolved client-side with a cached owner in a `Mutex` (`caller.rs:393-422`).
- Target: requests carry `{project context, session word}`; the daemon resolves the word (harp, full name, `parent`) once. One read client.
- Deletes: ~120 lines.
- Stored data: none.
- Test: a table of words (harp, full name, foreign project, `parent`, malformed) gives identical answers through `GetSession`, `SendMessage` and `WatchTop`.

**S20-7. The delivery word (16-F8).** VERIFIED.
- Sites: `lib.rs:253-263` (clap enum, no default) plus mapper `run.rs:345-352`; `screen.rs:1084-1094` (empty means wake; emitted as a `String`); wiring `sessions.rs:86-88` (re-parses what the screen validated, with a second copy of the error sentence); `tools.rs:162,493-505` (absent means wake); `caller.rs:252`; `daemon-api/src/actions.rs:33`; and the reverse at `sessions/src/daemon.rs:59`.
- Target: the proto enum end to end; `Effect::Send{delivery: Delivery}`; the default (wake) stated once in the daemon's request handling.
- Deletes: ~40 lines.

**S20-8. Top: the daemon's filter redone, and "no project here" faked by the client.** VERIFIED in slice; the daemon side per 16-F7.
- Filter: `screen.rs:621-640` versus the `WatchTopRequest` fields built at `top.rs:217-232`. The typed `f` filter stacks silently on the flag filters.
- `--ended` reopens the watch (`Effect::Reopen`, `screen_run.rs:248-252`) while the others filter locally: two mechanisms.
- Sort is done at `top.rs:370-391` (which clones every session for each `rows()` call at `screen.rs:650-657`), and the tree order separately at `:659-689`.
- New: wiring's `Nothing` feed fabricates an empty `Snapshot` where the directory is in no project. It is then covered by `reopened_when_idle`, `REOPEN_AFTER_TICKS` (`top.rs:36`; a literal `10` at `screen_run.rs:378`), the `reopened` flag and `said_as_changes` (`top.rs:425-455,485-526`): a poll standing in for a push.
- Target: `WatchTop` accepts a scope the daemon may not know yet and pushes when it appears; filters are either all request fields (`UpdateTopFilter`) or all local, not both.
- Deletes: ~110 lines plus the `Nothing` feed.

**S20-9. Two log renderers, and engine-adapter data keys read in the CLI (16-F3, L6).** VERIFIED.
- `render.rs:356-376` (join/place; the only caller of `session_index::conversation`, reached through the `daemon_api_client::conversation` re-export, 16-F9) versus `log_text.rs:22-49` (entry by entry).
- `log_text.rs` reads `extra["<engine>.summary|result|exit|path"]` at `:29,60,77,98,110,134,183,230-245`. `screen.rs:1607-1613` parses `input_excerpt` JSON for Bash `command`.
- Target: the engine adapter writes neutral `summary`/`result`/`exit` fields on `LogEntry`; one renderer `text_of`, with `transcript show` as a filter over it.
- Deletes: ~40 lines plus the key convention.
- Stored data: the `LogEntry.extra` key shape (an upcaster, or keep reading old keys).

**S20-10. Claude's permission protocol lives in mcp-server and session-cli (L6).** VERIFIED.
- `approval.rs:84-111` (`server/discover`, `notifications/cancelled` sniffed off the raw transport ahead of rmcp); `:154-203` (`updatedPermissions`, `localSettings`, `behavior`); `lib.rs:210-255`.
- `session-cli/src/approvals.rs:107-125` maps "claude option" ids to labels.
- States are strings: `"waiting"`, `"answered"`, `"expired"`, `"allow_always"` (`approval.rs:171-173`, `lib.rs:233`, `screen.rs:583,1545`); `session.wake` is `"not answered"`/`"outstanding"` (`render.rs:163-166`, written at `daemon-api/src/watch.rs:95-96`).
- Target: proto enums for approval state, option kind and wake; the engine adapter owns `answer_of`/`rule_for` and option labels (the daemon already ships `ApprovalOption.label`).
- Deletes or moves: ~110 lines.

**S20-11. Diagnostic and runtime boilerplate.** VERIFIED (counted).
- Hand `Diagnostic` impls with code/args/samples: `session-cli/error.rs` 155, `text.rs` ~215, `tools.rs:220-287` 67, `mcp-server/lib.rs:403-477` 75, `approval.rs:114-146,205-217` 46, `hook-cli/error.rs` 133, `run-cli/lib.rs:190-224` 35, `ctxloom-cli/error.rs` 117. That is about 840 lines; a derive (`#[code("…")]` on variants, fields as args, samples from `Default`) leaves about 150.
- The `new_current_thread` builder is copied six times in session-cli (`run.rs:113,170,363`; `approvals.rs:46`; `trust.rs:76,153`) and again in wiring `sessions.rs:295`.
- Two text regimes in one crate: catalog `Text` (`text.rs`) versus literal English (`run.rs:211-290`, `render.rs`, `screen.rs`, `log_text.rs`).
- Test fixtures: four hand fakes of `DaemonApi` in mcp-server tests (`tools.test.rs:227`, `wake.test.rs:66`, `lib.test.rs:84,311`) and `Fake`/`Reads`/`Writes`/`Daemon` in session-cli. A shared in-memory `DaemonApi` in daemon-api-client's test-support is missing.

**S20-12. Smaller.** VERIFIED.
- `trust.rs:113-116`: the grant carries the etag, the revoke carries none.
- `ctxloom-cli/src/run.rs:143-151`: the generic line parser special-cases the noun `"loadout"`.
- `run.rs:178`: `Flags.trusted: false` is supplied by the client.
- `run-cli/src/lib.rs:128-140`: `engine` is passed twice (`RunRequest.engine` and `OneShot.engine`, with `engine_named: false`); `distill: None` and `titling: None` are "the other mode" options.
- The `purge` cargo feature has 70 `cfg` sites workspace-wide (rulings 94, 94b, 98).
- `ctxloom-presentation/src/lib.rs:75,338,370`: `Document::of` exists and is bypassed twice.

**Slice questions answered directly.**
- **MCP versus CLI:** writes go through the same `Caller` methods (the CLI through the `ChildWrites` forwarder). They differ in:
  - close asks on MCP only;
  - `AgentRequired` is an MCP-only client rule with an extra `agents()` read (`tools.rs:554-562`);
  - `engine` is not settable from MCP;
  - `child_repurpose` is MCP-only, while `stop`, `restart`, `keep` and `title <text>` are CLI/TUI-only;
  - reads use different clients.
  - Whether the CLI's `child_caller` is `.outboxed` like MCP's was not checked.
- **hook-cli:** it relays `service.execute` and `Recording::record`. It computes only the print, flush, ack order (`execute.rs:30-49`, owner 2026-11-19) and the statusline render. The two counts (waiting asks, held outbox records) are computed in wiring (`sessions.rs:186-203`, owner 2026-12-04). It holds no engine knowledge except the `StatusPayload` shape, which is "Claude Code emits exactly this" (`hud.rs:22-24`).
- **TUI:** the key thread polls at 100 ms with a stop flag (`tui.rs:496-516`). The dead-thread and Ctrl-C issues are 16-F10; raw mode is restored by `Drop` (`tui.rs:94-101`), which is sound. The scripted seam's stdin thread is never joined (`top.rs:267-273`, test builds only).
- **Presentation:** it is one writer. The ad hoc exceptions are `ctxloom-cli/src/run.rs:81,335,357` (usage, help and version written raw, by design), the `tui.rs:138-141` BEL, and the hook's stdout.

##### 3. Dead code and one-caller list

- `hook-cli/src/error.rs:8-12` `HookError::UnknownEngine`: constructed only in its own samples.
- `hook-cli/src/execute.rs:71` `execute`: no caller outside tests; `execute_recording` is the one used.
- `hook-cli/src/lib.rs:31-35`: the `acknowledge`, `bar_color`, `context_bar`, `render`, `StatusPayload`, `asks_waiting` and colour-constant re-exports have no external user.
- `hook-cli/src/lib.rs:56-64` `HookVerb`: an enum of one.
- `daemon-api-client/src/caller.rs:788` `Caller::send`: one caller, a test; its doc names a `child_send` tool that does not exist.
- `caller.rs:578-616` `delete_session`, `create_fragment`: test-support tools only.
- `mcp-server/src/tools.rs:34` `TOOL_NAMES`: exported, no production reader.
- `ctxloom-cli/src/extension.rs:48` `NoExtension`: tests only.
- `session-cli/src/top.rs:56-58` `--all`: accepted and inert, except in a usage refusal.
- `session-cli/src/bindings.rs:112-119` `scope_rows`, `general_rows`: wrappers with one caller each.
- `ctxloom-presentation/src/lib.rs:360` `document_failed`: one caller (setup-cli).
- `ctxloom-presentation/src/lib.rs:271` `pending_with`: one caller.
- Hidden: the `hook` noun, `mcp serve`, `--no-wake`.

##### 4. Stale docs and comments

- `session-cli/src/top.rs:16`: "The full-screen form is not built"; it is (`screen.rs`, `tui.rs`).
- `top.rs:1,149-157`, wiring `sessions.rs:280`: "(DRAFT)" on shipped behaviour.
- `top.rs:112-117`: two doc comments are fused onto `reopened_when_idle`; `within`'s doc is lost.
- `top.rs:15`: "Filtering and scope are the daemon's"; the screen also filters.
- `render.rs:351-353`: "the one joiner and placer `ctxloom top` shares"; top does not use it.
- `session-cli/src/lib.rs:5-26`: the verb list omits `stop` and `restart`; `:38-39` says adopt and asks "arrive with S10 and S12", but asks exist.
- `hook-cli/src/lib.rs:15-17`: "`mail-drain`, `mail-peek` and `permission` arrive..." is a superseded plan.
- `screen.rs:1464-1468`: the doc of `status_lines` sits on `groups`.
- `ctxloom-cli/src/lib.rs:20-22`: exits "1 would change, 10, 20, 21"; `commands.rs:60-62` says 17/16; `error.rs:42-43` says "20 ... 32"; `session-cli/src/error.rs:32` says "48 ... 32". Three number sets; the `Exit` constants are in an external crate I did not read.
- `ctxloom-cli/src/lib.rs:22`: "`-v` is accepted everywhere"; no such flag is declared.
- `ctxloom-presentation/src/lib.rs:8`: names `transcript show --follow`; there is no such flag.
- `mcp-server/src/lib.rs:3`: "It holds no store and no state"; it holds `Cancels`, the `Waker` and the cached parent.
- `screen.rs:785,1036`: "the filter prompt" now covers five prompts.

##### 5. Rulings cited

- 98 (also 94, 94b in `Cargo.toml`): `session remove` destroys, behind the `purge` feature: `lib.rs:36`, `run.rs:539`.
- 104: authored files are warned of, never refused: `run.rs:588,708`.
- 115: `run --session` resumes: `run-cli/src/lib.rs:44`.
- 142: trust and asks verbs: `trust.rs:1`, `approvals.rs:1`.
- 146, OQ-21: JSON is the message's proto3 JSON: `lib.rs:45`, `run.rs:452`, `tools.rs:381`.
- 149, 152, 153: exit classes and `--detailed-exitcode`: `run.rs:41`, `ctxloom-cli/src/error.rs:1`.
- 150: rmcp: `mcp-server/src/lib.rs:1`.
- 73b, 73i: refusals listed in check order: `run-cli/src/lib.rs:26`.
- 57: the agent is resolved on the engine asked for: `run-cli/src/lib.rs:127`.
- Owner 2026-11-08: one hook form, `hook <engine> execute <name>`: `hook-cli/src/lib.rs:6`.
- Owner 2026-11-12: the daemon runs removals: `lib.rs:49`.
- Owner 2026-11-14 and 2026-11-16: tool and ask texts verbatim: `tools.rs:70,78,89`, `text.rs:5`.
- Owner 2026-11-18: terminal wake: `wake.rs:1`.
- Owner 2026-11-19: print, flush, then ack: `execute.rs:27`.
- Owner 2026-11-20: a one-shot reply is contained off a terminal: `run-cli/src/lib.rs:180`.
- Owner 2026-11-24: ask icon; 2026-11-30: row label: `screen.rs:40,56`.
- Owner 2026-12-02: child denied-tools sentence: `tools.rs:79`.
- Owner 2026-12-04: held count read from the local spool: `hud.rs:9`.
- s4-Q1: `child_launch` over `CreateHandOff`: `tools.rs:5`.
- s4-Q14, H3, H4, H-Q8: the hold is the client's; gap lines: `run.rs:100,600,719`, `render.rs:348,386`.
- D16, S40, step 10c U11: needs and elicitation: `tools.rs:522`, `elicit.rs:1`.
- S45, S46: MCP identity from `CTXLOOM_SESSION`; the tool list.
- S55: the title is not the harp: `lib.rs:39`.
- s3-Q5, E2: the premise index is rendered at the edge: `tools.rs:481`.

##### 6. Coverage ledger

Read in full, production:
- **session-cli:** `lib.rs` 476, `bindings.rs` 130, `error.rs` 155, `approvals.rs` 169, `trust.rs` 226, `text.rs` 257, `log_text.rs` 331, `render.rs` 435, `run.rs` 825, `screen.rs` 1700, `screen_run.rs` 478, `top.rs` 543, `tui.rs` 559.
- **mcp-server:** `lib.rs` 481, `tools.rs` 701, `wake.rs` 134, `elicit.rs` 113, `approval.rs` 221.
- **hook-cli:** `lib.rs` 90, `capture.rs` 55, `execute.rs` 113, `hud.rs` 168, `error.rs` 133.
- **run-cli:** `lib.rs` 228.
- **ctxloom-cli:** `lib.rs` 41, `extension.rs` 65, `error.rs` 117, `commands.rs` 184, `run.rs` 442.
- **ctxloom-presentation:** `lib.rs` 400, `log.rs` 66.

Tests were skimmed by name and fixture list only; no test body was read.

Outside the slice:
- Read in full: `daemon-api-client/src/waker.rs`.
- Read in part: `ctxloom-wiring/src/sessions.rs` (30-235, 280-480), `top.rs` (150-225), `mcp.rs` (28-112); `daemon-api-client/src/caller.rs` (240-262, 374-445, 500-600, 780-895, 1085-1135), `client.rs` (255-290).
- Not read: `daemon-api/src/top.rs` (the WatchTop filter; relied on 16-F7), `caller_wake.rs`, `session_client.rs` bodies, the daemon's wake handlers, cli-support's `Exit`.


---

### S24 report: protos, architecture docs, upcasters

#### 1. Concept map and fact ownership

Thirteen aggregates. Counts are commands / facts / events as the protos define them.

| Aggregate (stream) | Commands | Facts | Events |
|---|---|---|---|
| **sessions** (one per session) | 19: Mint, SetKept, SetSessionTitle, SuggestTitle, RequestRetitle, AdoptRotations, RecordEnd, Resume, Rehost, RequestRestart, Close, SendMessage, ClearChild, LaunchChild, EndChild, ForgetChild, IssueWake, DisarmWake, DeliverMessages | 10 own (BindEngineSession, RecordTitleFailed, RecordIncarnationEnded, RecordLoadout, RecordChildLaunchFailed, RecordWatchOpened/Closed, RecordClearHanded, RecordOneShotHanded, scheduler's RecordAlarmReached) + 3 outbox + 23 in capture.proto | about 62, two RETIRED (StopOrdered, SessionEnded) |
| **runs** (per incarnation) | EnqueueRun, QueueTurn, RequestStop, NotifyHolder | 20: runner attached/started, turn started/fed/completed/failed/cut, run exited, launch failed/orphaned, runner lost, summary/final reported, lease taken/renewed/released/graced, launch prepared, distill written, title written, run noticed | 24 |
| **approvals** (per ask) | AnswerApproval | RecordApprovalAsked, RecordApprovalWithdrawn, RecordAlarmReached | Asked, Answered, Expired, Withdrawn |
| **approval-names**, **session-names**, **project-names** | one Claim each (session-names also Release) | none | Claimed (+Released) |
| **projects** | NameProject, RegisterProject, RemoveSession | RecordSealKeySeen, RecordRemovalStepDone | 6 |
| **trust** (per project) | GrantTrust, RevokeTrust | none | Granted, Revoked |
| **library** (per tree) | ReplaceFile, CreateDirectory, TrashPath, MovePath, PurgeTrash, RunSequence | RecordTreeObserved, RecordTreeListed, RecordBundleExported, RecordStepDone/Failed, RecordTreeInstalled | 8, one RETIRED (HomeRepositoryMade) |
| **user-settings** | none | RecordSettingsObserved | SettingsObserved |
| **scheduler** (per target) | ArmAlarm, CancelAlarm | RecordAlarmDue | Armed, Cancelled, Fired |
| **distill-run**, **store-migration** | none | one "handed"/"applied" fact each | one each; state is one bool |

- The ruled `AgentLaunched` is not in this tree. `ChildLaunched` is still on the owner's stream; `OwnLaunched` exists only on another branch (4d567b303).
- `ctxloom.v1` holds the API plus three client-side file formats (held, discovery, give-up). `ctxloom.v2` is a mirror of the API.

#### 2. Cruft items, ranked

**S24-1. The launch family: the child's data lives on the owner's stream. VERIFIED (protos); client path INFERRED from L4.**
- Evidence: `proto/ctxloom/sessions/v1/daemon.proto:141-199` and `:436-458`. `LaunchChild`/`ChildLaunched` carry the child's harp, engine, prompt, agent, client_program, settings_places, sealed env, title, runtime and workspace. `MintSession` (`sessions.proto:193-229`) restates six of them.
- The owner's `children` list has three removal events (`ChildEnded`, `ChildForgotten`, `ChildLaunchFailed`) and two commands that exist only to maintain it.
- `CreateHandOff` (`v1/daemon.proto:2527-2596`) stores nothing ("NOTHING is kept"). It returns sealed env for the client to carry back into `LaunchChild` through `Handle`, with client-set `trust` and `delegation_limit` (L4).
- Target: one `LaunchAgent` RPC with intent only; the daemon stamps trust, limit, env and program. One `AgentLaunched` on the launched session's stream with an optional owner. Children are derived from `owner` and `SessionClosed`.
- Deletes: LaunchChild, ChildLaunched, EndChild, ForgetChild, RecordChildLaunchFailed and their events, Child, TargetTrust, CreateHandOff, HandOff, HandOffValue, `SessionState.children`. About 180 proto lines per package; Rust handlers INFERRED at about 600.
- Rulings: D19, D26, K2, P3 (2026-11-25), D25, and today's AgentLaunched ruling.
- Stored data: `ChildLaunched`, `ChildEnded`, `ChildForgotten`, `ChildLaunchFailed`, `SessionMinted` and the session snapshot all need an upcaster. A plain upcaster cannot move an event across streams, so this needs a store migration under the `store-migrations` marker. Risk: high.
- Test: fold an owner stream with no child events and a child stream holding `AgentLaunched{owner}`; the owner's children read model lists it; the delegation limit is refused with a client-sent limit of 99.

**S24-2. `ctxloom.v2` is a 9,329-line mirror of v1. VERIFIED by diff.**
- Evidence: the diff of `proto/ctxloom/v2/{daemon,library,launch,needs}.proto` against v1 is enum prefixes, the service name and `Get*Response` wrappers.
- `daemon-proto/build.rs` (612), `lifting.rs` (266) and `lib.rs` (437) carry the lift.
- API messages are also stored data: `HeldCommand.request` (`held.proto:112-115`) is an `Any` of a request, and `PreparedLaunch.launch` and `DistillWritten.end` (`runs.proto:880-908`) hold raw `ctxloom.v1` bytes.
- Target: one API package. Stored shapes never embed API messages; a held command holds the domain CommandBook only.
- Deletes: about 9,300 proto lines plus roughly 900 Rust (INFERRED: lifting and bridge not read).
- Rulings: 2026-12-05 "v2 beside v1", D23. Stored data: held files need a `CTXHELD\x04` step; `LaunchPrepared` and `DistillWritten` need an upcaster. Risk: the editor client offers v1 only.
- Test: one served package; a held `\x03` file with a v1 `Any` request flushes as a DUPLICATE-safe book.

**S24-3. Two write routes and two delivery records. VERIFIED (protos).**
- The header at `v1/daemon.proto:21-38` says "DOMAIN WRITES ARE NOT HERE" twice, once "EXCEPT FOUR".
- Clients still send SetSessionTitle, SetKept, ClearChild, LaunchChild, RequestRestart, IssueWake, GrantTrust, RevokeTrust and RecordApprovalWithdrawn through `Handle` with client-built ids, roots and evidence.
- `AcknowledgeHookDelivery` is the `DeliverMessages` command as an RPC. `RedeliverContext` is a strict subset of `DeliverHookContext`; its client method has one caller (`session_client.rs:245`). `HookContext.delivered` is documented as "no longer set" (`:1964`).
- "Delivered" is recorded two ways: `MessagesDelivered` on the session stream for a primary, and `TurnQueued`/`MessagesJoined`/`TurnFed` on the run stream for a hosted child. `SessionState.pending_messages` is drained only by the first (7b-F4, D1, D2).
- Target: every client write is an intent RPC and the coordinator is not client-facing. One `MessageDelivered{ids, by}` fact on the session stream for both media.
- Deletes: the user gate and allowlist, client command-id and root builders, RedeliverContext, `record_unwakeable`. INFERRED at about 1,500 Rust lines.
- Rulings: T16/S1, 2026-11-30 (the four actions), S21/S41, 2026-11-19 (ack), 2026-12-05 (TurnFed). Stored data: `TurnFed` and `MessagesDelivered` upcast; risk on at-least-once semantics.
- Test: a table over (primary, hosted) x (wake, steer); each ends with one `MessageDelivered` and `pending()` empty.

**S24-4. Client-supplied evidence the aggregate decides on. VERIFIED (protos).**
- `GrantTrust.etag` and `.current_etag` are both client-computed (`trust.proto:75-80`, 7b-F8); `Actor.user` likewise.
- `ResolveProjectRequest.project_id/root/git_common_dir/root_commit` (`v1/daemon.proto:1023-1036`) feed `RegisterProject`'s identity refusal.
- `CreateRunRequest.holder`, `RecordLeaseTaken.holder`, `RecordWatchOpened.watcher` (`mcp:<pid>`) and `RecordRunnerStarted.pid` are self-named identities.
- Every `requester` is "set by the client and taken as sent".
- `InitProjectResponse.additional_remotes_note` and `.pull` are response fields "set by the client" (`:1145-1159`).
- `EnqueueRun.session_runtime` is `String::new()` at all four production sites, and `QueueTurn.prompt_ref` at its only one.
- Target: requests carry intent and a place (cwd); the daemon resolves and stamps. A holder is a daemon-minted lease token.
- Deletes: about 15 fields. Rulings: S21, S41, D13, "one principal". Stored data: none for request fields; `TrustGranted.actor` stays.
- Test: `GrantTrust` with a forged `current_etag` equal to `etag`, after the settings changed, is refused PlanStale.

**S24-5. Rule-6 once-gates are six facts and two one-bool aggregates. VERIFIED (protos).**
- ClearHanded, OneShotHanded, WakeIssued, ContextRedelivered and OutboxNoticeSaid sit on the session; LaunchPrepared on the run. `DistillRunState` and `StoreMigrationState` are each one bool on a stream of their own.
- A titler's gate is on the session stream while a distiller's is its own aggregate.
- Target: one `Handed{gate, key}` fact on the stream that owns the effect; a distill run's gate on its run; the migration marker is the same shape.
- Deletes: the distill-runs domain and three message pairs, about 300 lines. Rulings: rule 6, D28 (2026-12-05), 2026-12-05 (migrations). Stored data: five event types upcast to one.
- Test: a property over every gate: record twice, the second is DUPLICATE and mints no `Recorded`.

**S24-6. Capture has three hand-kept shapes per observation. VERIFIED.**
- `capture.proto` holds 23 `RecordX`/`X` pairs with identical fields, and the 5-line `extra` comment is pasted 16 times.
- `v1/daemon.proto:2148-2460` adds 20 `Log*` arms; `LogSubagent`, `LogTask` and `LogElicitation` merge pairs with a `State` enum, showing the pairs are one thing.
- `RecordContextRedelivered` and `RecordLibraryChanged` are in capture.proto but are the daemon's own facts.
- `RecordTurnFailed` names two different facts (session capture and runs). `TurnEnded`/`TurnFailed` on the session shadow `TurnCompletedRecorded`/`TurnFailedRecorded` on the run.
- Target: one `Observed{oneof kind, extra}` used as fact payload, event and log entry.
- Deletes: about 500 of 784 lines, about 300 in daemon.proto per package, plus hand mappers (INFERRED 800 Rust). Ruling: ruling B (sizes and digests only). Stored data: 23 event types upcast; heavy on replay cost.
- Test: one golden fact round-trips fact to event to `LogEntry` with no per-kind mapper.

**S24-7. Value types duplicated across packages. VERIFIED.**
- `SessionRef` (sessions, approvals) and `Requester` (runs); `Delivery` and `TurnDelivery`.
- `ChildProgram`/`ClientProgram`/`Client.program*`; `ChildEnvEntry`/`EnvEntry`+`SealedValue`/`HandOffValue`/`EnvVar`; `SealedField`/`SealedSetting`.
- `Grant`/`SessionGrant`; `Rotation`/`SessionRotation`; `OutboxPhase`/`SessionOutbox.Phase`; `ApprovalOption` twice.
- `PlanStale` three times (trust, library, v1); `OneChangePerCall` twice, though the library one "Replaces daemon.proto's" (`library/v1/library.proto:696`).
- Four code-plus-args shapes: `Notice`+`NeedArg`, `RunDiagnostic`+`DiagnosticArg`, `Cause`, `RunEnd`. `RunDiagnosis` repeats five `RunEnded` fields; `FatalFinding` and `Finding` overlap.
- `RemovalRefusal.Reason` restates the five projects refusals.
- Workaround encoded: "a wire crate generates one package".
- Target: a `ctxloom.common.v1` package with SessionRef, Sealed, Diagnostic and Delivery. Deletes: about 20 messages and their converters. Stored data: wire-compatible when field numbers are kept. Risk: low.

**S24-8. Run lifecycle on the session stream, and title state across both streams. VERIFIED (protos).**
- IncarnationOwed/Ended, RestartOwed, `open_incarnation`, `rehosted_at`, `incarnation_lost_at` and `LoadoutRecorded{incarnation}` on the session mirror RunEnqueued/RunEnded (D9, carried by hand at nine sites).
- Titling spans `OneShotHanded`, `TitleFailed`, `TitleRetryDue` and seven `title_*` state fields on the session, plus `TitlePurpose` and `TitleWritten` on the run.
- `RunEnded` has seven terminal producers, three of them sweep-era (`RecordRunnerLost`, `RecordLaunchOrphaned`, lease expiry) with lock-era docs.
- Target: the session owes and the run reports; `RunEnded` is the one end and the session's fold of it is derived by a policy in one place.
- Rulings: 85, 101, 115, S47, 2026-11-20. Stored data: IncarnationEnded stays. Risk: medium.

**S24-9. Per-noun twins in the library API. VERIFIED by diff for the pairs named; the rest of the file was surveyed structurally.**
- Create/Update/Delete/Distill for Fragment and Command are identical after renaming. `EnableCompanion`/`DisableCompanion` and `HoldDependency`/`ReleaseDependency` requests are identical.
- `ListSessions`/`SearchSessions` share a response. `ImportSealKey`/`ReplaceSealKey` and `Materialize`/`UninstallManage` are pairs.
- 67 write responses share one nine-field house shape. About 110 messages carry the `reserved 94..97` tombstone (about 220 lines per package).
- Target: `Item{kind}` methods and one `WriteResult`. Deletes: about 2,000 lines per package. Rulings: OQ-9 pins a response per method; T22 pins "mirrors the CLI"; both would need reopening.

**S24-10. The session upcaster is registered by hand at four sites. VERIFIED.**
- `core_link.rs:305` and `:467` ("A new upcaster belongs in both", `:297`), `sessions-application/src/registry.rs:13`, `run-launcher/src/fakes.rs:53`.
- `upcast.rs:36-40` treats every payload as version 0 (7b-F8), so each step must be idempotent for ever.
- Three retired events are kept as decode stubs, although `core_link.rs:463` says "never a decode tolerance in a reader".
- Target: one `sessions::registry()` that is the only constructor; a version stamp on the page.
- Test: a domain registered without its upcaster does not compile or fails a single test.

#### 3. Dead code and one-caller list

- `sessions.proto:373` AdoptRotations/SessionAdopted: handler only, no production sender.
- `sessions.proto:387` RecordEnd/EndRecorded: sole sender is the test-support seed (`ctxloom-daemon/src/seed.rs:406`).
- `sessions.proto:697` StopOrdered, `capture.proto:295` SessionEnded, `library/v1/library.proto:616` HomeRepositoryMade: retired, never emitted.
- `runs.proto:702-726` RecordSummaryReported/RecordFinalReported: `ModelFact` is constructed nowhere outside `runs-application/src/facts.rs`.
- `library/v1/library.proto:163` RecordTreeObserved as an external fact: `observation_book` (`library-tree/src/key.rs:119`) has no production caller; only RecordTreeListed is sent.
- `v1/daemon.proto` GetRemote: appears only in the stub table (`daemon-proto/src/lib.rs:194`).
- UninstallManage: no client-side reference found by grep.
- `TopWaiting`: a wire message the daemon never sends (`session-cli/src/top.rs:396` only).
- `projects.proto:310` SessionLockHeld: dead (7b-F8). `LogLifecycle.RESTART_OWED` and the RESTART_REASON_CONTEXT/CONFIG values are "Stage 2b" and never emitted (INFERRED from proto text).
- Runtime fields "read by nobody yet": ResumeSession.runtime, RehostSession.runtime, MintSession.runtime.
- `Daemon.clients` ("not counted yet, so 0"), `Session.etag` ("not filled yet"), `Discovery.started_at` ("Not written yet").
- `discovery.proto`: read-only legacy format; its registry has one version and no step (`run-ports/src/discovery.rs:181-193`).
- `proto/io/angzarr/scheduler/fixture`: test-only domain compiled in the production proto tree.

#### 4. Stale docs and comments

- `v1/daemon.proto:3-13`: says "every other method answers UNIMPLEMENTED"; the library RPCs are served (INFERRED: server not in slice).
- `v1/daemon.proto:36-38`: says the gate "STAMPS on admission"; the user gate stamps nothing (L4).
- `v1/daemon.proto:91-99`: lists fields 94-96 env/presentable/globals; they moved to `Caller` at 98.
- `v1/daemon.proto:113`: names `just lint-api` and api-linter; no such recipe exists, v2 says buf and `lint-proto`.
- `v1/daemon.proto:680`: says `run_ports::AgentFeed`; the crate is `agent-feed-port`.
- `v1/daemon.proto:270-277` and `:51`: describe a hand-off as created and written; it is a pure echo.
- `needs.proto:3-4`: says "No build.rs lists this file"; `daemon-proto/build.rs:54` does.
- `launch.proto:114`: env from "a child's hand-off file"; the file is deleted (`sessions/v1/daemon.proto:173-177`).
- `launch.proto:93-97`: a one-shot is `claude -p`/`opencode run`; `approvals.proto:30-31` says an opencode one-shot runs over ACP. Both predate the one-process ruling.
- `discovery.proto:3-9` and `give_up.proto:6-7`: say the daemon writes protobuf; it writes a JSON local-record.
- `discovery.proto:5` and `held.proto:10` say "`CTXLOOM_DATA_DIR` first, then `HOME`"; `docs/clients.md:52-55` says the account home, "never `$HOME` and never `CTXLOOM_DATA_DIR`" (D6).
- `sessions/v1/daemon.proto:194-196`: "nothing reads them yet"; the same command declares `IsolationAxisInvalid` and `LessContainedChild`.
- `runs.proto:1-10`: "S5 carries the in-process subset". `:677-694`: RunnerLost and LaunchOrphaned are judged by "lock free"; `:728-737` says nothing probes a lock.
- `library/v1/library.proto:30-37`: every read runs git; `:49-52`: the library is git-free.
- `approvals.proto:1` and `trust.proto:1`: "DRAFT", though compiled and served.
- `docs/architecture.md:100-120`: `Gate` lists `OneShotHanded` but the token table has no row for it, and `DistillHanded` is not mentioned.
- `docs/architecture.md:340-344`: the refusal list omits `CallPackageUnoffered` (`v1/daemon.proto:3172`).
- `docs/architecture.md:323` and `:343`, `docs/clients.md:182`: "no `ctxloom.v1`"; own clients offer v2 (INFERRED: `negotiate` not read).
- `docs/clients.md:115`: the pin is `certificate`; the JSON field is `cert` (`:64`).
- `docs/clients.md:146`: an empty heading. `:332`: lists "rename"; there is none (SetSessionTitle).
- `docs/clients.md:224-226`: the drain exceptions list is wider than `v1/daemon.proto:163-171` and `:3206`.

#### 5. Rulings cited in this slice

- Rule 6: gate facts; `sessions/v1/daemon.proto:390`, `:411`, outbox, distill_runs.
- 2026-12-05: TurnFed (`runs.proto:571`); D28 distill-runs; store-migrations; v2 beside v1 (clients.md).
- 2026-12-04: upcast, do not hard-migrate (the fragment).
- 2026-11-30: the four action RPCs. 2026-11-28: LaunchPrepared, DistillWritten.
- 2026-11-27 (P5): leases and watches replace locks; ContextOwed decided by the session; seal keys; `engine_env` templates.
- 2026-11-25 (P3): the launch spec and inputs ride the event; the stream holds library content; user settings.
- 2026-11-19: at-least-once hook ack. 2026-11-18: `Caller` at 98; git-free library; the terminal wake.
- 2026-11-17: Grant journaled; DaemonHomeGone. 2026-11-15: stop latch removed; resume reopens.
- 2026-11-04: bind is a fact; a mint owes an incarnation; claims are advisory.
- Rulings 73 and 73b-73i (LaunchRefusals), 85/92/93/95/100 (locks and ends), 98/101/102 (reserved state fields), 115 (resume), 127/128, 132/142 (drafts), 134 (posture deleted), 146/147.
- D11/D12 (delivery), D19/D26/K2 (owner link), D21-D (answer inline), D23 (enum lint), OQ-4 to OQ-21 (library AIP), OD-52/54/62 (drain), S42 (harps permanent), T22, T29.

#### 6. Upcasters that exist

| Stored shape | What it lifts | Where |
|---|---|---|
| `sessions.MessageSent` | delivery INFORM(1) to WAKE with a note prefixed | `crates/core/domain/sessions/src/upcast.rs` |
| `sessions.TitleFailed` | attempt 0 to 1; kind unspecified to NEEDS_CHANGE | same |
| `sessions.SessionMinted` | empty workspace to `none` | same |
| held file | `CTXHELD\x01` to `\x02` (adds commands) to `\x03` (adds `offer`) | `crates/adapters/driven/fact-spool/src/frame.rs` |
| discovery file | old protobuf `Discovery` read by fallback beside the JSON record | `crates/core/ports/run-ports/src/discovery.rs` |
| give-up file | format 1, no step | `ctxloom-compose/src/daemon/giveup.rs` |
| `config.yaml` | generations 7 to 11 | `read-model/library/src/config/generations.rs` |
| `remotes.yaml` | 1 to 2 (forge `type` to `use`) | `read-model/deps/src/registry.rs` |
| `lock.yaml` | 2 to 3 (drops timestamps) | `read-model/deps/src/lock.rs` |
| surface ownership record | not read | `surface-files/src/record.rs` |

Runs, approvals, trust, library, projects, names, settings and scheduler have none. They rely on `reserved` fields and retired stubs, so S24-1, -3, -5, -6 and -8 each need the first upcaster of their domain, and S24-1 needs a cross-stream migration.

#### 7. Coverage ledger

Read in full:
- `proto/ctxloom/sessions/v1`: sessions (795), daemon (630), capture (784), outbox (127), names (92), projects (345).
- `proto/ctxloom/runs/v1`: runs (1,235), distill_runs (38), store_migrations (42).
- approvals (379), trust (129), settings (91), `library/v1/library.proto` (715).
- `proto/ctxloom/v1`: daemon (3,302), needs (220), launch (140), held (121), discovery (65), give_up (27).
- `proto/io/angzarr/scheduler`: scheduler (168), fixture (58).
- `docs/architecture.md` (397), `docs/clients.md` (454), `stored-data-upcasters.md` (31).
- `sessions/src/upcast.rs` (312), `sessions-application/src/registry.rs` (25), `run-ports/src/discovery.rs` (215), `deps/src/stamp.rs` (79).

Not read end to end:
- `proto/ctxloom/v1/library.proto` (5,546): header 1-130 read; the rest surveyed by message list, reserved lines and message-level diffs of eight twin pairs.
- `proto/ctxloom/v2/*` (9,329): read as a diff against v1 only.
- `fact-spool/src/frame.rs`: first 260 of 406 lines.
- `core_link.rs`: lines 280-345 and 452-475 only.
- `deps/registry.rs` (1-130 plus the step doc), `deps/lock.rs`, `config/generations.rs`, `giveup.rs` (1-40): step docs only.
- Not reached: `surface-files/record.rs`, `deps-files/lib.rs`, `embedded-edge/lib.rs`, `daemon-proto` lifting and bridge, `negotiate`.
- No tests were read. Rust deletion counts outside the protos are estimates.


---

#### S23 report: filesystem, git and small driven adapters

##### 1. Concept map

- **Tree writer**: `TreeOperations` (content-fs `operations.rs`) is the staged, locked, compare-and-swap writer of a `.ctxloom` tree. The older direct writers (`ContentFs::apply/claim/remove_bundle/move_into`, `ConfigFilesFs::write_layer`, `ScaffoldFs::write`, `UserFilesFs::write_tree`, `SurfaceFiles` write/remove) still sit beside it.
- **Tree reader**: "files below X with content ids" and "bytes, or absent", written per adapter.
- **Relative path inside a root**: a predicate per adapter, no type.
- **git process**: git-cli `Runner` is the one runner; remote-git and worktree-git each wrap it with their own failure vocabulary.
- **Repository identity** ("which repo is this dir in"): three mechanisms (marker walk, hand-parse of `.git`/`commondir`, asking git).
- **Clone cache** (remote-git): a directory tested by "`.git` is a dir".
- **Ownership record** (surface-files): per-target JSON, read-modify-write.
- **Seal key** (ctxloom-sealing): the only adapter here that is whole-or-absent by construction.
- **Liveness proxy** (thread-cpu) and **token mint** (credentials): single-caller crates.

##### 2. Cruft items, ranked

**S23-1. Two writers of one tree: direct port writes beside `Operations`.** VERIFIED in the adapters; INFERRED for the callers (`library-application/src/write/recording.rs` read about 60%; the CLI paths are taken from 8b-F3 and 17-F4).
- Evidence: `recording.rs:1-7` says a daemon write is "made by an atomic operation ... never through these ports". The real implementations remain and run only for the L5 in-process CLI writers, with no lock, no base check and no staging:
  - `content-fs/src/lib.rs:164-187` (`apply`), `:189-207` (`claim`, which creates an empty `bundle.yaml` in place), `:209-212`, `:229-244`, `:308-341`
  - `config-files/src/lib.rs:300-308` (`write_layer`), `:538-548` (`ScaffoldFs::write`)
  - `content-fs/src/lib.rs:384-403, 481-502` (`write_tree`, a second stage-then-NOREPLACE beside `create_dir` at `operations.rs:281-328`)
- The same split exists inside surface-files: `recorded: Option<Mutex<Vec<Recorded>>>` (`surface-files/src/lib.rs:37, 67-133`) is "the other mode", layered on a separate `dry: bool` (`:250-320, 397`). The recorded files are then written by `TreeOperations::outside` (`operations.rs:508-561`), which re-implements `surface-files/src/lib.rs:207-237`.
- Target: read ports are read-only; a use case returns a plan (`Vec<Operation>`); `Operations` is the only writer; the CLI never opens a writing Library.
- Deletes: about 230 production lines here (content-fs about 115, config-files about 30, surface-files about 85); `recording.rs` (611) shrinks to a plan builder.
- Rulings: step 10b U3/U8, step 10c U5/U6/U10, D2's exception (`lib.rs:477`), D4. Stored data: none. Risk: medium (CLI import paths move behind the daemon).
- Test: `ContentRepo` has no `&self` write method; a `profile import` during a daemon replace of the same file ends `Stale` or `Done`, never interleaved.

**S23-2. Filesystem helpers written N times with different semantics (D14c, g4, g180, g193).** VERIFIED for in-slice sites; the out-of-slice sites were read at the cited lines only.

"Read, or say absent":

| Site | Follows links | Non-NotFound error |
|---|---|---|
| `content-fs/src/lib.rs:51` `kind_of` | yes | propagates |
| `content-fs/src/operations.rs:132` `exists` | no | propagates |
| `content-fs/src/operations.rs:448` `oid_at` | yes | propagates; absent is `""` |
| `surface-files/src/lib.rs:197` `read` | yes | propagates |
| `surface-files/src/lib.rs:474` `record` | yes | propagates |
| `config-files/src/lib.rs:263` `read_layer`, `:526` | yes | propagates |
| `deps-files/src/lib.rs:99` `read_text` | yes | propagates |
| `deps-files/src/lib.rs:177` `kind_of` | yes | swallowed as absent |
| `fact-spool/src/lib.rs:235` `read` | yes | propagates; also chmods |
| `session-files/src/lib.rs:241` | yes | propagates |
| `compose/host_tree.rs:55` `kind` | no | propagates |
| `remote-git/src/lib.rs:110` `is_clone`, `worktree-git/src/git.rs:96`, `workspace.rs:231, 502` | yes | swallowed as false |

ONE helper: `Fs::read_opt`, `Fs::kind_opt(path, Follow::Yes|No)`, `Fs::read_text_opt` on the rust-support `Fs` seam; EACCES always propagates.

"Plain relative path":

| Site | Empty | `.` | `a//b` | Backslash, `:` | Device names |
|---|---|---|---|---|---|
| `ctxloom-ports/src/lib.rs:444` `is_plain_relative` | refused | refused | refused | refused | refused |
| `content-fs/src/lib.rs:252` `climbs` (guards `read_tree` only; `bundle_path` in the same file uses the ports rule) | refused | refused | accepted | host-dependent | accepted |
| `deps-files/src/local.rs:19` `climbs` | byte copy of the above | | | | |
| `surface-files/src/lib.rs:182` `below` | refused | normalised away | accepted | host-dependent | accepted |
| `worktree-git/src/workspace.rs:339` `plainly_inside` | refused | normalised away | accepted | host-dependent | accepted |
| `cache-files/src/lib.rs:36` `resolve` | **accepted** (20-F8) | normalised away | accepted | host-dependent | accepted |

- Unchecked entirely: `remote-git/src/publish.rs:64` (`work.join(path)`).
- Single-segment variants: `workspace.rs:348`, `forge-github/src/lib.rs:198`, `ctxloom-sealing/src/lib.rs:159`, `editor-process/src/lib.rs:98`, `companion-probe/src/lib.rs:89`, `operations.rs:123, 297`.
- "No link on the way" is written four times: `content-fs/src/lib.rs:308-330`, `operations.rs:59-80`, `:86-102`, and `ctxloom-daemon/src/places.rs:494`.

ONE helper: `RelPath` and `Segment` newtypes (parse once at the port boundary, in a pure value crate adapters may use, per L3), plus `Fs::join_no_links(root, &RelPath, last: bool)`.

Walkers:

| Site | Links | Order | Yields |
|---|---|---|---|
| `content-fs/src/lib.rs:87` `collect` | followed | BTreeMap | bytes |
| `content-fs/src/lib.rs:356` `UserFilesFs::walk` | skipped | BTreeMap | bytes |
| `content-fs/src/operations.rs:403` `files_at` | skipped | depth-first, per-directory sort | ids |
| `cache-files/src/lib.rs:73` `identified` | skipped | global sort afterwards | ids |
| `cache-files/src/lib.rs:48` `total` | skipped | n/a | sizes |
| `ctxloom-daemon/src/places.rs:511` `walk` | skipped | BTreeMap | ids |

Etags: `operations.rs:487` (no sort) versus `library-tree/src/key.rs:54` (sorts). 20-F1 is `files_at` against a path-sorted expectation. ONE helper: `tree_files(fs, root, rel, Links::Skip) -> BTreeMap<RelPath, Oid>` beside `content_id` and `etag_of`, in one crate that both library-tree and the adapters may use (`operations.rs:572-574` admits the pair is "held together by the daemon's tests").

Related inferred bug: `RecordingContent::bases` (`recording.rs:306-315`) takes bases from `ContentFs::read_tree`, which follows links, while `files_at` skips them. A bundle holding a symlinked file would be `Stale` on every remove or move. INFERRED: the step from `Planned` to `Operation` was not read.

"Which repository": covered in S23-6.

- Deletes: about 200 production lines across the slice.
- Rulings: D14c; `places.rs` "read through no link". Stored data: none (etag values are unchanged when the sort is inside). Risk: low.
- Test: one table-driven `RelPath::parse` test replaces six; Trash of `a/x` plus `a-b/y` with exact bases is `Done`; Trash of a bundle with a symlink is `Done`.

**S23-3. Per-path sidecar lock is the wrong granularity (new; not in the review).** VERIFIED in `operations.rs`; whether the daemon already serialises per tree is unread.
- Evidence: `lock_path = state/locks/sha256(rel)` (`operations.rs:583`).
  - A directory `Trash`/`Move` locks `hash("d")` and a child `Replace` locks `hash("d/x")`, so the directory's compare-then-rename (`:339-357, 377-391`) is not exclusive with a child replace.
  - `Move` does not lock `to`; `CreateDir` locks nothing.
  - Lock files are never removed: one per path ever written.
  - `Operation::Move` calls `of_request(TRASH_DIR)` only to validate the id (`:615`).
  - The comment at `:260-262`, "nothing this daemon writes can land between", is false for the L5 writers.
- Target: one writer per tree (the daemon's per-tree sequence, or one tree lock). The sidecar lock directory, `state_clear(LOCK_DIR)` and `Lock` error go.
- Deletes: about 35 production lines. Stored data: `state/locks/` disappears. Risk: low once L5 is closed.
- Test: concurrent `Trash{d, bases}` and `Replace{d/x}` leave the replaced bytes either in place with the trash `Stale`, or never written.

**S23-4. remote-git clone cache (20-F2, 20-F9) and its satellites.** VERIFIED.
- Additions to the review:
  - `clone_into`'s `checkout` parameter is always `false` (`remote-git/src/lib.rs:131, 203, 209`).
  - `publish::land` makes a second, full, checked-out clone per publish and ignores the cache (`publish.rs:50`).
  - `read::bundles` and `read::manifests` (`read.rs:199-230`) answer "which bundles" differently: `list_bundles` drops nested bundles, `has_bundle` accepts them.
  - The `manifests` mutex cache (`lib.rs:52-56`) is invalidated only by this process and lives only as long as the per-request `GitRemotes`.
  - `Failed::TimedOut` is distinguished at one site (`lib.rs:183-186`); everywhere else `if let Ok`/`.is_ok()` reads a timeout as "not found".
- Target: a `Clone` handle obtained under a per-clone file lock. It is made as a bare mirror in a sibling temp directory and renamed in NOREPLACE, so its existence means it is whole. `git` returns `Answer::{Yes, No, Unknown(Failure)}`. One listing function with a `nested` flag.
- Deletes: about 40 production lines; `Failed` merges into S23-5.
- Rulings: owner ruling 2026-11-12 (committed mode never read; index mode set at add). Stored data: the cache layout (rebuildable). Risk: low.
- Test: kill the stub git mid-clone, then `ensure` clones again; two concurrent `ensure` calls end with one clone and both Ok.

**S23-5. git failure mapped twice; English reasons carried as args.** VERIFIED.
- Evidence: `remote-git/src/command.rs:28-140` maps to coded `GitMissing/Spawn/TimedOut/Said/Exited`. `worktree-git/src/git.rs:33-132` maps to an uncoded `GitError::Said(String)` with a hand-written English `Display` ("the git binary was not found on PATH"), promoting only the timeout to a diagnostic.
- English prose then travels as diagnostic args or port values: `workspace.rs:187, 192, 245-251, 409, 422, 447, 561-593`; `surface-files/src/render.rs:91, 106, 113, 182, 214`; `surface-files/src/lib.rs:191`; `ctxloom-sealing/src/lib.rs:162, 410, 483-484, 523`; `config-files/src/lib.rs:342, 490`; `companion-probe/src/lib.rs:117`; `operations.rs:361`.
- `git_cli::local_variables` asks a hard-coded `"git"`, not `Runner.program` (`git-cli/src/lib.rs:40`).
- Target: git-cli owns one coded `GitFailure` diagnostic and `Runner::text/ask`; adapters nest it as `cause`. Reasons become enum variants.
- Deletes: about 120 production lines (the two `Git` wrappers, five `GitError` variants, `worktree_git::GitError`). Rulings: G9. Stored data: none; `.ftl` ids change. Risk: low.

**S23-6. "Which repository is this directory in", seven questions and three mechanisms.** VERIFIED.
- `config-files/src/lib.rs:115` `repository_of`: hand-parses `.git`, `gitdir:`, `commondir`; falls back to non-canonical.
- `config-files/src/lib.rs:397` `primary_root`: the same chain parsed again 280 lines later; requires canonical; returns the parent.
- `config-files/src/lib.rs:193` `git_root_above` and `:165`: marker only.
- `worktree-git/src/workspace.rs:162` `is_repo`: asks git.
- `worktree-git/src/workspace.rs:170` `common_dir`: git, relative path joined, canonicalised.
- `worktree-git/src/git.rs:175` `vcs_identity`: git `--path-format=absolute`, not canonicalised, and this one feeds project identity.
- `remote-git/src/lib.rs:174`: `rev-parse --git-dir`.
- Target: `git_cli::Repository::of(fs, dir) -> Option<{top, common_dir (canonical), is_linked_worktree}>`, parsed from files with no subprocess; `root_commit` is the only question that needs git.
- Deletes: about 70 production lines.
- Rulings: owner 2026-11-12 (identity is common dir plus root commit), 2026-11-20 (nested repo never adopts), 2026-11-29 (cwd wins across git roots).
- Stored data: project ids if canonicalisation changes `git_common_dir`. Decide this deliberately; it is the risk.
- Test: one fixture of primary, linked worktree and symlinked home; every consumer names the same `common_dir`.

**S23-7. Hand-written Diagnostic impls.** VERIFIED.
- Lines per `error.rs` (total, with the non-enum boilerplate in brackets): content-fs 206 (about 150), remote-git 215 (about 160), forge-github 235 (about 165), config-files 109 (about 80), editor-process 90 (about 70), worktree-git 81 (about 60), cache-files 72 (about 55). That is 1,008 lines, about 740 derivable.
- Repeating shape: an `EN_US` const; `Display` calling `coded_diagnostic::display`; `impl Error` (missing on `WorktreeError` and `CacheError`); `code()` as the kebab-case variant name in every case; `args()` as field name to `.as_str().into()`; `diagnostic_samples()` with one value per variant.
- The only irregularities a derive needs attributes for: `detail` renamed to `ext_err_txt` (content-fs, config-files, editor-process, but not remote-git or forge-github, which emit `detail`); `Report` fields via `Arg::nested`; `u16` widened to `u64`.
- A derive would cover it: `#[derive(Diagnostic)]` with `#[arg(rename)]`, `#[cause]`, `#[sample(..)]`. No derive exists in this workspace; rust-support was not inspected.
- Deletes: about 740 here. Stored data: none if codes are kept. Test: the existing catalog tests run unchanged.

**S23-8. Remove-and-prune and write-with-perms, three copies each, with three copies of the regression suite.** VERIFIED.
- Remove a file then `remove_dir` upward to a keep directory: `operations.rs:532-547`, `surface-files/src/lib.rs:221-237`, `workspace.rs:476-495`.
- The refill race was fixed three times, with three test files (g47): `operations_refill.test.rs` 183, `remove_refill.test.rs` 128, `workspace_refill.test.rs` 139.
- `Perms::Exact(0755)` versus `KeepOr(FILE)`: `operations.rs:552-556`, `surface-files/src/lib.rs:212-216`, `workspace.rs:123-129`.
- Parent directories then `write_atomic`: eight sites.
- Target: `Fs::remove_file_pruning(path, keep)` and `Fs::put(path, bytes, Exec)`.
- Deletes: about 60 production and about 300 test lines.

**S23-9. thread-cpu.** VERIFIED (`heartbeat.rs` read at 1-60 and 118-170).
- Added 2026-12-07 (`c3fd31892`) so that a stale beat with advancing CPU reads `Busy` rather than `Stuck`, because rounds can be long and synchronous. `SPIN_CEILING` (15 minutes) and `IDLE_GRACE` are the limits it brings; the inventory lists them at line 17.
- If progress evidence came from work (a beat per decoded batch or step, or long folds off the loop), `Busy`, `Spinning` and the CPU look are unnecessary.
- Deletes: the crate (212 production lines, `libc`/`windows-sys` unsafe, `scripts/os-cfg-allow.txt` entries) plus roughly 150 lines of `heartbeat.rs` and most of the 483-line test.
- Risk: needs the O(history) round fixed first. Stored data: none.
- Test: a 40-second scripted fold that beats per batch stays SERVING; a blocked await goes NOT_SERVING after the bound, with no CPU reader.

**S23-10. credentials crate.** VERIFIED.
- What: 21 lines, `OsTokenSource: run_ports::TokenSource` wrapping `getrandom::fill` into 32 bytes.
- Why: a port for testability. But the one caller invokes it concretely (`ctxloom-daemon/src/serve.rs:952`) and no `dyn TokenSource` consumer exists; the other two random mints call `getrandom` directly (`engine-opencode/src/child.rs:153`, `ctxloom-sealing/src/lib.rs:293`).
- Target: `Token::mint()` in one place, or one `Entropy` seam all three use. Delete the crate and the trait.
- The module doc is stale ("The token FILE ... is the launcher's, S6").

**S23-11. Adapters holding policy rather than I/O.** VERIFIED.
- config-files: `find_app_dir`, `root_overridden`, the dotenv trust rule (`config-files/src/lib.rs:86-196, 393-451`, about 190 lines pure over `Fs`), called around the port by root crates.
- surface-files: `render.rs` is 366 pure lines, including Claude's `hooks.<event>[{matcher,hooks}]` settings shape (`JsonOp::HookEntry`, `render.rs:236-277`; L6). `settle` and `change` (`lib.rs:250-401`) are the merge policy.
- worktree-git: `branch_of`, `sanitize`, `checkout_name` (`workspace.rs:26-68`), the `unsafe_to_remove` rule, the merged-branch deletion rule.
- forge-github: the search policy (`"ctxloom in:name"`, the `ctxloom-` name filter, `forge-github/src/lib.rs:270-300`) and branch naming (`:382`).
- taskloom-cli-client: the envelope version policy (`:208-228`).
- Target: move the pure rules to domain value crates (L3); adapters keep `Fs` and process calls.

**S23-12. forge-github owns a runtime and a second credential rule.** VERIFIED in the crate; INFERRED for the calling context (20-F10).
- `reqwest::blocking::Client` is built per call, reloading the system certificate store each time (`lib.rs:76-101`, `tls.rs:14`). Blocking reqwest inside the daemon's tokio runtime needs a blocking boundary that nothing here enforces.
- "First non-empty of the vars" is written twice (`lib.rs:63-74`, `remote-git/src/auth.rs:45-52`), each with its own `Env` closure type, while remote-git also holds an `EnvSnapshot` built from the same environment (`ctxloom-compose/src/compose.rs:56-64`).
- The bearer goes to any scheme; remote-git sends only to https.
- "Publish a bundle" exists twice (`remote-git/src/publish.rs` clone-commit-push; forge Git Data API plus pull request). Both cite ruling 2026-11-12 for modes. Probably two products, but one `PublishPlan` could feed both.
- Target: `Credential::for_url(env, vars, url)` in one place (https only); the forge is async or sits behind an explicit blocking port; one client per `GitHub`.

**S23-13. Thin, single-caller and reach-around surfaces.** VERIFIED.
- `TaskloomCli::unbind` (not on `Tasks`; one caller, `compose/rebind.rs:21`).
- `StoredSecrets::export_key/import_key/replace_key` (via `key_files.rs`).
- `Git::user` and `Git::vcs_identity` (compose), `stored_key_digest`, `sweep_orphan_temps`.
- worktree-git's `Git` and remote-git's `Git` are thin wrappers over `git_cli::Runner` (see S23-5).
- ctxloom-sealing: `ProjectEvidence` is a one-field struct left from a retired "evidence" concept. `SealingError::Seal{field: ""}` is a catch-all at five sites. The key file is read three ways (`stored` 206, `stored_key_digest` 124, `read_import` 374, the only bounded one). `legacy_key_path`/`adopt_legacy` (`:115-119, 235-260`) is a compatibility shim run on every `key_set`.
- surface-files: `record_path` and `foreign_record` are the same sanitiser (g333; collision in 20-F4). `read_absolute` equals `ForeignFiles::read` (g2152). About 110 lines of `ClaimWire`/`OpWire` mirrors (`record.rs:120-281`) that serde attributes on the port types would remove.

##### 3. Dead code and one-caller list

- `cache-files/src/lib.rs:137` `ProjectCache::remove`: its only caller is `Cleaner::clean(apply=true)`, and production calls `clean(false)` only (`daemon-api/src/clean.rs:120`); the daemon trashes through `Operations`.
- `remote-git/src/lib.rs:131` `checkout` parameter: always `false`.
- `config-files/src/lib.rs:249` `app_dir_found`: no caller.
- `worktree-git/src/workspace.rs:49` `checkout_name`: an alias of `sanitize`. `pub` `sanitize`, `branch_of`, `EXCLUDE_HEADER`: no caller outside the crate.
- Test seams on production types, with no production caller: `GitRemotes::with_git`, `GitWorkspaces::with_git`, `GitForeignWorktrees::with_git`, `GitHub::without_proxy`, `TaskloomCli::with_timeout/with_drain_grace`, `ProcessProbe::new/drain_grace`, `git_cli::Runner::drain_grace`.
- `ctxloom-sealing/src/lib.rs:453` `replace_key`: `purge` feature only.
- `credentials::OsTokenSource`, `thread_cpu::this_thread_cpu`: one caller each.
- `forge-github/src/lib.rs:13-15`: a `.test.rs` file compiled as `pub mod stub` under `test-support`.

##### 4. Stale docs and comments

- `content-fs/src/lib.rs:1-10`: says "read as files ... Nothing is created: reading is a read"; the file holds `apply`, `claim`, `write_tree`.
- `content-fs/src/lib.rs:247`: orphan line "`rel` (slash separated) below `top`" above `climbs`.
- `content-fs/src/operations.rs:503`: orphan "The last step of a `/`-separated path" on an `impl` block (belongs to `leaf`, `:564`).
- `content-fs/src/operations.rs:401`: says "in path order"; the order is depth-first.
- `content-fs/src/operations.rs:260-262`: "nothing this daemon writes ... can land between"; see S23-3.
- `content-fs/src/error.rs:1` and `config-files/src/error.rs:1`: "could not be read"; both cover writes.
- `remote-git/src/lib.rs:129`: "without a checkout"; the function takes `checkout: bool`.
- `remote-git/src/lib.rs:52-55`: the cache is "valid until the clone's refs can move"; only this process's moves invalidate it.
- `worktree-git/src/workspace.rs:255-257`: "shared-safe among concurrent agents"; it is an unlocked read-modify-write (20-F6).
- `ctxloom-sealing/src/lib.rs:4-5`: "No file of the project is a key source" while the type is still `ProjectEvidence`.
- `surface-files/src/record.rs:6-8`: defers "reading Go's" to cutover S15.
- 23 "Go:" provenance comments across the slice cite a predecessor's files and constants as the justification for limits (30 s, 60 s, 3 s).
- `credentials/src/lib.rs:2`: see S23-10.

##### 5. Rulings cited

- Owner ruling 2026-11-12: a committed file mode is never read, sidecars decide executability. Cited at `remote-git/src/read.rs:135`, `publish.rs:79`, `forge-github/src/lib.rs:231`.
- Owner ruling 2026-11-12: worktrees live at `<home>/.ctxloom/worktrees/<project-id>/<harp>/<agent>`. Cited at `worktree-git/src/lib.rs:7`.
- Owner, 2026-11-12: project identity is git common dir plus root commit. `worktree-git/src/git.rs:161`.
- Owner, 2026-11-12, and ruling 35: rustls on ring, never aws-lc, system roots. `forge-github/src/tls.rs:1-2`.
- Ruling 112: a session home is seeded with git's user. `worktree-git/src/git.rs:146`.
- Owner ruling 2026-11-20: a nested repository never adopts an enclosing `.ctxloom`. `config-files/src/lib.rs:14`.
- Owner ruling 2026-11-29: cwd wins across git roots. `config-files/src/lib.rs:86`.
- G9: one git runner. `git-cli/src/lib.rs:1`.
- OD-8, OD-10, D1: one probe, a name never a path, the site named per call. `companion-probe/src/lib.rs:8-9, 87`.
- Step 10b U8, S50, D3(a), D4, L12, QUESTIONS 1(a), step 10c U6/U10, review 9 (state links): `content-fs/src/operations.rs:1-22, 39, 83, 295, 505`.
- D2's exception: `content-fs/src/lib.rs:477`.
- F1: branch per session and agent. `worktree-git/src/workspace.rs:55`.
- Step 10c U10: the recording store. `surface-files/src/lib.rs:35-67`.

##### 6. Coverage ledger

Read in full (production):
- content-fs: `lib.rs` 507, `operations.rs` 655, `error.rs` 206
- surface-files: `lib.rs` 512, `record.rs` 364, `render.rs` 366
- remote-git: `lib.rs` 330, `read.rs` 230, `publish.rs` 105, `auth.rs` 118, `command.rs` 151, `error.rs` 215
- worktree-git: `lib.rs` 48, `git.rs` 203, `foreign.rs` 124, `workspace.rs` 606, `error.rs` 81
- forge-github: `lib.rs` 421, `encode.rs` 28, `tls.rs` 49, `error.rs` 235
- config-files: `lib.rs` 553, `error.rs` 109
- ctxloom-sealing: `lib.rs` 567
- taskloom-cli-client: `lib.rs` 326
- cache-files: `lib.rs` 154, `error.rs` 72
- editor-process: `lib.rs` 124
- thread-cpu: `lib.rs` 60, `linux.rs` 36, `macos.rs` 54, `windows.rs` 62
- companion-probe: `lib.rs` 139
- credentials: `lib.rs` 21
- git-cli: `lib.rs` 240

Partly read: `editor-process/src/error.rs` 90 (lines 1-71; the remaining lines of the samples list not read).

Not read: every `*.test.rs` (names and sizes only, via reprise and `wc`), and `forge-github/src/stub.test.rs` (346, shipped under `test-support`).

Out of slice, read only at the cited lines: `library-application/src/write/recording.rs` (about 60%), `ctxloom-daemon/src/heartbeat.rs` (1-60, 118-170), `places.rs` (490-535), `daemon-api/src/clean.rs` (28-135), `reclaim-application/src/clean.rs` (60-95), `ctxloom-ports/src/lib.rs` (425-460), `library-tree/src/key.rs` (30-80), `compose.rs` (40-75, 170-190), and the deps-files, fact-spool, session-files and `host_tree.rs` helper sites.


---

### Owner rulings register for the ctxloom refactor

**Most important finding:** the numbered rulings and the OD-n family have no definition list in the tracked tree. They were narrated in the root `CLAUDE.md` (6,922 lines, 211 "ruling N" cites, 41 OD cites), deleted by `ac7cdca52` on 2026-12-03, and in a "port plan" that is not in this repo. `.plan/claude-md-trim.plan.md` planned a `docs/decisions/rulings.md`; it was never written. Recover the text with `git show ac7cdca52^:CLAUDE.md`.

**Second finding:** local `main` (314589320) is 112 commits behind `origin/main` (6363dba81, 2026-12-08 09:00), 212 files and about 10,000 lines. The plan's tree is stale; see E.

#### What I did not read

- **Commit bodies:** all 1,192 subjects on local `main` were read. Bodies were read in full only for commits 1-450. For 451-670 they were cut at 13 lines; for 671-1192 at 9 lines and about 350 characters, with bare "Merge branch" subjects dropped. Long bodies (P3, P5, the 11-20 squash) were cut mid-list.
- **docs:** `docs/decisions/daemon-night-20261110.md` headings only. `docs/architecture.md` section 1 in full, sections 2-6 headings only. `docs/clients.md` and the rest of `docs/` not opened.
- **.plan:** targeted excerpts of the files named below; nothing else.
- **Old `CLAUDE.md`:** headings and counts only.
- **Code comments:** counted and sampled, one or two lines per id. Meanings marked "(sampled)" rest on that.
- **Slip:** I wrote one scratch file to `/tmp` and deleted it at once. Nothing was written in the repo.

#### A. The register

##### A1. Where each id family is defined

| Family | Defined in | Status |
|---|---|---|
| Plain numbers (46 to about 171) | deleted root `CLAUDE.md`; the port plan (not here) | no live list; code comments only |
| OD-1 to OD-62 | same; scraps in `.plan/unattended-2026-11-1x-night.md`, `.plan/wip-20261115/` | no live list |
| N1-N8, D-N9 to D-N51, S-N1 to S-N13 | `docs/decisions/daemon-night-20261110.md` (tracked) | the only tracked decisions file |
| Six message-flow rules | `docs/architecture.md` §1; fragment `ctxloom-architecture.md` | live, gate-checked |
| P1-P5 (messages-only phases) | `.plan/messages-only.design.md` (tracked), `.plan/messages-only.plan.md` | complete at P5 |
| Night D2-D29 | `.plan/night-2026-12-03.md` (untracked), lines 128-760 | live |
| Projector D1-D11 | `.plan/projector-persistence.plan.md` (untracked), lines 285-375 | ruled, not built |
| U1-U5 container children | `.plan/container-children.design.md` (untracked) | U1, U2, U4, U5 landed |
| A1-A5, design B | `.plan/header-admission-and-supervisor-config.design.md` | landed |
| Q-N, Q-R, Q-A (outbox, rule 6) | `.plan/daemon-outage-robustness.design.md` §8a, §6.13 | landed |
| G1-G9 containment | `.plan/containerization.design-r11.md` §7; `scripts/containment-rules/` | gate |
| C2-C8 tidemark units | `.plan/tidemark-adoption.plan.md` | mostly landed |
| 2026-12-08 rulings | `.plan/night-2026-12-07.md` lines 172-217; `.plan/concurrency-limits-inventory-2026-12-08.md` line 34; the memory note | in flight |

**"D" is overloaded across at least five families.** Colliding ids in code today:

- **D28**: "the daemon's model on the session, the corrected CQRS/ES model" (November, 54 cites), and also `OneShotHanded` / `DistillHanded` (2026-12-05).
- **D26**: "a child in another repository needs it trusted", and also "the supervisor reads the home config".
- **D10**: Subscribe push, `CreateApproval`, and the `TopTerminal` seam.
- **D22, D24, D25, D29**: each has an older and a 12-05 meaning.
- **"rule 5"**: a message-flow rule, and also the relocated-homes standard's rule 5 (`8be286582`).

##### A2. Plain numbered rulings (meanings sampled from code comments)

| Id | Ruling | Shape pinned | Status |
|---|---|---|---|
| 46, 142 | Trust and approvals are recorded and judged at either config level | `library-application`, `runs`, `session-cli`; journey j002800 | live |
| 51 | A hosted claude child's home registers no SessionStart or SessionEnd hook | `engine-claude` | live |
| 53, 69, 73, 73a-h, 88, 152 | Pre-launch checks are judged at the run's enqueue on evidence; fixed refusal order; a refused launch is a decline (exit 48) | `run-application` (`one_shot.rs`, `error.rs`), `runs` enqueue, `daemon-api` | live; codes renumbered `3d3ed62b3` |
| 57 | The run drives the interview and editor | `library-application`, `run-cli` | live |
| 58 | opencode is heard through its plugin | `engine-opencode` | live |
| 59, 60, 106, 108 | Config holds words, never booleans; hard migrate | `library` config schema | narrowed: generations now upcast through tidemark (`62be18eee`, `f2e923aad`) |
| 64 | A missing credential is named as the refusal a child's run meets | `setup-cli`, `doctor-checks` | live |
| 66 | Settings layer per key | `library` config | generation 11 on tidemark and ply (`f2e923aad`) |
| 78b | A variable ctxloom sets is owned; an env entry of that name is refused | `run-ports`, `run-launcher` | live |
| 80 | Session files are copied, never linked | `session-files`, `run-ports` | live |
| 85, 86, 92 | Session lock and the run's own lock; state comes from the lock | `liveness`, `run-launcher`, `run-control` | under revision, see E |
| 87a | Events are the record; no transcript file | `session-index`, `run-launcher`, binary tests | live |
| 89, 106 | Worktree path is `<project>/<rel>/<harp>` | `library-application`, compose | narrowed: sessions moved to the home (`f640608ec`) |
| 93 | Pending launches list a started run with its project | `pending-launches` | live |
| 94, 94b, 98, 104 | `session remove` destroys; the directory goes to the home's trash; a destroy warns then takes its children; links are told before the purge | `reclaim-application`, `sessions-application`, `session-cli` | live; purge-build only (`328f9f353`); sweep folded in (`669735f9f`) |
| 101 | No inbox; mail is one command to the recipient | `sessions` | live; modes replaced 12-02 |
| 110, 111, 117, 123, 126-128 | Built-in content bundle; init's catalog | `library`, `init-application` | narrowed 12-02 (`c881567ed`) |
| 112 | claude's HOME is its session home | `run-ports`, `run-launcher`, compose (19 cites) | **withdrawn for HOME 2026-12-08** (`d3d9cf734`, origin/main only) |
| 113 | The claude settings keys ctxloom writes | `engine-claude`, `run-launcher` | live |
| 114 | A stop signal is heard for the whole run and wins over the turn's result | `run-application`, `run-control`, `host-launcher`, top | live |
| 115 | ctxloom keeps a session as claude does (resume) | `sessions`, `run-application`, `run-cli` | live; resume is now "the engine's word" on origin/main (`7c8dda9c0`) |
| 131 | The store is closed, never dropped | `ctxloom-daemon`, `ctxloom-store-sqlite` | live |
| 133-139, 145, 169 | An agent's permissions document is its config's, passed verbatim; the "neutral posture" is gone (134); user settings seed the session's | `library`, `library-application`, `engine-*`, `run-launcher` | live; one-shot versus child divergence is today's exemplar |
| 146 | Listings are proto3 JSON by resource name | CLI crates | superseded in form by the envelope and v2 messages (`d487362f4`, `9931e95de`) |
| 149, 152, 153 | Exit ladder; a distinguishing success only under `--detailed-exitcode` | `ctxloom-cli`, driving adapters | renumbered to rust-support blocks (`5b74e600b`) |
| 163, 164 | Installed hooks call the running binary | `engine-claude`, `doctor-checks`, compose | live |
| 167, 168 | opencode recent models; a plan is shown to the engines the run drives | `engine-opencode`, `library-application` | live |
| 171 | Branch `CLAUDE.md` rule | none | moot: root `CLAUDE.md` deleted |
| 140 | Not found in any code comment | none | unknown |

##### A3. The OD family (sampled)

| Id | Ruling | Status |
|---|---|---|
| OD-1 to OD-7 | ctxloom's own MCP server: refuses with no session to speak as (OD-2); a session's reach never ends what the daemon hosts (OD-3); a bundle server named `ctxloom` is shadowed (OD-6) | OD-3's "older MCP server refused" amended `1442f7c0c`, then replaced by package admission `0b1f6d981` |
| OD-8 to OD-10, OD-22 | Companions registered by name alone, probed at the caller's site | live |
| OD-13 | Hook-environment variables told only on the kept list; the per-run listener is gone | to be reversed by headed-coconut, see B |
| OD-19 | A lost run's checkout is released only under ctxloom's worktrees | live |
| OD-38, OD-39 | Distill; `--no-context` | live; the distiller is an infrastructure agent (`753cb75b1`) |
| OD-40 | The library as AIP resources (177 cites) | live; clients print v2 messages |
| OD-41 | `approval_timeout` is read with the child's plan | live |
| OD-52, OD-54, OD-55 | Daemon drain and hand-over: steer text, warn at once, automatic hand-over | live; the drain verb is now `daemon stop <DURATION>` (`f7386890a`) |
| OD-53 | Every fact is named `Record*` | live; binds the new `RecordAgentLaunch` |
| OD-57, OD-58 | Session stop for hosted children; which engines have a child adapter | live |
| OD-59 (2) | The start-up flush reaches a TUI's hold; "ALLOW the check" | live |
| OD-60 | A daemon never makes a file in a project | live |
| OD-61, OD-62 | One ctxloom version runs at a time; `daemon stop now` drains | narrowed: admission by package range; the stamp only decides replacing an idle daemon (`8cbbea204`); superseded for admission by the Captain's 2026-12-15 ruling: clients (commands, frontends, runners) reconnect on API compatibility, not on the exact build, and a busy daemon is used when it accepts the offer |

##### A4. The six message-flow rules and their follow-ons

1. Rules 1-4 and the hard-fail gates were ruled 2026-11-25 and 11-26 (`7b7b61402`, `fc7bf0f9d`). Gates: `lint-handoffs`, `lint-projectors`, `lint-one-writer`, `lint-arch`. The one transitional exception ended at P5 (`5fdd215ff`).
2. Rule 2 was held with zero pending from `4b8c2fd37`.
3. Rule 5 was restated 2026-12-04: an aggregate never depends on a projection, and handlers and policies around it may (`e5f23d836`).
4. Rule 6 (2026-12-04): replay never feeds an LLM. It pins the `agent-feed-port` crate (`AgentFeed`, `Recorded`, `Gate`), the arch rule that lists its dependents, and the `lint-feed-pending` rule.
   - Keyed facts recorded before the feed: `ClearHanded` (R1), `OutboxNoticeSaid` (R7), `IssueWake.woken` (R3), `OneShotHanded` and `DistillHanded` (D28), `TurnFed`.
   - Commits: `4ae9e32ae`, `5bade3c98`, `32193180f`, `88ca45951`, `6f8bcf285`, `c19d93a60`.
   - Relaxed 2026-12-05 for the turn feed: feed, then record; at most once more after a crash (`56fa325cf`, `958c06fb3`).
   - `Recorded::folded`, `Basis` and `Recorded::ungated` are deleted. `Recorded::pending` is legal only in `daemon-application/src/feed.rs`.

##### A5. Dated rulings

Rulings before 2026-11-20 predate this history and live in comments only.

- **11-04:** a bind is a fact.
- **11-08:** the interactive engine's env carries no HOME; a hook finds ctxloom through its data-dir variable. The 12-08 HOME ruling touches this.
- **11-12 (96 cites):** one user-wide store. The comment set is mixed; the sample was about launch callbacks.
- **11-13:** `init` mints the project id.
- **11-15 and 11-16:** OD-59, OD-61, OD-62; `FRONTENDS_GRACE` in `ctxloom-daemon`; "flush before install", later broken by install's plain stop (night D2).
- **11-17:** short reference form; OD-60.
- **11-18:** the general flow (facts in, aggregates decide, projections drive); no polling; the library is git-free; the terminal wake.
- **11-21:** `FLUSH_BOUND` is 5 s (`0add60fdf`).
- **11-23:** delegation limit is 16 open children (`e78e2dea2`).
- **11-25:** one writer, and launch inputs ride the event.
  - P3 `553d9f24a`: the `LaunchSpec` is recorded once at enqueue, secrets sealed per project.
  - P4 `fa5ba74f1`: one `RunEnded`, recorded by its host.
  - P5 `5fdd215ff`: leases as facts; stop and notice as commands.
- **11-27:** a backend never depends on a frontend (`55f731551`: `ctxloom-compose`, the `*-api` crates). Two build flavours, plain and purge (`271604422`).
- **11-28 and 11-29:**
  - `CTXLOOM_HOME` naming (`83bcf2677`).
  - cwd wins across git roots (`cc0ba97ea`).
  - `message_send` replaces the child and session send tools (`ece9608ab`).
  - Shutdown never starts a daemon.
  - Seal key generated per project.
- **11-30:**
  - Console actions are RPCs: `SendMessage`, `CloseSession`, `StopSession`, `AnswerApproval`, `AllowTool` (`7702d7641`, `701aaa60c`).
  - U9: a child informs and wakes its owner, never steers it (`4c4692729`).
  - Go ctxloom is retired (`d8312db52`).
- **12-01 and 12-02:**
  - Infrastructure agents named in config; titling off is derived.
  - Delivery modes wake, steer, urgent and interrupt replace inform (`e1af3b500`, upcaster `c20bf415a`).
  - Served writes are compare-and-swap (`34fe36e9b`).
  - Allow-always is stored by claude (`0ad910504`).
  - A hosted child is denied its engine's own SendMessage, Agent and task tools (`1eef478be`, `363f08a61`).
  - One seal key per project; `.env` is no key source.
  - An unresolvable agent is refused.
- **12-03:**
  - Client boundary: "the client is lightweight", a shrink-only ledger with `retires:` reasons (`1a0ee9643`).
  - Container verbs run in the daemon (`ca0574969`).
  - Sessions live in the home, not the project (`f640608ec`).
  - Root `CLAUDE.md` deleted.
  - Go-era and old-layout code deleted (`8c3670cbc`, `9362527f9`, `dd09c8353`).
  - CLI noun tree, no aliases.
- **12-04:**
  - Stored data is upcast, not broken. This overrides prototype mode for persisted shapes; a persisted projection gets a clearing migration instead (fragment `stored-data-upcasters.md`, pattern `sessions::upcast`).
  - Rules 5 and 6.
  - Readiness goes NOT_SERVING on drain, plus a lifecycle phase (D14b).
  - D14c: kill a stalled daemon's pid, no identity check.
  - Write-table RPC pattern (typed request with `request_id`, `validate_only`, `caller`).
  - D18-B+E: typed errors carry code and args end to end.
  - D20: the client boundary is transitive.
  - Tool input is recorded as text again; masking dropped.
  - Outbox: `CommandSink` beside `FactSink`.
- **12-05:**
  - Turn feed redesign.
  - D23: `buf breaking` gate; the break lands as `ctxloom.v2` beside an unchanged v1.
  - A1-A5: admission by the `ctxloom-api` request header, every RPC judged.
  - D26: the supervisor reads the home config and fails fast.
  - Container-children rulings 1-8: thin supervisor; a child must transmit; one per-run socket and token for every run.
  - Launch locks deleted (U5).
  - The family CLI envelope.
  - Tidemark adoption approved.
  - Quiet nextest; fast commit hooks.
- **12-06 and 12-07:** `TooNew` and `TooOld` codes; a cast is real I/O but for redaction; projector D1-D11 (below); snapshots purged once per build (`82c03536c`).
- **Projector D1-D11 (ruled 12-04 and 12-07, not built):**
  - D1: persist every read model, all nine.
  - D2: typed columns, a tailored schema per projector.
  - D3: one SQLite file per projector.
  - D4: each projector owns its position marks.
  - D10: projectors move to bus-served subscriptions; no worker-per-projector mechanism.
  - D11: the `Held::dispatch` gap fill is removed when the bus arrives.
- **12-08 (today):**
  - One `AgentLaunched` fact, one launch planner, one streaming process model; "one-shots must use the same launch code as children" (task stagnant-neatness).
  - No concurrency-limit bandaids (memory note).
  - angzarr's single store connection is intentional, because the event store is sequence-gated; projections are not bound by it.
  - HOME is the real HOME everywhere.
  - A snapshot's version is the proto package in the Any's type URL.
  - Async-worker guard: mark the blocking side.
  - `top` is renamed `deck`, hard migrate.
  - Lease liveness is in-memory state, never an event.

**Prototype mode:** cited in commit bodies only, never in code. It governs APIs, signatures and CLI surfaces. Since 12-04 it no longer covers stored data.

**E5 typed declines:** read models' own declines are typed. Shape in `daemon-api-contract` (4 cites) and `library-api`.

#### B. Rulings that conflict, or that code no longer follows

1. **Ruling 112 versus the 12-08 HOME ruling.** Local `main` still has 19 "ruling 112" comments, and the 11-08 ruling's comments, describing the withdrawn design.
2. **Rule 6 wording.** The uncommitted fragment edit says "at most once per item per context". The 12-05 ruling and `docs/architecture.md` say at-least-once for the turn feed. The fragment is behind.
3. **Tool input.** `97e62ca40` (11-24) ruled "size and digest, never its text"; `772e5cf28` (12-04) reversed it. The uncommitted fragment diff deletes the old bullet; the committed fragment still has it.
4. **Prototype mode versus upcasters.** The session-home move (`79e29cf3c`, 12-03) says "no reading of the old location, no migration", one day before the upcaster ruling. Old `<project>/.ctxloom/sessions` directories are left unread.
5. **Per-run listener.** OD-13 and slice 4 U7 removed it. Container-children ruling 5 brings back a per-run socket and token for every run and supersedes s4-Q3. Code comments still say the listener is gone, while branch `headed-coconut` is building it.
6. **"One version runs at a time" (OD-61, OD-62)** versus admission by package ranges with v1 and v2 served together. Stamp comments survive (the mcp_serve tests had to be rewritten in `56069558a`).
7. **Leases.** P5 made leases facts on the run stream. `9612300f8` on origin/main makes lease liveness in-memory state, never an event. P5's lease events become dead stored shapes that need an upcaster or a skip under the 12-04 ruling.
8. **Session state from the lock (85, 86).** `unvalued-unfrosted-upswing` is moving to "session standing from recorded facts", and `ae0025303` lets a one-shot's lock go before its run's end is recorded.
9. **Child deny list.** The 12-02 ruling covered hosted children only ("terminals and one-shots keep both"). Today's one-planner ruling makes one-shots share the child plan. Which wins for one-shots is not recorded anywhere I read.
10. **Colliding D ids** (A1): a comment citing D28, D26 or D10 cannot be resolved without its date.
11. **"Flush before install" (11-16)** versus install's plain stop (night D2). I did not find it resolved.
12. **Go-parity comments.** The plan counts 53 that pin "as Go's decode reads it", after Go was retired.
13. **Churn inside rulings:**
    - `similar` adopted, dropped by ruling, then re-adopted at 3.2.1 (`8a11b5cad`, `0eba28afe`, `993ad2ac1`).
    - `GetAuthStatus` deleted (`461004525`) and re-added (`6a1bbb79a`).
    - Buf names fixed in v1 (`4eff507eb`), then v1 restored and the fix moved to v2 (`282f875ac`).
    - Container guidance flipped twice in two days: never substituted, then runs on the host, then enforced with no fallback.

#### C. What a consolidation refactor must keep

1. **The six rules and their gates.** New code must pass `lint-arch`, `lint-one-writer`, `lint-handoffs`, `lint-projectors`, `lint-client-boundary` (the ledger only shrinks) and `lint-feed-pending`. A consolidation that needs a new hand-off or a new ledger entry is refused by the gate.
2. **Rule 6.** Every feed into an LLM spends a `Recorded` token from a non-DUPLICATE keyed fact. One launch planner must keep `OneShotHanded` and `DistillHanded` before each titler and distiller launch, and `ClearHanded` before a clear.
3. **Upcast, don't break (12-04).** Retiring `ChildLaunched` or `OwnLaunched`, lease events or any other stored shape needs a tidemark upcaster and a test that reads the old shape. Proto field numbers are reserved, never reused. A persisted projection gets a clearing migration.
4. **Proto gates.** `buf breaking` at WIRE_JSON plus gRPC level against the base. v1 is frozen; breaks land in a new package. A new proto package is a new admission family, so new aggregates join an existing package (`14e7b255b`).
5. **Launch facts.** One plan, recorded once at enqueue as a sealed `LaunchSpec`; every start reads it back. The plan is made from the launcher's environment, never the daemon's. `Record*` naming (OD-53).
6. **Keyed idempotence.** A fact is keyed by its external id and a command by a minted id. A malformed request id is refused, never re-minted (`5ee63c66a`).
7. **Client and backend boundaries.** Frontends see only client-class crates; backends never depend on a frontend; writes are daemon RPCs in the write-table pattern.
8. **No concurrency-limit bandaids.** The single store connection stays. Projector persistence and the bus move (D1-D11) are the ruled direction: do not design a worker-per-projector or keep the gap fill.
9. **Typed errors.** Crate-prefixed stable codes, args, Fluent messages; no refusal status spelled in Rust (a workspace test enforces it).
10. **Two build flavours.** Destroy code exists only under `purge`.
11. **No aliases** on CLI renames, and tests live in `*.test.rs` beside the code.

#### D. Timeline of the big reversals

| Date | Commit | Reversal | Residue the message admits |
|---|---|---|---|
| before 11-20 | (pre-history) | Go to Rust port | Go-era code lived until 12-03; "the lock key stays on the Go-faithful parser" (`42efbf285`); AD16 legacy seal-key adoption "NOT touched" |
| 11-20 | `568ced940` | Daemon work carried onto a fresh history; one user-wide store | squashed, so earlier rulings have no commits |
| 11-20 | `81b0d29e6` | trees domain removed | none |
| 11-25, 11-26 | `b6b86eb80`, `b4bc28e15`, `2aea8d9e0` | In-process (embedded) sessions service deleted; the daemon is the one writer | "the debt that remains"; the `embedded-edge` crate still exists; test-support store commands still open the store |
| 11-28 | `553d9f24a` | In-memory Orders and per-start re-plan replaced by a recorded `LaunchSpec` | pre-P3 `ChildLaunched` broke start-up, fixed by making the field optional (`5e7861033`) |
| 11-28 | `fa5ba74f1` | Side tables and `RecordRunReported` replaced by one `RunEnded` | none admitted |
| 11-30 | `5fdd215ff` | `<pid>.stop` and `.notice` files replaced by commands; leases as facts | reversed in part on 12-07 (`9612300f8`) |
| 11-23 | `47ad5cc0e` | Socket wake only for primary terminals; hosted sessions get `--no-wake` | "one mechanism a session" |
| 11-23 to 12-04 | `fa312b518`, `83bcf2677`, `b76cc9cfe` | `CTXLOOM_HOME`, then `the retired daemon-root variable (CTXLOOM_ DAEMON _ROOT)`, then `CTXLOOM_HOME`, then `CTXLOOM_DATA_DIR` | night D12: "do not install without a cutover" |
| 12-02 | `e1af3b500` | Urgency inform/wake/steer replaced by four delivery modes | one-time upcast; the owner accepted "the one-time wake" |
| 12-02 | `9814dcd7a`, `97fdb68bf` | `.env` seal-key override removed three days after it landed | values sealed under an override key cannot be opened |
| 12-03 | `f640608ec` | Sessions move from the project to the home | old directories "left in place (release notes)" |
| 12-03, 12-04 | `1a0ee9643`, `c20223266` | CLI stops running use cases in process | 42 ledger entries, 31 after batch 11, 23 transitive first hops, each with `retires:` |
| 12-04 | `f7386890a` | `ctxloom shutdown` replaced by `daemon stop [DURATION]` | flush stages gone |
| 12-05 | `0b1f6d981`, `0759916d9` | Stamp admission to package ranges to header admission | `Client.speaks` "is reserved"; editor client refused until it sends its offer (D27) |
| 12-05 | `493529a95` to `56fa325cf` | Ungated feeds to `AgentFeed` to the buffered turn feed | hook ack `AcknowledgeHookDelivery` retired but still served (the plan's S08-2, not verified by me) |
| 12-05 | `30a5e491d` | Launch locks deleted | none |
| 12-05 | `c421e5778` | `ensure` starts a supervisor, not the server | supervisor timings tuned on developer branches |
| 12-05 | `d487362f4` | Per-command JSON documents to one envelope | "context refresh and loadout keep their own documents" |
| 12-06 | `61919d52c` | Hand-rolled listener and hook-tls replaced by rust-support local-transport | "the older protobuf still read" for discovery |
| 12-06 | `f2e923aad` | ctxloom's own config intake deleted for tidemark and ply | five red tests "conflict with a ruling (see the report)" |
| 12-08 | `4d567b303` (branch) | `ChildLaunched` to `OwnLaunched` to `AgentLaunched` | see E |

**Turn-as-command to streaming:** not landed. `engine-claude`'s module doc still says "a child agent runs turn-as-command" (4 hits), and the `-p` path is live for one-shots. The streaming child port is decision N1-N8 of 2026-11-10.

#### E. In-flight work

**origin/main since local main (112 commits):**

- **Daemon wedge:** registered lock holds, start-up timing, supervisor health wait.
- **Leases:** `9612300f8`, lease liveness in memory.
- **Containers:** `network.host_ports` through `EngineSettings`, `LaunchSpec` and `Launch` (`77ccbbf40`); the static guest binary mounted.
- **Engine neutrality:** an engine-neutral terminal-wake port (`3b3f384c0`); resume is the engine's word (`7c8dda9c0`).
- **New crates:** pty-ports and pty-unix.
- **Init:** project-id reuse fixes.
- **MCP:** compact views.
- **HOME:** `d3d9cf734`.
- **Most touched:** `ctxloom` binary tests, `ctxloom-daemon`, `daemon-api`, `run-ports`, `ctxloom-compose`, `runs`.

**AgentLaunched / one launch planner** lives in worktree `/home/babbitt/.ctxloom/worktrees/high-tight-gulf/freezable-spotty-paver/developer`, branch `ctxloom/freezable-spotty-paver/developer`. It is based on 314589320, 13 commits ahead and 112 behind origin/main, and paused at 10:10 for disk.

- **Committed:**
  - Red tests, ignored, that a one-shot's order equals its agent's hosted child plan (`6aac2d672`, `05a5d9d03`).
  - `RecordOwnLaunch` / `OwnLaunched` (`4d567b303`); `daemon-board` reads it (`edabcb3e3`).
  - Ownerless sessions hosted and re-hosted like a child (`23670a864`, `7eac64818`, `27ed8a3f9`).
  - Claude's stdin on its own writer thread (`c0996f0c4`).
  - `Launcher::launch_run` by root, `step` gone (`da18676ad`).
  - Lock released before run end (`ae0025303`).
  - T10 red test (`32eaba36c`).
- **Uncommitted (6 files):** `proto/ctxloom/sessions/v1/daemon.proto` and `sessions` `aggregate.rs`, `daemon.rs`, `lib.rs` plus tests replace `OwnLaunched` with `AgentLaunch`, `RecordAgentLaunch` and `AgentLaunched` (keyed `agent-launched:<session>`). `LaunchChild` now emits `ChildAdmitted`.
- **Not started:**
  - `daemon-board` still reads `OwnLaunched`.
  - `lib.rs` folds `AgentLaunched` as a no-op.
  - No upcaster for stored `ChildLaunched`.
  - The planner merge (`one_shot.rs` with `plan_child`) and the streaming switch for one-shots.

**Other active branches (all 2026-12-08):**

| Branch | Work |
|---|---|
| `scarce-uninvited-negative` (11 ahead) | read-model locks only on the blocking side; lock-order tracking in every build; `held-projection`, `daemon-api-grpc`, `ctxloom-daemon` |
| `blooming-wrinkly-dagger` (6) | delivery step keyed by run; a message recorded fed only once the engine wrote it; `pending-messages` folds `SessionReopened` |
| `unvalued-unfrosted-upswing` (2, WIP) | session standing from recorded facts; a removal holds the session lock |
| `gentile-sulphuric-bolt` (2) | the server holds the single-instance lock; the supervisor holds its own |
| `stainable-bondless-kennel` (2) | `top` renamed `deck` |
| `affecting-gigantic-brunt` (4, level with origin) | credential verdict resolves env as a run does |
| `headed-coconut` (5, 106 behind) | per-run socket and token; `RunCredentialIssued` fact; the run gate admits hook facts |
| `owner-content` (1) | the fragment's rules 5 and 6 text, which matches the uncommitted edit in main's working tree |

**Stale:** `night1203/containers-agents`, `fix/cas-everywhere`, `fix/config-lost-update`, `fix/trust-set-hardening`, `feat/library-watcher` (32 dirty files), `night/resolved-credential-gate`. `ctxloom--possum-upcast` is prunable.

**Outside the repo:** angzarr task ample-arena (CatchUp is O(history) per commit) is ruled "fix now"; ctxloom takes it as a pin bump. The projector bus move (D10, D11) is not started.

**Collision surface for a plan:** the `sessions` domain and its proto, `daemon-board`, `session-policies`, `run-launcher`, `engine-claude/child.rs`, `pending-messages`, `held-projection`, `liveness`, and `ctxloom-daemon` serve and supervise all have unmerged work.


---

**S22 report: setup, doctor, auth, reclaim, isolation, containers** (read-only; nothing built, run or written)

#### 1. Concept map

- **Credential verdict**: "can engine E authenticate agent A's run here". Today it is a doctor/init table (auth-application plus library `engines.rs`) beside the run's evidence (run-application `credential.rs` plus adapter `child_env`).
- **Doctor report**: rows, each of which should be a question the run already answers. Today it is assembled on the client from three RPCs.
- **Container host**: one (engine CLI, ownership, image) per machine and project. Today it is chosen in six places.
- **Surface delivery**: `Setup` plans through `EngineSurfaces` and writes only through `SurfaceStore`/`ForeignFiles`; it writes no file itself.
- **Hook answer**: what the daemon offers a hook, plus the print-then-ack. No fact is owned here; the ack becomes a sessions-stream fact through the outbox.
- **Session removal**: a planned or applied destroy with a `RemovalStep::Worktrees` step. The removal intent belongs to the sessions/projects aggregate; reclaim-application only orders calls.
- **Init**: needs-as-data (daemon preview), the setup plan (pure), the interview (client terminal).
- **Sealing**: one small `Sealing` over project evidence; `KeysSeen` is a fact to the projects aggregate. Clean.

#### 2. Cruft items, ranked

**S22-1. Two credential resolvers; the doctor/init one is half dead. VERIFIED** in slice; the run side read at `run-application/src/credential.rs:57-94`, `run-ports/src/settings.rs:148-175`, `engine-claude/src/drive.rs:193,363`, `engine-opencode/src/drive.rs:260`.
- Evidence:
  - `auth-application/src/lib.rs:322-370` (`needs`) reads `engines::engine_settings` through a probe agent, so only the engine block speaks; an agent's own `auth.use` is never seen. It runs over `evaluated::from_texts` (`library/src/config/evaluated.rs:381`): no trust strip, no env or `--config-set` layers.
  - Variable lists exist three times: `engines.rs:154` `accepted_variables`, `:167` `builtin_variables` (both commented "a mirror of what the adapters declare, until they declare it"), and the adapters' `child_env`. `:180` `required = engine != "opencode"` is a fourth engine fact.
  - Because opencode declares `child_env: &[]`, `credential.rs:85-87` falls back to the library table: a workaround for the missing declaration.
  - `child_remedy` (`lib.rs:409-410`) and `remedy` (`:490`) hard-code `"claude-code"` and `CLAUDE_CODE_OAUTH_TOKEN`.
  - The only shared piece is `run_ports::credential_set`. 19-F1/D5b still holds after the 12-06 config rework.
  - New: `Auth::status` and `Row` (`lib.rs:41-68, 190-244`) have no production caller, tests only; doctor uses `needed`, AuthStatus uses `agent_token_exported` and `file_only`.
- Target: adapters declare, per credential type, variables, optionality and login kind (in `Declared`). One `credential_verdict(effective settings of agent, declared, is_set)` is used by the run's evidence and by doctor per agent in use.
- Deletes: about 190 lines of auth-application (`needs`, `Need`, `Login`, `status`, `Row`), about 35 of `engines.rs`, `from_texts` (about 20), the fallback in `credential.rs`.
- Rulings: 53, 64, 65, 69, 79, 81, 2026-11-19 (primary signs in, so a warn). All survive as outputs of the one verdict.
- Stored data: none. Risk: doctor wording.
- Test: a table over (config, exported names, agent) asserting doctor's `ready` equals "the run's `CredentialEvidence` is not refused".

**S22-2. Doctor is assembled on the client from three RPCs and reads the config four ways. VERIFIED** (`setup-cli/src/lib.rs:238-360`, `ctxloom-daemon/src/setup_reads.rs`, `ctxloom-compose/src/setup.rs` read).
- Evidence:
  - `Doctor::report` (`doctor-checks/src/doctor.rs:223-311`) makes 10 rows plus 4 optional ones. setup-cli then calls the container RPC and CheckManage and splices `container` and `engine-wiring` in by searching for the row named `engine-ingestion` (`setup-cli/src/lib.rs:285-289`). Row order lives in `NAMES`, in four `insert(len-1)` calls and in the splice.
  - Config is read as raw project YAML (`checks.rs:93, 173-198`), as `from_texts` (credentials), as `load_config` with `Flags::default()` (`doctor.rs:319`) and through four separately built `Library` closures with default flags (`setup.rs:71-109`). The read's trust flags never reach doctor.
  - `checks.rs:189-198` accepts `engine` only as a scalar or sequence, so the canonical `engine: {use: ..}` map counts as unbound (19-F6).
  - `hooks-registered` and `stale-hooks` parse claude's JSON from three hard-coded `.claude` paths (`doctor.rs:205-219`, `hooks.rs` whole). `engine-wiring` answers "hooks present / at launch" for every engine through the port (`setup-application/src/manage.rs:134-144`). One report, two answers; opencode is invisible to the first.
  - Mirror structs: surface-ports wiring → `BackendStatus` → `v1::ManagedBackend` → `doctor_checks::EngineWiring`; and `container_application::CheckReport` → `v1::ContainerCapability` → `ContainerFacts`.
  - The six `reporting_*` Option builders ("none wired, no row") have one production composition.
- Target (the rule): a doctor row is the run's own check called with the run's own loaded config. Rows: config = `load_config` under the read's flags; agents = the planner's `agents_unresolved`; credentials = S22-1; container = the launch gate (S22-3); hooks = `EngineSurfaces::wiring`, with a `stale_hooks` on the port. The daemon returns the whole report, and `--check X` is a request field.
- Deletes: `doctor-checks/src/hooks.rs` (149), `checks::hooks`, `settings_paths`, `present`, `text` (about 60), the raw-YAML half of `agents` (about 50), `EngineWiring` and `ContainerFacts` with their CLI mapping (about 110, of which about 80 in setup-cli), the builders (about 70), setup-api (69). About 500.
- Rulings: 163 (binary's file name) and 2026-11-08 (hook form) move into the engine adapter; "container probe takes seconds, so only on request" stays as a request flag.
- Stored data: none; the `RunDoctorRequest` proto gains `check`.
- Test: for each (project fixture, env), `doctor.fail_rows().is_empty()` equals "`run --dry-run` is not refused", with an `engine: {use: mock}` agent as one fixture.

**S22-3. "Which runtime, which ownership, which image" is decided six ways. VERIFIED** in slice; compose `container_hosts.rs` and `containers.rs` read; `container_launcher.rs` only lines 30-75.
- Evidence:
  1. Launch gate, `ctxloom-compose/src/container_hosts.rs:58-99`: `rootless_engine()` (podman only), then choose, then present.
  2. `Containers::check` (`container-application/src/lib.rs:247-252`): rootless, else first reachable, else first installed.
  3. `build` (`:329-338`): `--runtime`, else rootless.
  4. `prune` (`:367-368`): first reachable, which is docker because `RUNTIMES = ["docker","podman"]` is "in preference order" (`container-runtime/src/runtimes.rs:161`).
  5. `HostContainerReleases` (`releases.rs:39`): rootless.
  6. The probe (`probe.rs:127-138`): CLI by `runtime == "podman"`, ownership by uid.
  - Ownership disagrees: `rootless_engine` says podman is always `Rootless` (`runtimes.rs:148-153`); the probe says podman at uid 0 is `Rootful`.
  - uid/gid come from parsing `/proc/self/status` (`probe.rs:47`) in one place and from spawning `id -u` in another (`container_hosts.rs:52-55`). SELinux is read at both sites.
  - Each `installed()` runs `info` on every runtime with a 10 s bound; `check` and `build` call it twice.
  - `present` bypasses `EngineCommand` with raw `["image","inspect",..]` (`runtimes.rs:146`) under a 10 s bound, while `base_image` inspects through `EngineCommand::ImageInspect` under the 3600 s `BUILD_DEADLINE` (19-F9).
  - New: init offers and writes `container-rootless` and `container-rootful` whenever `capability().reachable` (`setup-cli/src/lib.rs:101-107, 446-470`; `init-application/src/setup.rs:21`). The launcher says "only a rootless container engine is supported" (`container_launcher.rs:49-51`). Docker-only machines get agents every launch refuses; `rootful` looks unlaunchable anywhere (INFERRED: launcher body not read).
  - 19-F4 and 19-F5 are these.
- Target: one `container_host(machine, project, engine) -> Result<Host{cli, ownership, user, selinux, program, image, image_present}, Unavailable>` in container-runtime, probed once per call. Launch, check, build, prune, release, probe, the doctor row and init's offered choices all take it.
- Deletes: about 120 production lines (`reachable`, the `chosen` chain, `rootless_runtime` on the port, the probe's own CLI/ownership, `id_of`, the duplicate SELinux read), plus the bug class.
- Rulings: "rootful is never swapped in for rootless"; "a run never builds or pulls"; G10.
- Stored data: none. Risk: prune on docker-only machines changes; decide whether docker images are still ctxloom's.
- Test: with fake runtimes {docker answers, podman absent}, `check.can_launch`, init's offered runtimes, `build` and the launch gate all say the same word.

**S22-4. Removal: worktrees deleted outside the recorded removal; liveness in three enums; the sweep pre-decides what `remove` decides. VERIFIED** in slice; `daemon-api/src/destroy.rs:280-360, 545-560` read, the rest not.
- Evidence:
  - `reclaim-application/src/remove.rs:55-82`: classify, plan, classify-and-delete worktrees, then `remove(yes)`.
  - The domain already has `RemovalStep::Worktrees`, but `destroy.rs:551-558` runs it only `if resumed`, because the first pass did it before the destroy was accepted. That is exactly 19-F2: checkouts gone, destroy then refused.
  - Liveness for one sweep row comes from `view.state` (`sweep.rs:234-252`), the removal's lock evidence (`destroy.rs:311-322`) and a fresh `LockFiles::lock_state` probe for the worktree leaf (`isolation-application/src/worktrees.rs:192-194`). These are `State{Live,Ended,Unknown}`, `Refusal::{NotProvenDead,LockHeld}` and `Owner{Alive,Dead,Indeterminate}` over `LockState`: D3 inside one loop.
  - `sweep.rs:253-260` duplicates `Refusal::Kept` (`:435-439`), word for word.
  - A `--yes` purge classifies worktrees three times and plans twice (`sweep.rs:170, 424, 474`, each through `remove`).
  - `Workspaces::session_known` re-asks what `Removing::find` just answered (`destroy.rs:352-359`).
- Target: `remove` = plan (one evidence struct: one liveness reading, keep, retention, worktree standings); the aggregate accepts; then the steps run, Worktrees first, under the accepted removal. The sweep is `for view: plan → row`, with no table of its own beyond the purge age.
- Deletes: about 150 lines (`Owner`, the sweep's Live/Unknown/Kept arms, the double calls in `remove.rs`, `session_known`, the `if resumed` special case).
- Rulings: 2026-11-12 (safe order), 2026-11-13/14 (checkouts go only with their session), 98, 104, 87a.
- Stored data: removal step semantics only. Risk: medium (destructive path).
- Test: a resume takes the lock between plan and apply; nothing on disk changed and the refusal is `LockHeld`.

**S22-5. A hook's "nothing offered" has three causes and one meaning. VERIFIED** client side (`ctxloom-compose/src/hook_messages.rs:44-143` read); daemon `hook_context.rs` only grepped.
- Evidence:
  - `setup-application/src/hooks_wake.rs:87-90`: `unwrap_or_default()` on `None`; `:105`: `block = wake.is_some() && offered.is_empty()` (19-F3).
  - New third cause: the R4 rule `deliveries_asked(waiting, ..) -> &[]` (`hook_messages.rs:44-50`) also yields empty `offered`, so a wake prompt arriving while a printed delivery is still held is blocked with "no message waiting".
  - The delivery composer (`delivery.rs`, 180 lines: marker, cut, pointer, budget) lives in setup-application, though its production caller is the daemon (`daemon-api/src/hook_context.rs:32,190`). The client then re-joins and re-budgets (`hooks.rs:126-152`). `HOOK_CONTEXT_BUDGET` exists twice (D15).
- Target: the daemon's answer is an enum `Offered(ids, context) | NothingWaiting | Deferred(R4)`, and a transport miss is `NoAnswer`. Only `NothingWaiting` blocks a wake. The composer and the one budget constant sit beside the daemon handler; the hook client only prints and acks.
- Deletes: the client-side compose and `remaining` use and one constant; `delivery.rs` moves. Net about −40, plus the false block.
- Rulings: 2026-11-18 (terminal wake, 10,000 budget, <20 ms), 2026-11-19 (print, flush, ack), 2026-12-05 (R4).
- Stored data: the `DeliverHookContext` response gains a reason.
- Test: with `HookContexts` returning `None` for a wake line, `block == false` and no ack is sent.

**S22-6. Init has two question channels and re-decided rules. VERIFIED** (`setup-cli/src/lib.rs:395-600`, `ctxloom-wiring/src/interview.rs:225-262`, `setup_reads.rs:96-129` read; `daemon-api/src/init.rs` outlined only).
- Evidence:
  - The daemon preview serves needs-as-data (`init-application/src/needs.rs`), but the CLI asks the remote questions itself (`setup-cli/src/lib.rs:558-589`) and rewrites the runtime need's text and choices (`runtime_choose`, `:446-470`), so `runtime_question()` has two wordings.
  - Engine and runtime validation is CLI-only (`:476-516`, 18-F5).
  - The interview text gets `"\n"` added in the daemon (`setup_reads.rs:120`), stripped in wiring (`interview.rs:236-240`) and re-added by `init_application::prompt` (`lib.rs:134-140`). `read_prompt()` is called twice per interview.
  - `PREMISED_TRIES` bounds every `Choose`.
- Target: every question is a need from the preview (remotes and runtime included, runtime choices already filtered by S22-3); the apply validates; the CLI only asks and renders.
- Deletes: about 150 lines in the CLI, the remote and runtime constants' second home, the newline dance.
- Rulings: 89, 106, 128, 2026-12-02 (default setup), 2026-11-19 (init answers one message), D2, D9.
- Stored data: none.
- Test: off a terminal, `init --dry-run` JSON lists every question the terminal flow would ask.

**S22-7. The tiny `*-api` crates. VERIFIED.**
- setup-api (69 lines): `Report` to and from `v1::DoctorCheck`, including `Status` to a string and back, where an unknown word becomes `Info`.
- surface-api (134): three result mappers and one request mapper; also used by surface-cli's in-process route (`surface-cli/src/in_process.rs:8-38`, 18-F6), a second way to run materialize.
- isolation-api (18): two functions re-exporting `isolation_axes` word lists. `workspace_words` has no caller. Its two ledger reasons (`arch-rules.toml:338, 348`) say "read-back of worktree messages", which the crate does not contain.
- These exist because frontends may not see use-case or domain crates. They are lint dodges, each paid for with a ledger entry.
- Target: the frontend renders the proto message (make `Status` a proto enum); the result-to-proto mapping lives in the daemon handler; the axes words come from the allowed "pure domain value crates" set (L3).
- Deletes: 221 lines, 3 crates, about 8 ledger entries.
- Stored data: the wire field type of `DoctorCheck.status`. Rulings: 2026-11-27, 2026-12-03.

**S22-8. Engine knowledge outside the adapters (L6 additions). VERIFIED.**
- `container-application/src/lib.rs:46-49` holds the claude-code and opencode Containerfile layers; `ctxloom-compose/src/containers.rs:150-156` maps engine names to layers, including `("mock","")`.
- doctor's `.claude` paths; the two auth remedies that name claude (S22-1).
- Target: an engine adapter declares its image layer and its settings files.
- Deletes: about 30 lines; moves 2 assets.

**S22-9. Spec render, then parse, then prove. VERIFIED.**
- `validate` renders the argv and re-parses its own output (`container-runtime/src/spec.rs:455-713`, about 260 lines) to rebuild `Mounted` for `proofs.rs`.
- The podman tmpfs form (`:640-641`, `Why::TmpfsCopyUp`, doc `:18-20`) is never rendered. `Flavour` has one variant. `SpecKind` is written and never read. `validate_argv` has no outside caller.
- This is pinned by containment gate G10 (the argv allow list is the last line of defence). Keep the allow list, but the proofs could take typed mounts; delete the dead podman-tmpfs arm now (about 15 lines). Low priority, high care.

**S22-10. Materialize odds. VERIFIED.**
- `status()` (`setup-application/src/materialize.rs:461-474`) compares failures (per kind) with engines (per engine): two refused kinds on one of two engines is reported `failed`.
- Three ways to say "write nothing": `dry_run`, `validate_only` (`surface-api/src/wire.rs:124`), and no `--to` without `--yes` (`materialize.rs:140`).
- `check` calls the whole `materialize` once per engine for `stale_kinds` (`manage.rs:181-208`), so `library.package` runs N+1 times.
- `SurfaceStore::read_absolute` doubles as a generic file reader (the transcript at `hooks.rs:236`, the diff file at `materialize_diff.rs:109`).
- 19-F7 and 19-F8 stand.

**S22-11. Diagnostic boilerplate. VERIFIED** count: about 660 lines of hand-written `code`/`args`/`Display`/`diagnostic_samples` across `setup-application/src/error.rs` (about 100), `auth-application/src/note.rs` (about 95), `reclaim-application/src/error.rs` (about 70), `isolation-application/src/error.rs` (about 70), `container-application/src/lib.rs` (about 100), `container-runtime/src/images.rs` (about 110), `spec.rs` (about 75) and `spec/agent.rs` (about 45). A derive covers all of it.

**S22-12. Test support.** `setup-application/src/lib.rs:19-20` declares `#[cfg(test)] mod fakes` (466 lines), so the fake is not exported. That is why `surface-cli/src/world.test.rs` copies it; the review's section 4 says it "exists and is exported", which is not so. It needs a `test-support` feature.

#### 3. Dead code and one-caller list

- `auth-application/src/lib.rs:190` `Auth::status`, `:45` `Row`: tests only.
- `setup-application/src/hooks.rs:179` `Setup::session_start`, `:216` `Setup::skill_mates`: tests only; `execute_hook` is the one entry.
- `setup-application/src/lib.rs:132` `Setup::engine_names`: tests only.
- `setup-application/src/materialize.rs:547` `inputs_of`: a one-line wrapper.
- `isolation-api/src/lib.rs:16` `workspace_words`: no caller.
- `isolation-application/src/worktrees.rs:150-159` `WorktreeUse` default body, and the `harp: None` mode: no production caller passes `None` (INFERRED; the `session worktrees list` route was not traced).
- `container-runtime/src/spec.rs:56` `Flavour`, `:69` `SpecKind`, `:356` `TmpfsCopyUp`, `:337` `pub validate_argv`.
- `container-runtime/src/exec.rs` has three spawn wrappers (`answers`, `run`, `run_reporting`).
- `ctxloom-daemon/src/setup_reads.rs:47` builds `deps` for every read; only CheckManage uses it.

#### 4. Stale docs and comments

- `setup-application/src/lib.rs:6-8`: names `Setup::install` and `Setup::gitignore_install`; neither exists.
- `setup-application/src/manage.rs:1`: "scaffolding the project"; nothing there scaffolds.
- `reclaim-application/src/age.rs:1` "`--older-than` and `--older-than`", and `init-application/src/lib.rs:11` "for init, nor for `init`": rename residue.
- `isolation-application/src/lib.rs:3-5`: "a purge removes…", but `reclaim-application/src/sweep.rs:383` says `session worktrees purge` is retired.
- `container-runtime/src/spec.rs:23-24`: "the agent … kinds arrive with the launcher"; `spec/agent.rs` exists.
- `container-runtime/src/runtimes.rs:121`: "the first engine that answers is not rootless"; the code looks for podman anywhere. `:160`: "preference order" lists docker first.
- `container-runtime/src/exec.rs:27`: "no caller writes engine flags of its own"; `runtimes.rs:146, 266` do.
- `ctxloom-compose/src/container_hosts.rs:1-2` (outside the slice): "the first runtime installed and answering".
- `container-application/src/lib.rs:12`: "ship in both builds" (INFERRED stale, after eliminate-embedded).
- `doctor-checks/src/lib.rs:10`: `agents-resolve` described as "names an engine" only.
- `arch-rules.toml:338, 348`: the isolation-api reason.

#### 5. Rulings cited

- 53, 64, 65, 69, 79, 81, 2026-11-19: the credential rows' shape and wording (auth-application `lib.rs`, doctor `checks.rs:225-233`).
- 163 and 2026-11-08: a hook entry is `hook <engine> execute <Event>`, by `ctxloom` or the binary's name (doctor `hooks.rs`, `doctor.rs:43`; setup `hooks.rs:84`).
- 2026-11-17: hooks read the library through the daemon (setup `hooks.rs:32-36`).
- 2026-11-18: terminal wake, no steer to a primary, 10,000 budget (`hooks_wake.rs`, `delivery.rs`).
- 2026-11-19: containment marker, print-then-ack (`delivery.rs:36`).
- 2026-11-12: launch carries hooks and a refresh releases (`materialize.rs:313`); safe removal order (`remove.rs:2`); clean path separators (`clean.rs:30`); `premised` default (init).
- 2026-11-13/14, 98, 104, 87a: the sweep.
- 152: exit classes (setup and isolation errors).
- D24: owner's voice bytes (`owner_voice.rs`, tooling.md).
- 128, 89, 106, 2026-12-02 (supersedes 117), D2, D9, M4: init.
- s4-Q14, H4, H-Q5, H-Q7(a), H-Q8(a): holds (both `held.rs`).
- OD-8, OD-9, j000300, j001300: companions and foreign worktrees.
- 2026-11-27: backend never depends on a frontend; per-project sealing.
- G10: one spawner, one argv renderer.
- ADR 0037; T30/S51.

#### 6. Coverage ledger

Read in full:
- auth-application: `lib.rs` 500, `note.rs` 147.
- doctor-checks: `checks.rs` 812, `doctor.rs` 362, `held.rs` 137, `hooks.rs` 149, `lib.rs` 63.
- init-application: `lib.rs` 144, `companions.rs` 54, `interview.rs` 161, `needs.rs` 139, `setup.rs` 180.
- reclaim-application: `lib.rs` 48, `age.rs` 63, `clean.rs` 95, `error.rs` 103, `held.rs` 83, `purge.rs` 45, `remove.rs` 115, `sweep.rs` 500.
- isolation-application: `lib.rs` 23, `worktrees.rs` 266, `error.rs` 98.
- container-application: `lib.rs` 558.
- sealing-application: `lib.rs` 74.
- setup-api 6+63, surface-api 6+128, isolation-api 18.
- setup-application: `lib.rs` 184, `hooks.rs` 286, `hooks_wake.rs` 128, `delivery.rs` 180, `diff.rs` 39, `owner_voice.rs` 39, `materialize.rs` 553, `materialize_diff.rs` 160, `manage.rs` 273, `config_write.rs` 244, `error.rs` 187.
- container-runtime: `lib.rs` 53, `exec.rs` 173, `markers.rs` 77, `probe.rs` 176, `releases.rs` 73, `runtimes.rs` 198, `images.rs` 535, `spec.rs` 717, `spec/agent.rs` 177, `spec/proofs.rs` 308.

Not read in full:
- `setup-application/src/fakes.rs` (466, `#[cfg(test)]` only): first 60 lines.
- Tests: only `setup-api/src/wire.test.rs`; the rest consulted by grep.

Outside the slice, partial: `daemon-api/src/destroy.rs` (280-360, 545-560), `daemon-api/src/init.rs` (outline), `daemon-api/src/hook_context.rs` (grep), `container_launcher.rs` (30-75), `setup-cli/src/lib.rs` (225-365, 395-600), `worktree-git` (outline).

No concurrency dodge was found in the slice: every deadline here is a give-up bound, not an odds-lowering limit.


---

#### S25 report: feature files, user docs, acceptance-test support

Read-only throughout, with one slip: I wrote a scratch awk file to `/tmp/claude-fprose.awk` and deleted it in the next call; nothing in the repository was touched. Coverage is thinner than the brief's "end to end": the feature tree is 20,125 lines (not 13,000), so I read prose, comments and titles, not every step (ledger in section 6).

##### 1. Concept map

- **Nouns:** session (with transcript, worktrees, asks), run, agent, engine, profile, bundle (fragment, command, skill, mcp-server, hook), remote, deps, companion, project (trust, key, materialize, hooks, uninstall, clean), config, container, daemon, top, doctor, init, search.
- **Verbs:** list (bare noun), show, create, edit, remove, export/import, default, launch/send/clear/close/stop/restart/title/keep/answer, pull/check/upgrade/hold.
- **One write protocol, stated once:** preview carrying questions and an etag, apply under a client-chosen request id, one retry on a new daemon (`cli/daemon.feature`, `atomic_writes.feature`).
- **Session** (harp, permanent) has incarnations; each incarnation is a **run**; a run has **turns**. A child is a session with an owner; a one-shot is "a daemon-hosted child" (`run.feature`).
- **Liveness** is specified twice: the session lock (run, session, session_remove) and the run's lease (`leases.feature`).
- **Hook facts** go to the daemon or into the session's hold under `~/.ctxloom/held`.
- **The spec carries its own history:** about 900 comment lines cite rulings, Go symbols or "new/changed/substitution", against the plan's stance that none belongs there.

##### 2. Cruft items, ranked

**S25-1. Liveness is specified twice, and the features pin both.** INFERRED (prose and titles read; step bodies not).
- Evidence, lock side: `cli/run.feature` Rule "A run holds its session's lock ... so its session reads live"; `cli/session.feature` "The listing takes each session's state from its lock"; `cli/session_remove.feature` "Only a session whose lock proves it ended is removed".
- Evidence, lease side: `cli/leases.feature:7-30` says "Nothing probes an advisory file lock, a pid or a file", and has a scenario "ends its run for runner loss though its session's lock is still held".
- This is D3 seen from the spec: the destroy refusal and `session list` state read one truth, the run's end reads another.
- Target: one liveness fact (the lease on the run stream); `STATE_LIVE|ENDED|UNKNOWN` and the remove refusal derive from it.
- Deletes: the lock Rule in `run.feature`, the lock scenarios in session and session_remove (about 120 feature lines), `procs.test.rs` lock probes (71), plus the production lock (not my slice).
- Rulings: 92, P5 (2026-11-25, 2026-11-27), 104 (`--even-if-live`), landlock 8A. Stored data: `locks/<harp>.lock` files go.
- Risk: a lease notices death within its period, not at once (the cost `leases.feature` states); `session remove` on "unknown" needs a defined answer.
- Test: kill a frontend without releasing; `session list` says live until the lease alarm, then ended; `session remove` is refused before and allowed after, with no lock file anywhere.

**S25-2. Two process models are still specified, and opencode's is still built.** VERIFIED for the docs and feature text; production confirmed only by grep.
- `journeys/j001000_transcript_capture.feature:165` says "A one-shot's assistant is a child turn (`claude -p`)" with "per-turn events".
- `docs/config/permissions.md:158` documents "an opencode one-shot (`opencode run`) has no way to ask".
- `crates/adapters/driven/engine-opencode/src/drive.rs:239` still builds `["run","--format","json"]`.
- "A child's turn" is used for a one-shot in `run.feature:721, 979, 1037` and `engine_env.feature:95`.
- Target: one streaming process model; a one-shot is a hosted session with one message.
- Deletes: the wording, plus the permissions.md caveat once opencode one-shots stream. Rulings: 51, 115, and today's one-process-model ruling. Stored data: none.
- Test: an opencode one-shot whose permissions say "ask" lists an ask, as a claude one-shot does.

**S25-3. The launch record is specified on the owner's stream.** VERIFIED (text).
- `cli/session_children.feature:24`: "the command puts it on the owner's `LaunchChild`, so it rides the events that record the launch". The client supplies the sealed environment (L4).
- `cli/launch_spec.feature` already says the plan is the `spec` of the launched run's `RunEnqueued`.
- `docs/decisions/daemon-night-20261110.md` D-N14, D-N25, D-N45 describe `ChildLaunched` on the owner and the 0600 hand-off file.
- Target: `AgentLaunched` on the launched session's stream; the daemon plans the environment from the caller's environment sent with the request; nothing the aggregate decides on is client-built.
- Deletes: the paragraph, and about 15 steps asserting "no hand-off file" (`session_children.feature:65, 93-265`, `trust.feature:248`, `top.feature:1077`, `launch_spec.feature:69-75`) that pin the absence of an artifact retired at P3. The scenario title "A close ends the child's engine, deletes its hand-off" (`session_children.feature:248`) names a thing that no longer exists.
- Stored data: `LaunchChild`/`ChildLaunched` shape.

**S25-4. Five ways to end a session's work, four ways to stop the daemon, three deliverers of a hold.** VERIFIED (text).
- Session:
  - `session stop` ends the run and the child stays open;
  - `session close` ends it for good, with a cascade;
  - `session restart`;
  - a signal to `run`;
  - `session remove --even-if-live` (purge build only).
  - Also `child_close` and top's `c`/`x` keys, the three-frontend rule of D14b.
- Daemon: `daemon stop`, `daemon stop <duration>|now`, `--drain` (uses `daemon.drain_timeout`), `--even-if-live`; SIGTERM is a drain and a second SIGTERM is a plain stop (`daemon_stop.feature`). `--drain` equals `<duration>` with a default.
- Hold: "by their session's next hook, by every command on its way in, and by a starting daemon" (`daemon_stop.feature`, `daemon.feature`), with a version rule ("not older") decided in the client.
- Target: stop(run) and close(session) as the only two session verbs, restart being stop plus owe; `daemon stop [<duration>] [--even-if-live]`; one hold deliverer.
- Rulings: OD-54, OD-62/63, UX ruling 6, D14c, OD-59, s4-Q14.
- Test: `daemon stop --drain` and `daemon stop <drain_timeout>` produce the same record.

**S25-5. Spelling pairs the features pin.** VERIFIED (titles).
- `--all` "is still accepted and means the same" (`top.feature:592`), against the feature's own rule "an alias quietly accepted alongside it would leave two names ... forever" (`run.feature:85`).
- `rm`/`ls` aliases with their own outlines (`bundle.feature:689`, `profile.feature:571, 141`).
- `session send --session <harp>` and `session remove --session <harp>` against positional `<harp>` on every other session verb; `session answer <ask>` or `--session <harp>`.
- `--agent` or `--engine` on run.
- `agent --env NAME` and `NAME=TEMPLATE`.
- `engines.<e>.env` as a schema-9 list migrated in memory (`engine_env.feature` Rule "A schema 9 list ... migrates in memory") while `engine.feature:384` says "A prerelease breaks without migrating".
- `companions` as a schema 7/8 list (`docs/companions.md:51` "Go compatibility").
- `bundle mcp-server edit` and `set`.
- `version`, `--version`, `--format json version`.
- `daemon ensure` beside start-on-demand.
- `doctor --check container`, while `container.feature`'s prose still says `check`.
- Two filters in top (the daemon's and the screen's).
- `run --session` (resume) beside a pending `session resume` (un-pause).
- Target: one spelling each; hard migrate, per the plan's stance.
- Deletes: about 150 feature lines plus the two in-memory upcasts. Stored data: config schemas 7-9 stop reading.

**S25-6. About 20 scenarios pin the absence of a retired thing.** VERIFIED (titles). This is against `docs/plans/ctxloom-features.md:16` and `docs/reviews/2026-11-06-vocabulary.md:6` ("no spec asserts that a retired name is gone").
- `engine.feature:376-478` (llm block, noun, `--llm` twice, `engine_home`).
- `agent.feature:328, 689, 728, 738, 862`.
- `run.feature:947`.
- `doctor.feature:445, 451` (`--fix`, `legacy.go`).
- `doctor_check.feature:54`.
- `session.feature:232` ("gone, not hidden").
- `session_remove.feature:46`.
- `mcp.feature:98, 111, 122`.
- `profile.feature:403`.
- 11 "no CTXLOOM_PERMIT_ variable" steps in `engine_env.feature`.
- Deletes: about 250 feature lines and their steps; strict decode's unknown-key test covers them all once.

**S25-7. Dead spec: 1,326 lines of features tagged @pending at Feature level, plus pending Rules.** VERIFIED.
- All nine `probes/*.feature` (1,036 lines; "there is no Rust live lane yet").
- `cli/startup_boundaries.feature` (161; describes Go's reapers and sync).
- `cli/context_status.feature` (88; `contextmetrics.Append`).
- `cli/fragment_draft_premise.feature` (41).
- Pending Rules: run (the container gates, the MCP refusal, `--engine mock`), session (pause/resume; "the daemon has no pause"), materialize (2), manage (2), mcp (2), j002200 (2), j002300 (3), j002400.
- The parity lint (`gherkin_lint.test.rs`, 559 lines) exists to keep these byte-equal to Go.
- Target: a spec states what ctxloom does; pending text moves to the task log.
- Risk: loses the Go parity record; the owner should rule.

**S25-8. Feature prose contradicting newer rulings in the same tree.** VERIFIED (text). The lines are in section 4; the pattern is that a Rule's prose was not rewritten when a later ruling reversed it.

**S25-9. Acceptance-test support: six Worlds, eight polls, no shared crate.** VERIFIED by structure, not by step bodies.
- Sizes: `*.test.rs` total 55,460 lines. Step glue `gherkin*.test.rs` is 30,928 (56%) for 20,125 feature lines and about 1,120 step definitions; `gherkin_daemon.test.rs` alone is 9,851 lines and 367 steps, serving about ten features.
- Shared helpers: `gherkin_common` 1,696, `files` 450, `procs` 71, `companion_stub` 174, `gherkin_spy` 120, `gherkin_cast` 514, `gherkin_features` (discovery) 1,311, `gherkin_lint` 559.
- Non-gherkin binary tests: `library*.test.rs` 8,846, `daemon.test.rs` 3,278, `mcp_serve.test.rs` 788, `session.test.rs` 889, `tui_adopt.test.rs` 949.
- Duplicates:
  - `struct World` six times (`gherkin.test.rs:55`, `gherkin_surfaces.test.rs:51`, `gherkin_isolation.test.rs:31`, `daemon.test.rs:182`, `mcp_serve.test.rs:315`, `deps.test.rs:337`); `Ran` twice (`main.test.rs:267`, `gherkin_features.test.rs:128`).
  - Deadline-and-sleep polls: `daemon.test.rs:269` `until`, `gherkin_daemon.test.rs:986` `until`, `:1651` `wait_for`, `gherkin_leases.test.rs:89` `eventually`, `gherkin_top.test.rs:375` `until_line`, `gherkin_top_screen.test.rs:252` `until`, `main.test.rs:439` `await_known_by`, `gherkin_daemon.test.rs:5460` `await_known`. They differ only in 50 or 100 ms, 60 s or a parameter, and whether the daemon log is dumped.
  - Daemon-log readers: `library.test.rs:74`, `gherkin_daemon.test.rs:280`, `gherkin_top.test.rs:1205`.
  - Stub-engine builders in eight files (11 in `gherkin_daemon`).
  - `daemon.test.rs` is a hand-rolled end-to-end run of what `daemon.feature` and `session_children.feature` cover.
- A shared `acceptance-support` crate would hold:
  - the binary runner and `Ran`;
  - temp home and project (`files`);
  - one `eventually(what, within, f)` with log dump;
  - the daemon log and `ctxloom test record` readers;
  - the stub claude, opencode and companion;
  - the terminal stand-in;
  - one World with capability traits.
- Deletes: roughly 2,500-4,000 test lines (the estimate is by structure, not measured).
- Also 29 `sleep(` calls in `gherkin_daemon.test.rs` and 30 "within 10 seconds" steps; the right place for polls, but each marks a fact with no pushed "settled" signal (SETTLE).

**S25-10. Whole-sentence steps hide the surface.** INFERRED.
- Many When steps are bespoke sentences ("Alice runs a child agent on a file-only credential source:") with the command in a docstring. That gives one step definition per scenario, which is why glue is 1.5 times the spec.
- Target: `When I run "<cmd>"` plus fixture Givens; outcome steps by diagnostic code (the plan's "What remains" items 1-2, never done).

##### 3. Dead code and one-caller list

- `features/probes/*.feature` (9 files), `cli/startup_boundaries.feature`, `cli/context_status.feature`, `cli/fragment_draft_premise.feature`: never run.
- `cli/session.feature` Rules "Pending (not built): session pause/resume" and "the answer to a send": OD-45 dropped holds; the surface list still shows `pause|resume`.
- `ctxloom test watch-run`, `test session-events`: one feature each (`watches.feature`, one step). `CTXLOOM_TEST_TERMINAL`, `CTXLOOM_TEST_LEASE_SECONDS`, `CTXLOOM_TEST_CLOCK_OFFSET`: three test seams in the product binary.
- `main.test.rs:1-30` header: lists `ctxloom test open-store <project-id>` (a per-project store, superseded by one store).
- `gherkin_cast.test.rs` (514): the `@cast` tag appears on one scenario I saw (`engine.feature`); not counted across the tree.

##### 4. Stale docs and comments

- `cli/top.feature:4-8`: "each scenario is red until `ctxloom top` is built ... no proto exists yet". It is built. Same at `journeys/j002900:181`.
- `cli/top.feature` header: "It sends, stops, restarts and closes nothing", but the scenarios `m`, `c`, `x` do. `j002900`: "Nothing in `top` sends, stops or closes".
- `cli/top.feature`: "`ctxloom session session answer`"; `j002900`: "`ctxloom session asks answer`". The verb is `session answer`.
- `cli/library_changes.feature` ("THE RECORD IS THIN ... never holds a file's text"; fields `head_before`, `oid: git's id`) against `launch_spec.feature` P3 item 6 ("reversing 'nothing holds a file's text'") and the same file's scenario "A baseline lists every file ... with the bytes of each".
- `cli/atomic_writes.feature:16`: intent records "git's object ids", but the library is git-free (SHA-256).
- `cli/atomic_writes.feature:84`: "session lock, which moves inside the session's directory", against its own scenario `:385` ("beside the sessions directory, in none of them").
- `cli/session_remove.feature:19`: "its directory with its lock inside it".
- `cli/session.feature:8`: cites `cli/session_purge.feature`; the file is `session_remove.feature`. Also in `docs/plans/ctxloom-features.md:35` and `feature-analysis.md:357`.
- `cli/session_hooks.feature`: the description lists `hook stamp-plan`; the header says it is taskloom's.
- `cli/agent.feature`: cites cobra, `operations.SetAgent`, `internal/adapters/cli's formatDebtAllowlist`, `emit()`, "four flags", "posture" (ruling 134 removed it), `profile default`.
- `cli/container.feature`: `completeness_test.go`; "`runtime: container`" (the spelling is retired per `isolation_probe.feature:70`); the prose says exits 20 and 10, the title says "exits 3", and the table says 32/48/49.
- `cli/config.feature`: `agent set`, "WHAT `create` IS" (`config create` is not in Covers).
- `cli/doctor.feature`: "the trust store" (dead since ADR 0037), "was exits 10".
- `cli/engine.feature:4`, `engine_env.feature:3`: "RED (awaiting review): committed red on ..." while they run.
- `cli/engine.feature` table: "env — the host environment names", but the shape is now a template mapping.
- `cli/mcp.feature`: "what an agent sees listed as a resource" (tools only, OD-48 amended).
- `cli/manage.feature`: the file name and Rule "Installing scaffolds ..." are for a noun that is now `project`; its scenario "A re-run of init gives the project's private state its ignore rules" duplicates the one in `init.feature`.
- `cli/util.feature`: 40 comment lines of hew and Go internals (`Sel.Set`, `recordConfigPatch`).
- `j002100` prose: "a child that ran into its rate limit wait for her" (holds dropped, OD-45).
- `docs/companions.md:36`: "schema 9"; `engine_env.feature` moved the stamp to 10.
- `docs/relocated-homes.md:106`: session home `<ctxloom home>/sessions/<harp>/home/`; the features say `projects/<project id>/sessions/<harp>/home`. Its "Known gaps" 2, 5 and 6 are live defects (gap 5 is D6).
- `docs/reviews/2026-11-06-vocabulary.md` ("ruled, authoritative") differs from the features on:
  - `--permissions <mode>`;
  - the `agent_run` tool;
  - `--kind` (the feature says `--type`);
  - `session send <harp>` positional;
  - `install`/`uninstall`;
  - `config get/set`;
  - `--container-tool`;
  - `doctor --fix`;
  - `mcp-servers/` (the features use `mcp/<name>.yaml`);
  - model and effort as engine defaults (the features refuse them in the engine block);
  - 48 as "before any state was read".
- `README.md:3`: "ported from the Go ctxloom ... piece by piece". The rest is current.

##### 5. Rulings cited

**Document status:**
- Current: `README.md`, `docs/cli-output.md` (generated), `docs/config/project-data.md` (owner quote: "if the user wants to use an ex-repo containerfile/dockerfile or mapping, they can"), `docs/config/permissions.md` (except the `opencode run` line), `docs/companion-loadout.md` (DRAFT).
- Current with stale parts: `docs/companions.md`, `docs/relocated-homes.md`.
- Historical: `docs/plans/ctxloom-features.md` (2026-11-06; its "What remains" items 1-3 were never done and the features violate its stance), all four `docs/reviews/2026-11-06-*`, `docs/plans/taskloom-port.md` (2026-10-20; another product, 768 lines).
- Built, review pending: `docs/plans/engine-env-templating.plan.md`.
- Open proposal: `docs/plans/top-ux.md`.
- Historical and mostly superseded: `docs/decisions/daemon-night-20261110.md`. These are unattended design calls, not owner rulings; every entry heading was read with its first 330 characters.

**`daemon-night-20261110.md`:**
- N2-N7: the claude streaming child port (control plus observation iterator; held wake; echo is TurnStarted; `-p --input-format stream-json`; end/grace). Live shape; D8 says to share it.
- D-N9/22: stamped `requester`, absent means the user. Live.
- D-N11: `CloseSession` to `SessionClosed`. Live.
- D-N12: `SendMessage{urgency, supported}`, the client supplying capability evidence. Superseded in name (delivery) and it is L4.
- D-N13: a wake owes an incarnation.
- D-N14, D-N18, D-N25: `ChildLaunched` on the owner. Superseded by today's ruling.
- D-N16/17: the turn gate by message ids and pending-messages. The source of D1 and D2.
- D-N20: destroy tells links before the purge.
- D-N23: `daemon.endpoint`. Superseded (`daemon.discovery`, account home).
- D-N29: hidden `daemon send|close|clear|launch` writing the store in process. Superseded (ONE WRITER, 2026-11-25).
- D-N30: client spawns `daemon serve`. Superseded (supervise).
- D-N31: one store per project plus `RoutingEdge`. Superseded (one store).
- D-N32/36, S-N4: 100 ms poll and change-token fallback. Superseded by "pushed, never polled" (2026-11-23).
- D-N33: the run lock. Superseded by leases.
- D-N45: the hand-off file. Superseded (P3).
- D-N46: a hosted child planned by a dry run. The second planner of the exemplar.
- D-N48: permits. Retired 2026-11-27.
- D-N42: `ChildPermissions`. Replaced by approvals.
- D-N37 to D-N44: the opencode ACP child. Parked.
- S-N1 to S-N12: Subscribe (arm before read, watermark, back-pressure). Live in angzarr.

**Features (id: what it pins: where):**
- 115: `run --session` resumes as the next incarnation: run, j001200.
- 114: a stop reaches the engine first, exit 128+n: run, j001000.
- 112: HOME is the session home: run, root.
- 133-139, 145, 169: permissions verbatim per engine, no posture, own settings file: run, agent, engine, permissions.md.
- 40-44, 57, 66-68, 72: the agent's engine block, env merge: agent, engine.
- 53, 69, 79, 8, 15, 78a/b: child credentials and owned names: run.
- 73, 73a-d, 73g: all refusals at once, 48/49: run, startup_boundaries.
- 85: an incarnation's end is the session's end: run.
- 89, 106: `output.dir`: run, init.
- 94b, 98, 104: one destroyer, `--even-if-live`, files go with a warning: session_remove.
- 117, 127: init seeds ctxloom-default, the built-in bundle: init, bundle.
- 149, 152, 153: exit codes: run, doctor, j001300.
- S42/S55: harps are permanent.
- S19/S46: `message_send`, deliveries, tool names: coordination, mcp_tools.
- OD-38: `--no-context`. OD-40: AIP JSON. OD-45: no holds. OD-48: tools only, containers pending.
- OD-52, OD-54, OD-59, OD-62/63: catch-up, drain, adoption, stop.
- D14c: a plain stop kills a stalled daemon. UX ruling 6: `daemon stop [DURATION]`.
- ONE WRITER (2026-11-25). P3, P4, P5 (the launch spec, watches, leases).
- 2026-11-18: the library is git-free. 2026-11-23: no projector for top.
- 2026-11-24: bell and statusline. 2026-11-27: env templates, seal key, trust holds env.
- 2026-11-30: top scope is every project. 2026-12-02: only ENDED hidden; allow-always stored by claude.
- 2026-12-05: the terminal engine outlives the daemon. 2026-12-06: default credential `subscription`.
- T21: settings regenerated at each launch. T29/T30: an edit writes the `.md` only.
- s4-Q14: holds.

##### 6. Coverage ledger

- **Read in full:** `README.md` (180), `docs/cli-output.md` (96), `docs/config/project-data.md` (32), `docs/reviews/2026-11-06-vocabulary.md` (155), Appendix B, and the fable review's sections 2-5.
- **Prose, comments, Rule and Scenario titles read; step bodies and tables not:**
  - cli: run, session, session_children, session_approvals, session_remove, session_worktrees, session_restart, session_hooks, post_tool_hooks, daemon, daemon_stop, leases, watches, coordination_contract, launch_spec, top (about the first 46 KB of 82 KB of prose), agent (about 48 of 60 KB), engine, engine_env, mcp_serve, mcp_tools, container, root, util, startup_boundaries, plus `fault_tolerance.feature`.
  - journeys: j001000, j001200, j001300, j002100, j002200, j002300, j002400, j002700, j002900.
- **Description and titles only:** atomic_writes, library_changes, trust, config, doctor, doctor_check, clean, bare_nouns, version, completion, editing, context_status, read_extras, bundle, profile, init, manage, materialize, mcp, companion.
- **First 14 lines and titles only:** deps (4 files), search, remote, command, fragment, skill, content_distill, fragment_draft_premise, the other eleven journeys, all probes.
- **Docs skimmed (headings, first lines, targeted sections):** companions, companion-loadout, relocated-homes (Known gaps read), permissions (lines 107-160 read), the three plans other than `ctxloom-features.md` (whose Stance, Where it stands and What remains were read), the three other reviews.
- **Decisions doc:** all 72 entries (N1-N8, D-N9 to D-N51, S-N1 to S-N13) by heading and the first 330 characters of each Decision; Alternatives and Why not read.
- **Test code:** structure only (module tree, World types, helper signatures, five poll bodies). No step body was read, so S25-9's delete estimate and S25-10 are structural inferences.
- **Not consulted:** `concurrency-limits-inventory`, the reprise JSON (I used the fable review's section 4 triage of it), `docs/architecture.md`, `docs/clients.md`.
