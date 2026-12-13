# Straw-man redesign: overnight run, 2026-12-11

The tracker for this work. GOAL (owner): the redesign WORKING by the morning of 2026-12-12. Owner ruling: keep this doc updated unless and until taskloom is usable.

- Branch: `straw-man`. Worktree: ~/workspace/worktrees/ctxloom--straw-man.
- Base: origin/main 495e59a932bf.
- Scope (owner grant, 2026-12-11): the redesign branch only. Here, the rulings in RULINGS.md ARE the architecture, so implementing them is not a new decision. Anything the rulings do not cover (a new dependency, a contract they leave open) is a STOP, written up under Decisions.
- Push: only the `straw-man` branch, gated, in the same command as its gate. Never main.
- Data: existing data is wiped at go-live, so no upcasters for shapes the redesign replaces (owner).
- angzarr changes go to angzarr's own agent (uneatable-scrubbed-paver): one shared, consolidated position mechanism for every event reader (owner).
- Engines: claude-code only tonight; opencode and ACP tomorrow (owner).
- Agents: ctxloom children first; Claude subagents only where a child can't do the job (owner).

## Baseline
Green on 495e59a93 (worktree at a5c48a2d9, plan docs only): build rc=0 165 s, lint rc=0 287 s, test rc=0 899 s (gate-logs/straw-man/baseline-*.log).

## Slices
SLICES.md by the planner child unrevised-baffling-savor (a5c48a2d9, ac2b43565). Waves W0..W10.

## Rulings during the run (owner, 2026-12-11 late)
- Q1 loadout: recorded ON THE RUN; the session keeps the choice (agent, profiles), the run the resolution.
- Q2 distill write: the RUNNER CLIENT writes the distilled file, next to the checkout.
- Q4 internal session names: derived, under the parent/target; no project-wide claim.
- Q7 approval names: keep harp names on run asks (name -> (run, request id)).

## Owner guidance (late)
- Get as much done as possible tonight; token use is secondary.
- Speculative answers are tolerable if they contradict no ruling and are defensible by existing tooling and CQRS-space patterns. Implementers now decide open contracts and list them under 'Speculative decisions'.

## Coordinator decisions (inside the rulings; reversible)
- Q3: K4's committed marker settles K1 ('same repo' = same committed marker).
- Q5: keep `ctxloom mcp serve` over stdio and hooks to the daemon tonight; network MCP would need a new rmcp feature (a dependency stop).
- Q6: an unbound child's fresh start counts against the existing REHOST_BUDGET.
- Face: each domain keeps its own enum (sessions.v1.Face, runs.v1.Face, both TERMINAL/DRIVEN); policies map between them. No cross-domain shared enum.
- W8a-1: a close with no matching open is recorded as a tombstone (closed-key set, snapshotted), so a late open adds no viewer. Accepted as the conventional reading of 'ignored'. Closed keys grow by one per run per tree, bounded by snapshots.
- W-us: the settings fact is keyed with the stream head (expected-version idempotency), fixing shaky-refund.
- Runner protocol: the new fields (Hello.resume_after, Feed.sequence) are additive on ctxloom.runner.v1, with no revision bump. Nothing deployed speaks v1 and data is wiped (W1-4 option b).

## Decisions waiting on the owner

## What went wrong

## Slice status
| Slice | Status |
|---|---|
| W0-1 scaffold | merged 0016b5412 |
| W1-1 session-addresses-messages | merged 8aad93f1c (the coordinator fixed MessageSent literals in daemon-board, pending-messages and session-policies tests) |
| W1-2 run-accepts-early-and-faces | merged 5fe445bc1 |
| W1-4 runner-protocol-resume | merged 726fdc815 (fields additive on v1, no bump) |
| W1 landing gate | running on 4a02dcd6a |
| W1-3 run-feed-projection | dispatched (catchable-reformed-antarctic) |
| W2-1 policy-message-to-turn | dispatched (dorsal-skillful-douche) |
| W2-3 terminal-runner-client | dispatched (sensitive-anemic-wise) |
| W2-2 runner-service-on-feed | DONE 49d6ca4d1: feed-serving Attach/Turn, keyed TurnFed, RunFeed position/changed, attach_credential on Run (bootstrap bearer, one mechanism), terminal fact allowlist |
| W3-1 skeleton-wire-in | dispatched to willed-prevalent-exile on 9f64fa131 (all finished slices merged), including W2-2 deferrals and W2-3 items |
| W1 landing | 4a02dcd6a build RED (Feed.sequence missing in ctxloom-compose runner_streams.rs), fixed in de9c5ad31; de9c5ad31 lint RED (Feed test literals), fixed in d561a0201 |
| W1-3, W-us, W8a-1, W2-1 | merged at e794c9628; landing gate w2a running |
| W2-3 terminal-runner-client | PARTIAL b334abd15, NOT merged: its new items are unreachable (dead-code warnings would fail lint) until W3 wires them. It lands with W3-1. Decisions for W3: the client picks the messaging socket path and launches claude with --messaging-socket-path (option a); W3 adds a pub(crate) cited-token helper in runner/engine.rs and re-exports link/up from runner/mod.rs. |
| W4-1 run-ends-addressed | DONE a72aee7cc (follow-up: TestEdge::advance, daemon passes daemon_started) |
| W2-1b session-message-dedupe | DONE c4fd64572: a repeated message_id is ignored (SessionState.sent_messages); RecordTurnRefused/TurnRefused replaces the workaround; the message stays pending |
| W4-2 session-records-run-end | DONE f222c7d50: an unbound orphaned child gets IncarnationOwed{reason fresh} within REHOST_BUDGET; once the budget is spent it ends with notice_parent |
| W4-3 policy-run-end | DONE 31e0977ca: RunEnded → RecordIncarnationEnded policy; kindly-crusader CLOSED (except lapsed runs, which still end via the lapse follow-up because Board::lapsed keys on the missing end); MessagesRequeued re-pends an unbound child's unfinished first task (slashing-vessel); drain and restart record a stop cause on the run. Remaining imperative callers: the lapse follow-up, plus ends for incarnations whose run never existed |
| W4-4 stable-daemon-identity | DONE 29055f5e2: identity in <home>/daemon/tls-identity (0600, atomic), re-minted if corrupt, expired or future-dated, renewed at half-life; cross-owner edit in serve.rs |
| W5-2 names-claim-event | premise false: `Claimed.session` already is the holder's stream root, so no contract change; one pinning test, 635a9072a. W6-1 reads the holder from `Claimed.session`. To merge. |
| W4-1 run-ends-addressed | dispatched early (scraggly-accurate-boil) |
| W8a-1 tree-viewers-domain | dispatched early (exuberant-squiggly-delicacy) |
| W-us user-settings-per-data-dir | dispatched early (undying-askew-reactor); includes fixing shaky-refund |

| W5-3 launch-runner-effect | DONE caab76c67 (merged into 8510a651b) |
| W5-1 session-children-contract | DONE 571fb36db: SessionClosed carries children, open_incarnation, harp and owner; MintChild on the child's stream; AdmitInternalChild |
| W6-1 policy-child-mint | revivable-vehicular-scrambler; design: RecordChildAdmission on the child's stream (approved); output_dir stamped by the gates |
| W6-2 policy-close-cascade | DONE a7be0056e. Follow-up: SessionClosed should carry the closed session's project_id so cross-project (D19) children's closes aren't refused NotOwner |
| W6-3 policy-run-stop | DONE e3b5eeaf9: SessionClosed{open_incarnation} → RequestStop{closed} |
| W7 approvals on the run | W7-1 979dc74f9 (asks keyed by request id inside the run; end facts withdraw waiting asks in the same decision) and W7-2 9cb235264 (AskExpiry alarm policy) DONE; W7-3 continuing with decisions: uid = run root + request id; name claims kept (Q7); settle-once AnswerRunAsk is the rule-6 gate; the options builder moves into runs |
| W8a-2 loadout-by-content-id | unblocked by Q1 (loadout on the run); held until W4-3 and W7 leave the runs crate |
| W6-4 policy-owner-notice | PARTIAL 2c755f341: run-end notice as a policy (keyed notice:<child>:<n>, deduped); message_turn routes DRIVEN. Follow-up held until the runs crate is free: turn-end events carry session/owner/harp (taken as evidence on EnqueueRun); IncarnationEnded.closed_by suppresses the notice on an owner's own close |
| landing w2b (8510a651b) | build ok; lint RED: lint-os, a unix PermissionsExt in W4-4's key_files.test.rs. Fixed via the fs port; re-test pending (/tmp outage) |

| landing w4 (83a03cacc) | merged W4-3, W6-2, W6-3, W6-4; fixed test literals, the cascade harness (runs registered) and the refused-turn test window; gate running |
| W6-4b turn-end notice + closed_by | anemic-unmanned-caviar |

| landing w5 (4c1a4bc90) | merged W3-1 wiring (0d78a1ac7), W6-1 child-mint (17a0adbff); fixed the run-feed literal conflict and a unix-only socket test (lint-os); gate running |
| W6-1 policy-child-mint | DONE 17a0adbff: RecordChildAdmission on the child; claim then mint by policies; an internal child is minted in the admission fact's own decision (angzarr refuses a policy targeting its own trigger stream); MintChild is a quiet no-op without launch+admission. Hand-off for W6-5: register a ChildPlans/ChildOutputs impl |

| W6-4b turn-end notice + closed_by | DONE 70c4d7c11: OwnerTurnNotice keyed notice:<child>:<run>:<turn>; the owner notice is skipped when closed_by == owner. GAP: production EnqueueRun callers pass owner None / harp empty, so no turn notice fires until the wire-in (W6-5 or a follow-up) fills EnqueueRequest from the session |
| landing w6 (e73904f09) | + W6-4b; fixed W3-1 seam lints (temp dir, Fs::exists), serve::start too_many_lines, a duplicate literal; gate running |
| W8c-1 project-k4 + removal + marker + remint | committed through 2c35aceb8; merging the straw-man tip |

| W7 approvals on the run | DONE 88c9007f1 (W7-3 69409a63e): ask uid = <run uuid>:<request id>; the approvals aggregate and its expiry are deleted (name claims and option types stay); options builders in runs; approval_expiry registered in core_link as an alarm consumer (daemon arms alarms, 2026-11-16); AnswerRunAsk's network refusal is now the run gate's allowlist. Scenarios unconfirmed: left to the integrated gate |
| landing w7 (660f23145) | + W7, hand_off too_many_lines fix. EXPECTED RED on daemon-application (94: W6-1's mint policy vs. the loop's imperative launch double-mint) until W6-5 lands |

| W8c-1 project-k4 | DONE 8d66c4668: projects crate split (codes projects-*), root UUIDv5(projects/{harp}), committed .ctxloom/project, removal on the session aggregate (purge last and unrecorded; the tombstone records it), `ctxloom project remint`. Legacy markers still read via taskloom's registry |
| W8a-3 library-announces | squishy-woozy-powwow |
| W8a-2 loadout-by-content-id (Q1: on the run) | ADDITIVE d5cf09746: run RecordLoadout{epoch} keyed loadout:<run>:<epoch>; sessions RecordContentChanged with the run loadout as evidence → ContentOwed; pure owed_by_content. The old TreePosition path stays until W8b switches callers. Now continuing as W8b on the same branch (anemic-unmanned-caviar) |
| W9-1..4 titler/distill as runs (Q2 runner client writes; Q4 derived names) | unlucky-oblivious-atom |

## Decisions waiting on the Captain (from tonight)
**Status 2026-12-12 afternoon: all of the items below are answered or moot. Do not re-ask them.**
- #0: no decision was needed.
- #1: R-sandbox-marker, done in 31e054c63.
- #2 and #8: R-purge-plain, which is NOT YET BUILT (plain-destroy-check does not name RemoveSession); it goes to the next free agent.
- #3: the taskloom K4 adoption, done.
- #4: R-runner-io.
- #5: R-clear-loadout.
- #6: R-hosted and D-hosted.
- #7: R-routing.
- #9: R-polling-pass, queued.

OPEN now: none. The afternoon rulings are in RULINGS.md.

0. **Client-boundary: contract → projects.** W8c-1 split ProjectRejection into the new projects crate, and the shrink-only transitive ledger (D20) refuses the new edge. Coordinator call: cut the edge rather than weaken the check (squishy-woozy-powwow is on it). No decision needed unless the cut proves large.
1. **Sandbox can rewrite the project marker.** W8c-1 made `.ctxloom/project` an ordinary committed file, per K4. It used to be a read-only private-state mount in the container sandbox, so a sandboxed child can now rewrite it and change the project's identity. Recommendation: mount that one file read-only in the sandbox. It is a small change, and the marker should change only through `ctxloom project remint`.
2. **"Behind purge" in the session domain.** Session removal's decide and fold in sessions are ungated. The generated command enum names `RemoveSession` regardless of features, so gating needs angzarr-build support. The destructive purge stays gated in sessions-application and daemon-api. Recommendation: accept for now, and ask angzarr for feature-gated commands in the generator.
4. **Q2's runner-client distill write needs more trust for the runner.** You ruled that the runner client writes the distilled file. Today a runner can only send session commands and its own run's facts. Writing the file the recorded way means it would also send library-tree commands and facts (ReplaceFile, StepApplied) for its run's tree. It also needs a new runner feed message (a protocol revision) and a runner-side port of the write path (several thousand lines). Tonight's interim: the daemon-side effect that hosts the distill run writes the file, keyed distill:<run>, with the policy's ReplaceFile as the only intent. The board-driven path is retired. Recommendation: accept the widened runner authority, limited to its own run's tree, and build it as a follow-up slice. Alternative: amend Q2 to say the host side writes, which keeps runners at today's authority.
5. **Clear/compaction don't re-record the run's loadout (W8b).** The SessionStart hook assembles the fresh context on the client side, and no daemon API receives it. So the run's loadout is re-recorded only at a redelivery. After a clear, the run keeps the older content ids, so a change can be delivered once more than needed but is never missed. Recommendation: accept this for now. Fixing it means a daemon API call that the hook makes after SessionStart, as a follow-up.
6. **Where a runner-hosted child's post-spawn duties live (launch-runner effect, W6-5 deviation 1).** W5-3's `LaunchRunner` effect can spawn a claude-code child's runner from recorded state. The duties after the spawn, though, sit in daemon-application's in-memory hosted-child table (`Daemon.hosted`, 25 uses): the session lock for the child's life, lease renewal each round, checkout cleanup at close, the control that stop/close/drain/handover go through, and held messages. Moving launch to the effect without moving those breaks drain, close cleanup, lease renewal and lock release for claude-code children. Estimate: 1,500 to 2,500 changed lines across daemon-application, ctxloom-daemon and ctxloom-compose, plus most of hosted.test.rs (about 6k lines, 267 tests). Tonight the loop still spawns claude-code runners. Recommendation: make each duty a recorded responsibility: the lease is the run's (W4-1 already fences it); the lock and checkout belong to the runner client (ruling: containers and placement belong to the runner client); drain is a command to the run. Then retire the table. This is a design session before any slice.
7. **Events that carry addressing evidence (conformance review, MEDIUM 3).** The architecture rule says an event carries the change and not state the fold already holds. Tonight, to keep policies stateless, several events copy addressing state:
   - turn-end events carry session, owner, harp and engine;
   - LoadoutRecorded carries the session;
   - RunEnded carries viewed_trees;
   - IncarnationEnded carries harp, owner, closed_by and engine;
   - SessionClosed carries project_id and children;
   - MessageSent carries run, face and engine;
   - Announced carries each viewer's loadout evidence.
   The alternative is two hops: the policy commands the child's session, and a second policy turns that session's event into the owner's message. That costs more streams and more policies. Recommendation: rule that **addressing evidence a stateless policy needs may ride on the triggering event**, limited to identifiers and routing, never content. The review is checked against that rule.
8. **Purge gating in the plain build (review MEDIUM 5, which sharpens #2).** The plain build's user allowlist is derived from the session aggregate's whole list, so a plain-build client can record a removal intent, including a PurgeStreams step that no default-build code will ever resume. Recommendation: gate RemoveSession/RecordRemovalStepDone out of the plain allowlist, and add that to plain-destroy-check. That is small; do it unless you prefer the ruling "decision-only code is fine".
Noted, no action tonight: MintChild is a quiet no-op without an admission, so under independent (NATS) consumption a mint could be lost (make it refuse retryably when consumers split). The tree-viewers `closed` set and the session-index `Owing` grow without bound.
9. **Gate timing under load (report: .plan/gate-logs/straw-man/headroom-report.md).** At load 17–39, cli::daemon used 93% of its slow-timeout limit and cli::run 82%. The gherkin suite has about 195 polling steps (50 ms, with a 30 s DAEMON_WAIT), plus fixed-sleep negative waits. Nothing was changed; cli::leases is being made deterministic tonight. Recommendation: plan a pass that replaces polling waits with forced events (round markers, a test clock) feature by feature, starting with cli::daemon and cli::run.
3. **Legacy project markers.** taskloom's ProjectRegistry still reads `.project-id` and `.ctxloom/project-id`. Dropping them needs a taskloom option.

| W6-5 children-wire-in | MERGED 28c073f2c into b90553f96: MessageSent/IncarnationEnded carry engine; policies and plan stand down per engine (claude-code = runner-hosted); ChildOutputRoots; EnqueueRequest owner+harp filled at Daemon::start (turn-end notices now fire); close_cascade uses SessionClosed.project_id (fixed a cross-project NotOwner). DEVIATIONS: LaunchRunner (W5-3 effect) unwired, so the loop's Start spawns the runner; Deliver/Feed not yet filtered for runner-hosted children (double queue, refused by the run) |
| integrated gate w9c (4e47ebdb2) | build ok, lint ok, test 108 failed: daemon-application (fixed by W6-5) + 13 in the ctxloom binary crate → dispatched as green-the-binary (revivable-vehicular-scrambler) |

| W8b views + announce + loadout switch | MERGED 5193553e9: view_open_close, viewers_fanout, tree_announce; TreePosition/owed_key/redelivery_key/sessions loadout deleted; LoadoutSource port (snapshot before plan); seed writes through policies; all proto build.rs rerun on proto/ctxloom. Scenarios library_changes, context_status, post_tool_hooks green |
| W9 follow-up | 6733a2b02: distill write in the hosting effect (INTERIM per Q2), the policy ReplaceFile dropped (PlanStale retry), restart sweep distills_owed at start; titler retirement HELD. Merging the tip (conflicts in serve/hosted_oneshots) |

| W9 follow-up | MERGED 2950df092 → d77afc956 (start future boxed: it outgrows a default thread stack) |
| integrated gate w10 (4f1190b0a) | build ok, lint ok, 15 red in the ctxloom bin → green-the-binary (revivable: catalog, store-close, project_resolver, tui_adopt, cli::daemon, j002700) + green-the-scenarios (anemic: cli::run, session_approvals, j000100, j002200, j002300, j002900) |
| capture-on-run | 960abcfea DONE in shape; sent back to drop the incarnation search, sort the CLI transcript by time, and merge the tip (squishy) |
| launch-runner-effect (W6-5 deviation 1) | unlucky-oblivious-atom: extract Gather; the effect launches the claude-code runner; the loop's Start stands down |

| store-migrations + ChildLaunched retired | MERGED 39a6d9103, bf3dcd204 (unlucky) |
| green-the-scenarios (anemic) | MERGED 029bee464: Arc cycle via the distill write held the store at exit; loadout source released before store close; session_approvals refusals are the run's; j002200; failed runner launch recorded |
| integrated gate w12 (029bee464) | build ok, lint ok, test: 8 red (catalog, j002700, project_resolver, tui_adopt stop-now, workspace families, library-application init, atomic_writes/daemon timeouts) |
| capture-on-run | MERGED ce9883ca4 → 31457c3db: 21 capture facts on the run; CTXLOOM_INCARNATION; time-ordered index transcript; context epoch derived read-side |
| landing w13 (337fbab90) | + library-application init test (K4 marker committed); gate running |

| green-the-binary (revivable) | MERGED dbfd7c2a4: projects family in FAMILIES (product); tests updated to retired behaviour (projects-identity-changed; stop ends `stopped`; a start keeps its certificate (W4-4); run-ask codes); racing tests forced (daemon stop waits for no live runs, with the forcing unit test a_child_whose_engine_exited_is_hosted_until_its_end_is_recorded; the other-version client's skipped stop forced in affd2e9fd; the reap after kill); hook tests name CTXLOOM_RUN/INCARNATION; the redelivery step reads from the run. Machine load avg 25-45 all night |
| wake-stand-down (squishy) | MERGED b429f25f2: a runner-hosted primary is wakeable without a watch; mcp serve's terminal wake no longer asks claude; the CTXLOOM_RUN_CLIENT filter kept for opencode |
| landing w14 (7acb67b94) | gate running |
| feed-only-delivery (unlucky) | steps 1-2 committed (ed41e966f); building the session's `unhanded` list + PendingHanded, then serving driven runs from the feed |
| conformance-fixes (anemic) | ABA redelivery, record-before-tell, distill write logging, small cleanups |

## Log
- angzarr origin/main is at 01bf5e8 (the positions work plus breaking API changes the owner approved), not yet adopted by ctxloom:
  - The socket dir is passed by the host, through run, run_with_languages, run_with, Host::launcher, Host::start and probe. DEFAULT_SOCKET_DIR is gone; the helper runtime_socket_dir replaces it.
  - AppBuilder::start now returns Result<App, Misconfigured>, and bus_refused() is gone.
  - angzarr-build's Protoc{includes, scratch} replaces &Includes.
  - Contention is logged at WARN, HandleSync records the projector's mark, and clashing reader names are refused.
  - Bumping ctxloom to it also aligns ctxloom with taskloom main's angzarr. It is a slice of its own, after straw-man settles.
- S1, the VCS port, is MERGED at fcc2d213f (anemic). It commits only where the tree is its own repo root, so project `.ctxloom/` trees get no commit. Its commits pass --no-verify and gpgsign=false; raised with the Captain, relevant from S6.
- S4, ids only, is dispatched (unsocial). The atomic_writes regressions from path-pending (an abandoned or failed write leaves its intent pending) are with anemic.
- Load: steve is set to 12 jobs with a load cap of 16; agents run with NEXTEST_TEST_THREADS=4, the gate with 8. The Captain says watch it occasionally and lower it further with stevie if needed.
- Runner-I/O slices started ("keep driving"; independent of in-flight work):
  - S1, the VCS port (anemic);
  - S3, the one-open-run rule (revivable);
  - S22, locations on the run (squishy).
  - Held: S8 and S9 (site/station shape provisional), and S2 (after feed-only-delivery, which touches runs.proto).
- **GREEN and PUSHED: straw-man fb02956c0** (gate w18, load about 8). Build, lint and test (workspace) are all ok, and origin/straw-man = fb02956c0.
- WHAT I GOT WRONG (coordinator, 2026-12-12 ~08:35-08:45): my taskloom marker probe set a scratch HOME, but the session environment has TASKLOOM_HOME and CTXLOOM_DATA_DIR pointing at the real ~/.ctxloom. So the probe wrote to the real store:
  - it added a junk task "probe real" (avid-lurch) to taskloom's real project; now archived, with a note;
  - it created 8 junk project directories under ~/.ctxloom/projects: crazed-unenvied-flip, paternal-angelic-liver, scarce-untouched-scuba, viewable-authentic-pointing, canon, legacy-a, legacy-b, marital-exceeding-sanctity. These are left in place for the Captain to decide on.
  The installed taskloom still reads taskloom's store. The probe now re-runs under `env -i` with a guard.
- taskloom K4 backport 9aec7f7 (on d762d42, angzarr 82f01b8): all five isolated probe cases pass. The pin bump goes to squishy after cli::leases.
- taskloom K4 marker change (cuddly-semantic-stoic): taskloom 57a3d53 reads and writes only `.ctxloom/project` and never reads the legacy markers. The Captain authorised pushing the branch `ctxloom/cuddly-semantic-stoic/developer`, and it is pushed. The Captain ran taskloom in its repo and reports it works. The ctxloom pin bump is with squishy-woozy-powwow, on branch straw-man--taskloom-k4.
- Captain on home writes: a small predefined, carefully controlled set of home paths that a run may write without an ask (D-home-footprint amended); the design agent proposes the entries for a ruling each.
- Captain ruled 2026-12-12 on #1 (sandbox marker read-only), #5 (runner-I/O redesign first), at-most-once (loss accepted) and gate load (re-run quiet, then push). Open: #3 legacy markers (needs a taskloom option), #9 the polling-wait pass (not chosen; the timing debt stays).
- Captain ruled 2026-12-12 on #4, #6, #7 and #8 (see RULINGS.md, 'Rulings of 2026-12-12'). #4 is amended to R-runner-io, under which runners are the file-I/O ports; it is a design session together with #6.
- Gate w15 (02832ab93): build and lint ok; 7 red at load average 56. cli::init fails because the host's podman daemon did not answer, an environment issue. cli::run, session_approvals and cli::daemon hit nextest TIMEOUT. leases, j002300 and j002700 are known and owned.
- Coordinator decisions (anemic, conformance fixes):
  - (1) The daemon feed records before it sends (rule 6 at-most-once). A message the engine refused, or held and then exited with, is reported as the run's `unfinished` and re-queued to the next run as a new delivery. A killed daemon loses such messages; that is accepted as at-most-once.
  - (2) cli::leases uses a test-support-only clock skew file (<home>/test-clock-skew) read by ProcessClock; the release build ignores it.
- Coordinator decision (feed-only delivery): given-back and parked messages are handed by the SESSION. When its next run is known and no restart is owed, it emits PendingHanded{run, ids}, keyed, and a policy queues the turns. No effect reads the pending list. This also covers a message sent while no run is open. Interrupts ride on the turn (no separate order).
- W9 follow-up decided: the DISTILL RUN'S RUNNER CLIENT (not the asking CLI) writes the file on its own DistillAnswered and records DistillWritten keyed distill:<run> with refusal variants; the CLI keeps reporting via WatchRun; the old board-driven write, distill-run, OneShotHanded and titler retry fields are deleted in the same change. content_distill scenarios passed on the old path (1003.8 s).
- W8b decided: (a) the run's Loadout carries agent+profiles (whole loadout on the run, ruling Q1); session-index folds runs' LoadoutRecorded; a clear or compaction re-records at the SessionStart hook with epoch = session context_epoch.
- angzarr positions-overnight bb3c75e (LOCAL, unpushed; owner pushes): inline projectors record per-(projector, stream) marks and catch up on resume and on each commit; delivery at least once; projector names are position keys (must be unique across inline/CatchUp/bus). No public API change. First start replays full history into inline projectors (covered by the go-live wipe). Owner decisions pending in angzarr: name-clash detection, handle_sync marks (P5), and upcast failure blocking catch-up. straw-man not yet built against it.
- /tmp outage resolved ~01:00: the backup was moved to ~/workspace/backups/taskloom-crossing-20261211-scratchpad-187cbbfa/ by uneatable-scrubbed-paver.
- 2026-12-12 ~00:30: /tmp (tmpfs) ran out of inodes: 1M files in the taskloom store-crossing session's (obsessive-nervous-gatherer) scratchpad tl-backup. uneatable-scrubbed-paver is MOVING it (rsync --remove-source-files) to ~/workspace/backups/taskloom-crossing-20261211-scratchpad-187cbbfa/. Agents stalled until then.
- Review page republished as version 1797050669-0cb5, with the late rulings.
- Taskloom install fix merged to LOCAL main as 43832593c. `just install` refuses inside a session, so the owner must run `! just install` to prove the acceptance check.

- angzarr (uneatable-scrubbed-paver), branch positions-overnight off 2c1f8d9: P1 one helper for position-mark writes, P2 doc fixes, P3 two-process SQLite tests; none change the consumer API. P4 (inline projectors fed from the bus with durable positions) is a public change, only if P1-P3 land.

## Environment
- worktree ctxloom--straw-man (mine)
- worktree ctxloom--taskloom-install-keep-newer (mine; merged to local main; to reap)
- 2026-12-12: S1 review (unrevised, .plan/gate-logs/straw-man/review-s1.md) found blocking issues, to be fixed forward. F1: owned() is too loose; a repo the human made would get commits. F2: a git failure fails the write. Both go to anemic after atomic_writes, on branch straw-man--s1-fix. F5 (lock and owner-check open/advance/integrate) goes to S5. F3 (a per-path lock held across the commit) is held for S23. F4 is recorded in runner-io §4: --no-verify, gpgsign=false and an empty hooksPath, in ctxloom-owned (marked) repos only. That is a coordinator decision the Captain may overrule.
- 2026-12-12: the atomic_writes fix (anemic, 589ab11d7, branch straw-man--library-tree-concurrency-2) is not merged yet: it conflicts with S1 in library_writes.test, write_harness.test and observe.rs, and anemic is resolving on its branch.
  - Shape: an intent recorded at or before this daemon began belongs to a gone daemon. A writer that meets it records the additive fact RecordIntentAbandoned, which the aggregate answers with the existing IntentSuperseded event, so there is no new event and no upcaster. The writer then resends its own intent. The killed request's own retry still resumes.
  - Accepted cost 1: the clock reads whole seconds and the comparison is `<=`, so a live write recorded in a daemon's first second can be superseded by a concurrent same-path request in that same second. Revisit if the Clock port gains sub-second precision.
  - Accepted cost 2 (carry into S10/S13): a station that stages under intents recorded before a daemon restart would lose its staging to the daemon's first-sight sweep and be judged abandoned. A station-owned liveness (site lease) must take over that judgement when stations write.
- 2026-12-12 OBSERVED on the installed daemon (main ddeb8ce, not straw-man): session_show for this session lists three child reports still `pending`, two of them already read. anemic's atomic_writes report (01a26b5d) was never put in front of me by the hook, only its "finished its turn" notice; I found the report in session_show. Not yet matched to a task; area:delivery has neighbours (difficult-supernova, unmoving-subtype). Raised with the Captain.
- 2026-12-12 COORDINATOR DECISION (S3, the one-open-run rule; the Captain may overrule): liveness comes from the record only, in three states.
  - LIVE: an open run.
  - ENDED: an end on the record, either on a run or on the session's own stream.
  - UNPROVEN (STATE_UNKNOWN): the session is on the board, but the record shows neither an open run nor an end.
  - Destructive verbs (remove, sweep, scratch-worktree removal) still refuse UNPROVEN, with the named escape. This keeps the old "lock cannot prove it" refusal without the OS lock. A hand-started session has no run until S20 gives it a hooks run, so treating "no run" as ENDED would let remove destroy a live session.
  - The seven lock-model tests are re-seeded on run state; none of their intent is deleted.
- 2026-12-12 COORDINATOR DECISIONS (S22, locations on the run; the Captain may overrule):
  - RunLocation's `cwd` is renamed `project_dir`: the project's directory on the run's site.
  - The worktree checkout stays on RecordRunnerStarted.workspace, and last_location folds it as `workspace_dir`. The design's "cwd" is workspace_dir if set, else project_dir.
  - No path rides the launch (ids only): the launch shapes, ChildAdmissionRecorded and SessionState drop project_dir and output_dir too.
  - The enqueue site resolves the project dir via ProjectDirs::dir_of(project_id) and computes output_dir as the gates do now.
  - The transcript path becomes a new additive run fact, RecordTranscriptLocated{native_id, path} → TranscriptLocated, keyed by run and native_id. EngineSessionBound drops transcript_path.
  - Upcasters cover the three design events, plus ChildAdmissionRecorded and any snapshot shape, and must keep an old session's location readable.
- 2026-12-12: S3 reports cli::atomic_writes red at its base 9f8b7ffde. That is the known red that anemic's 589ab11d7 fixes; it is not an S3 regression.
- 2026-12-12 S3 review (unrevised, review-s3.md): merge with follow-ups. COORDINATOR REFINEMENT of the S3 liveness decision: ENDED means a CONFIRMED end, one the holder or engine reported or a stop that was honoured. An end by lapse, RunnerLoss or LaunchOrphaned reads UNPROVEN, and destructive verbs refuse it with the named escape.
  - Why: a laptop that sleeps past the TTL is recorded as lapsed while its TUI still runs, and before S3 the held OS lock blocked remove in that case.
  - Accepted cost: after a crash, leftovers need the explicit escape instead of being swept.
  - Folded into S3: F2 (open_incarnation 0 means none open, refused), F3 (evidence on every opener), the F4 arm test, F5 (an owed incarnation with no run reads UNPROVEN), F6 if small, and nits F7–F9.
  - DEFERRED, to put to the Captain: the in-life orphan bound (F4/F5). A stand-down that leaves the run to an opener that died, or an owed incarnation with no run, wedges the session until the next daemon start. A bound needs a timing design.
  - Possible root of F1, being checked: the lapse watch may measure wall-clock time across a suspend.
- 2026-12-12 afternoon: Captain rulings recorded in RULINGS.md (D-locations-session replaces L2; D-station settled; R-liveness; R-stuck-runs into S16, task unvisited-affection; R-commits; R-angzarr-bump after the wave; R-polling-pass queued; R-lost-report, task thumping-carol).
  - S22's destructive half is CANCELLED, and S22 finishes additive only (squishy).
  - Feed-only delivery (unlucky) is DONE at 0823ebf9f plus the give-back route at 63fa6c686. Next for unlucky, in order: retarget the 5 loop-path tests and delete the dead push path; then turn numbers >= 1 (QueueTurn refuses NoRun); then the lost-report scenario; then retiring pending-messages' give-back as its own slice.
  - Review of the atomic_writes fix (review-atomic-writes.md): merge, with follow-ups F1–F3 and F5 queued to anemic after the S1 fix. "Abandoned" will be judged by the writer's generation, not by time.
- 2026-12-12: MERGED into straw-man: S1 fix-forward 8cac968c1 (anemic; it carries the atomic_writes fix 589ab11d7 through 4b3d6bae2), giving d56aeb529; then S3 final 220fe39d2 (revivable), giving eb3d697ad. Landing gate w20 is running on eb3d697ad and pushes if green.
  - The S1 fix: owned() requires the git-config mark `ctxloom.owned=true`, which only `GitLibraryVcs::own` writes, and nothing calls `own` until S6. A VCS failure records the step with an empty commit and logs it. Commits use an empty hooksPath under the tree's state/.
  - S3 final: Board::run_open reports LIVE, ENDED or UNPROVEN from the record. A new seed flag, `--idle-ago`, supports the tests. The seven tests are re-seeded. A just-launched child between its mint and its enqueue lists as unknown (conservative).
  - Lost reports (thumping-carol) happened twice more: the S3 FINAL and the S1-fix FINAL sat pending and only the turn-end notices arrived. Note added to the task.
  - revivable is on S8a: the station aggregate's domain, proto and station-index, with no gate or watch, from eb3d697ad. The reviewer is on the S1 fix, then S3 final.
- 2026-12-12 INCIDENT: the reviewer (unrevised) ran `git checkout --detach 8cac968c1` in the integration worktree while gate w20 was building there, so the gate was testing the wrong tree. I stopped w20 at lint. Nothing was pushed; origin stays at fb02956c0. I put the worktree back on straw-man, re-applied my stray plan commit by hand, and re-gate as w21.
  - Rule for every agent: never check out, build or test in ~/workspace/worktrees/ctxloom--straw-man. Read with `git show <rev>:path` or `git grep <rev>` only.
  - unsocial also ran a baseline there earlier. It has been told the same.
- PROGRESS: S4 review (review-s4.md): merge with follow-ups. F1 (the upcaster was a no-op on raw bytes), F4 and F5 are fixed by unsocial before the merge. F3 goes onto S6's row.
- PROGRESS: review of feed-only delivery (review-feed-only.md): BLOCK on F1 and F2.
  - WHAT I GOT WRONG: I approved unlucky's "requeue unfinished on every end" as consistent with R-at-most-once. It is not: it re-sends messages that were already FED, steers and fed-but-unstarted turns, to the re-hosted conversation. Corrected: fed ids are never owed again, and a re-send is a new delivery under a new key.
  - F2: the clear moves onto the run feed as a sequenced item. It used to travel on the push path, unordered with the messages held behind it, and could wedge forever for runner-hosted children.
  - F5: the run snapshot gets a clearing migration.
  - Follow-ups queued to unlucky: F3 refusal loop (original position, gated retell, after N refusals a new delivery), F4 handed-back messages keep delivery and requester, F7, F8.
- WHAT I GOT WRONG: I sent S22's HOLD and the location ruling as `wake`, which waits until the child's turn ends. squishy kept working and committed the overruled field drops (628e92530, 5d0a39920, bd0289a59). Sent a `steer` to revert them with git revert. Lesson: a course correction to a BUSY child goes as `steer`, not `wake`.
- Gate w21 (b1cdcec69: atomic_writes + S1 fix + S3): build ok (116 s), lint ok (282 s), test RED at load 26–28: 4 FAIL and 3 TIMEOUT, all deck_* plus j002900. One cause, from S3: the gherkin "her assistant" helper holds the OS session lock and waits for STATE_LIVE, which since S3 comes only from the run record. Sent to revivable as item 0 of s3-fix. Nothing pushed; origin stays at fb02956c0.
- 2026-12-12: S22 FINAL fbc771a27 (squishy), additive only, per D-locations-session.
  - The overruled drops are undone with git revert.
  - RunLocation{project_dir, output_dir} comes from the session at every enqueue. last_location folds workspace_dir and falls back field by field to the mint.
  - Its merge into straw-man hit a PROTO FIELD-NUMBER COLLISION: S3's EnqueueRun.open_incarnation = 22 against S22's EnqueueRun.location = 22. I aborted; squishy merges straw-man and renumbers S22, with no upcaster because neither number is in any real store. willed was warned to check S2's runs.proto numbers.
  - Lesson for parallel slices on one proto: the second to land takes the next free number. Check before reporting.
  - Corrected aggregate-measure.md §1.3: ProjectDirs::dir_of is not a checkout resolver.
  - The polling pass moves to squishy, after the S22 merge. unsocial keeps the S4 fixes and purge-plain.

## 2026-12-12 evening: w22

- **Merged into straw-man for w22, at 47009a03e:** the S3 fix-forward (00d4fa300), S22 (403aa3ed4), writer-generation-2 (60ce4ba28), purge-plain (a75f604ec) and S8a (b629ce8e7).
  - The S3 and S22 merge conflicted in daemon.rs, hosted.rs and one_shot.rs. I resolved it by hand: S3's stated `open_incarnation` plus S22's `location`. Comments now cite D-locations-session.
  - S4's fixes (e84c499cb) conflicted with straw-man in two test files, so they ride in through S5 (sensitive merged them at 8ead96e5f).
- **w22 RED:** build 42 s, lint 242 s, test 647 s; 9695 tests run, 3 failed. Nothing pushed.
  - cli::launch_spec "A hosted child's enqueue records its plan": a RunEnqueued with no spec. Assigned to unsocial.
  - journeys::j002700_user_daemon: after a kill and an idle restart, the session is not listed as live. S3 liveness is suspected. Assigned to anemic.
  - workspace accepted_families: S8a's station proto is missing from daemon-api-contract's family table. Assigned to anemic.
- **Reviews in** (unrevised): writer-generation (G1–G4), S8a (K1–K4), S3 fix (P1–P3), S5 (T1–T4) and S2 (F1–F4). All say merge with follow-ups, and each follow-up is routed to its author.
- **Captain's rulings:** R-s2-footprint (the design's shape) and R-loop-path (task angelic-theater). R-purge-gate is recorded.
- **Next gate, w23:** the w22 fixes, feed-only (9cadd4038 or later), purge-plain-2 (194a42291), S23-vcs, then S5 once sensitive's binary run is green.

## 2026-12-12 night: w23 GREEN, pushed 1b4bb1462

- w23 carried:
  - the w22 fixes (unsocial 11df328ea: launch_spec's step read the owner's seeded run; anemic fc3ee8723: station family accepted but never offered; j002700's step asserts the record; P1 run_open_of);
  - purge-plain-2 (194a42291);
  - S23-vcs with V1–V4 (1a25c83f7: verified-blob commit).
- Result: 9704 tests run, 9704 passed, 4 skipped.
- Captain's rulings this evening:
  - R-interactive-runs;
  - R-loadout-separate;
  - R-hooks-only-context, then R-hand-started-paused, which pauses the whole hand-started line;
  - R-s2-footprint;
  - R-loop-path (task angelic-theater).
- Next, w24: S8b (e9efee46e), S3 liveness-2 (b889f353d; M1: keep both run_open_of arms), polling pass (57f71f620), S2 rework (2c91b6b8f; daemon.rs merge per willed: S22's enqueue_child plus `footprint: Box::default()`).
- Then w25:
  - S5, via anemic's merge with S23 plus the X1 mode bit;
  - feed-only, blocked on R1 (attempt-keyed fed records) and the held-steer re-send;
  - the hand-started no-op.
- For the Captain, when back:
  - S2's home-write narrowing has no sender (a CLI surface, dormant, or delete);
  - S6 gap 1: MCP secrets inline in project trees.
- **w24 GREEN, pushed 342876c43:** S8b (e9efee46e), S3 liveness-2 (b889f353d; both run_open_of arms kept), polling pass (57f71f620), S2 rework (2c91b6b8f; daemon.rs resolved as S22's enqueue_child plus `footprint: Box::default()`). 9763 tests run, 9763 passed. The two restart tests pass, so S2's stack margin holds with S22's location.
- **w25:** feed-only (4ce577a44: R1 attempt-keyed fed records and the held steer consumed at turn start; reviewer unblocked). Its Q1 (a held item recorded before the adapter writes it) follows.
