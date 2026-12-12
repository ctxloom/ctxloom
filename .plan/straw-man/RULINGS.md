---
name: architecture-straw-man-2026-12
description: "Owner's straw-man domain model for ctxloom (2026-12-11): project, session, library, run aggregates and their decided relationships"
metadata:
  node_type: memory
  type: project
  originSessionId: 5536fe66-1fe5-4018-b3d8-c4dbe96d83d7
  modified: 2026-12-12T03:27:00.906Z
---

Straw man being built with the owner, 2026-12-11 (decisions so far):

- **Project**: holds projects; a project has any number of checkouts and worktrees.
- **Session**: belongs to a project; has a session root (a directory). Several sessions may share one directory. Assembles the surface area; has children; holds the rules for talking to other sessions; one run at a time. Agent and profiles chosen at creation, resolved against the library per run. Owns its library VIEW: loadout and owed-context decision stay on the session.
- **Library**: its own aggregate, one per tree (a checkout/worktree directory, plus the account's user tree). Needed because sessions share directories, so writes need one authority (per-path stale-write check). Each session gets a view of it: the session's library is the set {its directory's tree, user tree}.
- **Run**: belongs to a session; two parts (see [[run-target-two-part]]). The run gives the agent the ctxloom surface, engine-agnostic; the runner bridges it through an engine port to whatever the engine offers (MCP, JSONL, hooks, socket, ACP).
- One daemon per account, single writer; runs talk to each other through it under the session's rules.

- **Library change → sessions**: a stateless policy. The library aggregate records views (a session opens a view when a run loads the tree, closes it when the session closes) and on a change emits one 'view owed' event per open view; the policy maps each 1:1 to a session command; the session decides what it is owed. Replaces OwedContexts. Loadouts recorded by content id (SHA-256 of file bytes, `library_tree::content_id`), not tree position.
- **Approvals**: on the run (map keyed by engine request id); expiry alarm targets the run; run end/stop withdraws waiting asks. `approvals` aggregate goes away (old domain kept readable for history).
- **Titler and distill**: ordinary runs under titler and distill sessions: one titler session per titled session, an internal child (no delegation count, no notices); one distill session per request. Very light by default: no project surface area, but configurable with arbitrary surfaces (the project's included). Answers reach targets via policies (titler answer → target set-title; distill answer → library write). No `distill-run` aggregate, no purpose-specific gates beyond the run.
- **Scheduler**: pushed into angzarr; not a ctxloom aggregate.
- **Consistency**: eventually consistent; races between aggregates (message vs concurrent close, launch vs owner close, etc.) are accepted.
- **Daemon holds no material state in memory**: a dying daemon loses nothing material; a new one, when addressed, loads snapshot + events and processes the commands/facts.
- **Fan-out**: angzarr's bus cannot route to a dynamic set of streams (subscribers are components filtered by domain). The library's recorded views are the locator (possibly a separate `tree-viewers` domain keyed by tree); close cascade and owner notices carry addressees in the event. angzarr PMs can be keyed by any root, not only correlation_id.
- **Runners**: interactive runners (primaries/TUI) and background runners (hosted children, one-shots) are all runners (clients) that talk to the daemon. The runner BACKEND is in angzarr-embedded as part of the daemon: a stateful consumer with its own position (the "run projector") that folds run state and acts on what is owed now. It handles cutover/replay: history is folded, not re-acted. It also does enqueue (needs environment evidence, so not a stateless policy).
- **Bus**: NATS; separate processes may bind to it, or everything may stay in process.
- **Views**: a view lives as long as its run (closed by a policy on RunEnded), opened only on trees the run loaded; a change is announced only to views whose loaded paths it touches; clear/compaction re-records the loadout within the run.
- **Stress-test fixes adopted (2026-12-11)**: lease fencing (holder recorded on the run, client self-stops, lapse measured from daemon start, OS session lock on re-host); stable daemon TLS identity + per-run credential (RecordRunCredential); child mint = name claim then mint (two steps); run stream accepts stop/queued turns before enqueue.
- **Event readers (owner, 2026-12-11)**: every event reader should have position recording and at-least-once delivery, with gRPC acceleration for sync: key angzarr functionality. angzarr today (2c1f8d9, per its orchestrator): inline projectors have no position; new consumers start at 0 with no start-at-head; "runner" is not a component kind; no bidi/client-stream RPC; bus consumers cannot consume a remote aggregate (Misconfigured::RemoteSource); no stream re-rooting.
- **Consumers own their state**: event consumers/projections have their own use-specific state (not aggregate state).
- **Unbound child loss**: session starts it fresh (first task re-queued, counted against the budget), then tells the owner if the budget is spent.
- **Tree observation**: on hooks and reads, plus a rescan MCP and CLI can trigger; the runners do the scanning since they live next to the checkout.
- **Client/daemon versions**: gRPC negotiation by integer version per proto family; matching versions talk regardless of semver. Exists today: daemon_api_contract revision.rs (`ctxloom-api` header, per-family floor..current, RUNNER_FAMILY).
- **Defects in today's code** filed 2026-12-11 as Deferred, not to be acted on: kindly-crusader, roundish-starlet, atypical-guru, slashing-vessel, unscented-epidural, cyclic-serve, shaky-refund, unstylish-cargo.
- **Policies track position**: stateless in data, but positions are bookkeeping they must keep (owner 2026-12-11). angzarr ruling (b): no start-at-head; a consumer with no position starts at 0 per aggregate id. Moot for cutover: existing data is likely wiped at go-live (owner 2026-12-11).
- **Runner backend home**: ctxloom builds it on a projector (tracked positions) with its own bidi gRPC service; not an angzarr component.
- **Process layout**: keep every consumer in the daemon process for now; separate bus-bound consumer processes are a future option (angzarr's RemoteSource refusal blocks them today).
- **Internal sessions**: a distill session closes once its answer is written; a titler session closes with its target (close cascade) and idles between attempts; internal sessions are never titled and never count toward delegation.
- **Clear**: at most once (rule 6 as is); the runner client reports Cleared.
- **Capture**: stays on the run stream, bounded by snapshots (owner chose this over a separate transcript stream).
- **angzarr rulings relayed 2026-12-11** (owner, in the angzarr session): inline projectors get positions (angzarr task); runners ARE projectors (host-side runner = a projector in the daemon projecting into a local DB, forwarding a subset of run events to its remote runner over gRPC, 1:1; remote runner resumes from the last sequence it handled; its commands carry ids derived from the answered event); all consumers live in the daemon; no stream re-rooting; data wiped at go-live.
- **Keys (owner, 2026-12-11)**: K1 a fresh clone of the same repo is the SAME project (how 'same repo' is decided is open); K2 home library keyed per data directory; K3 no process managers yet, so no correlation scheme; a tree close is a policy fan-out. K4 decided: a project has ONE id, its harp, held in a COMMITTED marker (.ctxloom/project); root = UUIDv5(projects/{harp}); clones, shallow clones and worktrees agree; a fork shares the project until re-minted. Run key: one stream per run, UUIDv5(session root, n), n from the session's recorded incarnation counter. Views: own `tree-viewers` domain keyed by tree (opened/closed by policies on run events; TreeChanged → policy → tree-viewers records the announcement → policy → one command per viewing session); not on the library stream. tree-viewers is snapshotted (current viewer set) and idempotent: viewers keyed by (session, run), a close with no open is ignored, since policy-driven opens/closes are at-least-once and may arrive out of order. Library views are provisional: going with them now, to be evaluated; they may go away (owner 2026-12-11).
- **Terminal primaries**: when the engine reports idle, the runner client injects a turn carrying the wake via the engine port; an engine without that falls back to the next human prompt. Home library root_of(users/me/library) is safe because each data directory is its own store. Re-minting a fork starts the new project empty; old history stays under the old harp.
- **Homes (owner 2026-12-11)**: session removal on the Session aggregate behind `purge`; containers belong to the runner client's environment; the outbox hold goes to angzarr's outbox; the user-settings log is its own small domain keyed per data directory.

**Why:** Part 1 of the review (artifact "ctxloom structure: today and proposed", notes in `.plan/architecture-review-2026-12-11/`) found sessions holds ten concerns and cross-aggregate flows run outside policies.
**How to apply:** treat these as decided when extending the straw man; open items: slimming the library aggregate (saga → PM, trash → alarm).

## Rulings of 2026-12-12 (morning, Captain)

- **R-routing: routing ids may ride on events.** Identifiers and routing a stateless policy needs (session, owner, harp, engine, run, face, project, children, viewer evidence) may be copied onto the triggering event. Content may not. The rule "an event carries the change, not folded state" is amended to this extent. Tonight's events conform.
- **R-runner-io (amends Q2 and widens it): runners are the file-I/O ports.** Runners own file I/O for the library and for anything that belongs to a session or a runner, because they are the ones with access to the file system they run on. A daemon or an external library will not necessarily see library files inside a container or VM. The logic may live elsewhere (decisions, policies, the host); the file I/O is the runner's.
  - Consequence: the distill write moves to the runner, and the host-side HostedDistilling stays only as an interim. Library-tree writes for files a runner's run touches go through the runner, which needs a wider runner authority scoped to its own run, a runner-feed revision, and a runner-side write port.
  - This is a design session before any slice. It is to be reviewed together with R-hosted, because both move host duties onto the runner.
- **R-hosted: design session before the hosted-child table moves.** The daemon loop keeps spawning claude-code runners until then. The proposed shape is for review, not a decision:
  - the lease is the run's;
  - the lock and the checkout belong to the runner client;
  - drain is a command to the run;
  - then the table is retired.
- **R-purge-plain: close the allowlist now, then ask angzarr.** Drop RemoveSession and RecordRemovalStepDone from the default build's allowlist, and add that to plain-destroy-check. Then ask angzarr for feature-gated generated commands.
- **R-gate-load: re-run quiet, then push.** The landing gate stays strict. Load-only reds (nextest slow-timeouts at high load, a podman daemon that doesn't answer) are settled by re-running the gate when the machine is quiet, never by raising limits.
- **R-at-most-once: the loss is accepted.** A message is recorded fed before the engine is handed it. A refused message, or one held by an engine that exited, goes to the next run as a new delivery. A message recorded fed but never taken because the daemon was killed outright is lost, and that is accepted.
- **R-sandbox-marker: mount `.ctxloom/project` read-only in the sandbox.** Only `ctxloom project remint` changes a project's identity.
- **R-clear-loadout: the runner-I/O redesign comes first.** No hook API. Re-recording the loadout after a clear or compaction is designed inside R-runner-io; until then the run over-owes.

## Design session: runner I/O and hosted duties (Captain, 2026-12-12)

- **D-vcs: version control is canonical for the library.** Today that is git, but behind a seam (a port), so another VCS could stand in. Each runner works in its own checkout of the library, writes there, and records the change through its run.
- **D-scope: a runner's credential covers its own run's footprint.** It may write only the trees and paths its run was granted at enqueue, and only its own session's and run's streams. Grants are recorded evidence.
- **D-hosted: split the hosted duties by owner, with NO carve-out from the in-memory hand-off rule.**
  - The session lock becomes the session aggregate's rule (one open run).
  - The lease is the run's.
  - The checkout and the process belong to the runner client.
  - Drain, stop and handover are commands to the run.
  - Held messages belong to the run feed.
  - The daemon's hosted table is retired.
- **D-hook-runner: the hook is a thin runner.** Every session has an I/O port. For a hooks-only session, the hook process acts as the runner for its short life: it assembles context, writes, and records the loadout under the run's credential. Long-lived duties need `ctxloom run`.
- **D-ids-only: the library stream carries content ids and commit ids, not file bytes.** This supersedes the 2026-11-25 bytes-in-stream ruling for the library. Daemon logic gets its inputs as recorded evidence, from client reads, or from ids alone.
  - **Scope note (S4 review F2):** "the stream carries ids, never bytes" is true only of events written after S4. Stores from before it keep the old bytes on disk, left there by R-old-bytes. Once S4's F1 fix lands, the upcaster strips them from anything it hands a reader.
- **D-home-repo: the home library's repo is rooted at ~/.ctxloom or lower (probably lower).** It never covers the whole ctxloom home. The layout recommendation is to be built in the design.
- **D-cli-port: the CLI is effectively a thin I/O port at the runner's layer, but it is NOT a runner.** It needs a definition of its own (a trait or role) that never hosts an agent. Don't overload "runner"; design the shared layer properly. CLI writes are done by the CLI process, not the daemon.
- **D-home-footprint: a run may read the home library. A small predefined, carefully controlled set of home paths is writable without an ask; any other home write is an ask (RequestGrant).** The predefined set is to be designed and its entries ruled one by one.
- **D-layout: the home library's git root is `~/.ctxloom/library/`.** It holds config.yaml, remotes.yaml, lock.yaml and content/. The store, state, sessions, held facts, worktrees and keys stay outside it. Project libraries are the project repo's `.ctxloom/`.
- **D-secrets: secret values live in an untracked overlay (`library/secrets/`, 0600).** Committed MCP files carry only references, which the station resolves when it materialises them.
- **D-janitor: owed file work is done by a janitor.** It may share its setup and configuration with the sessionless (maintenance/CLI) runner. It is not the daemon, and not done lazily.
- **D-launch-plan: the child's own runner plans its launch from its own files.** It records the plan as evidence judged by content ids. The trust verdict stays the daemon's.
- **D-home-set: the predefined home write set is C1 only:** the one file a distill run's recorded request names (replace only, etag required, one change per run). C2 and C3 are refused.
- **Open (the Captain's idea): a project-scoped maintenance/CLI runner handles all hooks in the project.** Hooks become thin clients of a long-lived station, instead of each hook exchanging a credential per run. Being designed.
- **D-station-lost: when the station goes away, the hooks run's lease lapses and the run ends `station-lost`.** That end doesn't count against the rehost budget, and the session's next hook gets a fresh run.
- **D-container-grant: a home write outside a container runner's launch footprint is refused `needs-relaunch`.**
- **D-transport: station endpoints use loopback TCP on every platform.** This needs a per-user token. The Captain chose it over unix sockets now and named pipes later.
- **Open: how the station's scope works for containerised and future remote sessions or runs.** Explained to the Captain; awaiting a ruling.
- **D-site: a small `site` aggregate for each filesystem domain** (a host's ctxloom home, a container, or a future remote machine).
  - It owns three things:
    - its identity;
    - the one live station attachment, epoch-fenced and lapsing like the run lease. Renewals are not recorded, so the stream stays bounded;
    - the station's credential.
  - Checkouts and runs carry `site` as a reference by id.
  - Owed file work stays on the stream of the thing it concerns. Each item carries its site and is claimed by a keyed fact on that stream; the janitor's feed is a projection filtered by site.
  - This replaces "the station is a STATION-face run of an internal session".
  - The runs gate's credential mechanism is generalised to "holder".
- **D-mount-owner: a bind-mounted checkout belongs to the site that holds its bytes (the host).** A checkout created inside a container belongs to the container's site.
- **REOPENED: D-site and location-free sessions.** The Captain is conflicted: "this may not be its own aggregate (same with the filesystem)". He wants it measured and got right before it is settled. Leave D-site as provisional.
- **Open: TLS on local-only endpoints.** The Captain leans towards removing TLS for everything local-only and using a token alone; pushback is welcome.
- **D-tls-scope: endpoints bound only to loopback and never exported (the station, the hook sink) use a token with a challenge-response handshake and no TLS.** The daemon's endpoint keeps TLS, because container bridges and future remote sites reach it.
- ~~D-locations (L2): locations live on the run, not the session.~~ **SUPERSEDED 2026-12-12, see D-locations-session below.** My question offered L2 as "project dir, output dir and transcript path move to the run's start" and never said that L2 removes them from the session, so the earlier answer rested on a misleading premise.
- **D-station (SETTLED by the Captain, 2026-12-12): D, a small `station` aggregate keyed by a plain site id.** It holds only the attachment (epoch-fenced, lapsing like a run lease) and its credential; kind and parent travel as evidence. The CLI never takes the attachment, and runners keep their per-run attach (aggregate-measure.md §9). Unblocks S7, S8, S9, S20 and S24.
- **D-pending-paths: the library-tree aggregate refuses a write to a path that a pending intent already covers.** A pending intent older than a bound is superseded, so a dead station can't block a path forever.
- **D-cli-fallback (reversed by the Captain, 2026-12-12): the CLI may do library I/O in its own process without the station**, whether or not a station is attached. It does library reads and writes only, ordered by the aggregate like any other writer. Janitor and hook duties stay out of reach, by the crate rule and the gate.
- **D-cli-observe (Captain, 2026-12-12): the CLI writes library files directly, then records what changed as observation facts**, like an external edit. It sends no intent command first, so the aggregate does not decide it.
  - Accepted cost: a CLI write can race a runner's pending write on the same path. The runner's step then fails at compare-and-swap and replans.
  - It works with the daemon down: the facts spool.
  - D-pending-paths still serialises intent-based writers (runners, and the janitor where relevant).
- **D-cli-commit: the CLI commits its library edits only in repos ctxloom owns (the home library).** In a project's `.ctxloom/` it leaves the change uncommitted in the working tree, observed exactly as a hand edit is.

## Rulings of 2026-12-12 (afternoon, Captain)

- **D-locations-session: the session holds its locations and sends them to the run; the run starts there.** The run records where it started (`RunLocation` on `RunEnqueued`; `last_location` in `session-index`). The session keeps `project_dir` and `output_dir`, and `transcript_path` stays on `EngineSessionBound`. No fields are dropped and no upcasters are needed. A resume on another site will be a session command that changes the location; that design is deferred until needed.
  - Repair of the record: I had also stretched D-ids-only, which is about file BYTES in the library stream, to forbid paths on launches. That was wrong; launches may carry the session's location.
- **R-liveness: confirmed.** Liveness comes from the record only, in three states.
  - LIVE: an open run.
  - ENDED: a CONFIRMED end, one the holder or engine reported, or a stop that was requested and honoured.
  - UNPROVEN: anything else, including an end by lapse, RunnerLoss or LaunchOrphaned.
  - Remove, sweep and scratch-worktree removal refuse UNPROVEN, with the named escape.
  - Accepted cost: crash leftovers need the explicit escape instead of being swept.
- **R-stuck-runs: deferred to the run-lifecycle slices (S16/S18), and it must be WORKED there**, not only filed. A run no runner attaches, and an owed incarnation with no run, both wedge their session until a daemon restart. Task unvisited-affection; the work is written into S16's row.
- **R-commits: confirmed.** ctxloom commits only in repositories it created and marked as its own. There, commits skip hooks (`--no-verify` plus an empty `core.hooksPath`) and are unsigned (`commit.gpgsign=false`). Accepted cost: the home library's history is unsigned, and the human's hooks do not run on ctxloom's commits.
- **R-angzarr-bump: after the current wave lands** (S1–S5, S3, S22), as a slice of its own.
- **R-polling-pass: queue it for the next free agent.** Replace polling waits in the gherkin suite with forced events, feature by feature, starting with cli::daemon and cli::run.
- **R-lost-report: file it, plus a straw-man test.** Task thumping-carol covers the main-build defect. The acceptance scenario goes into the feed-only delivery slice.
- **R-old-bytes: leave them** (Captain, 2026-12-12). After S4, older library events still hold file bytes, and secrets sealed to the daemon's key, on disk. The upcaster reads them as ids, and nothing reads the bytes. There is no purge and no compaction verb. Accepted cost: the store is larger than needed, and a stolen store together with the daemon's key would reveal old secret values.

## Rulings of 2026-12-12 (evening, Captain)

- **R-purge-gate: KEEP `RemoveSession` and `RecordRemovalStepDone` on the purge build's user allowlist**, for purge-build clients. This went against the coordinator's recommendation, which was to drop them from both builds and leave destroy's CLI as the only path.
  - The plain build has neither: since purge-plain-2, the list is built without the pair and adds it back only under `cfg(feature = "purge")`.
  - Accepted cost: in a purge build, a raw gRPC client can book a removal intent without the CLI's checks. The aggregate still decides it, so R-liveness's UNPROVEN refusal holds.
  - Related ask to angzarr's agent (2026-12-12): feature-gated generated commands, so the plain build does not even carry the variant.
- **R-s2-footprint: the design's shape.** The footprint rides the enqueue's Grant (`RunEnqueued.grant.footprint`), and the test-stack overflow that pushed S2 to a separate `FootprintStamped` event is fixed at its cause (oversized daemon futures, boxed). `StampFootprint`, `FootprintStamped` and the heal path are deleted. They never left a branch, so no upcaster is needed. Rejected: the separate event (more code, a window with no footprint, a trap left for the next field).
- **R-loop-path: planning delivery for loop-path engines (opencode) from the session's own unhanded list goes with the opencode work** (task angelic-theater, Deferred until it starts). Until then, opencode plans from the pending-messages read model. Claude Code is fed from its run feed.
- **Coordinator calls, same evening:**
  - S8a: a station's release also revokes its credential. The fact names are `RecordStationCredential`, `RecordLapse` and `ReportRelease`.
  - The S8a review's K3 gate half (old-epoch refusal, take-over from the user only) belongs to S7's holder gate, not S8b.
  - The writer-generation review's G2 is an acceptance item on S9 and S13. "Abandoned = not my generation" is safe only while the daemon is the sole writer. Once a station holds intents, the evidence must be the set of LIVE writer generations.
  - Feed-only: the `CTXLOOM_TEST_HOSTING=runner` whole-suite mode is retired. It no longer simulated anything and was in no gate.
  - Polling pass: measured, so the premise changed. Polling is a small share of the time; give-up bounds and load dominate. The pass now targets the give-up waits (`@gives-up-fast`), the 2 s rounds and the fixed sleeps.
- **R-interactive-runs (Captain, 2026-12-12, reaffirming the Runners ruling above):** the runs system controls interactive agents as it does hosted ones. A terminal or primary session is a run, and its runner plans it, records it and launches it.
  - Its LOADOUT is recorded before the agent launches.
  - The loadout's context is on the engine's system prompt (Claude Code's `--append-system-prompt-file`, opencode's session-home `AGENTS.md`), so it is persistent and NOT lost on clear or compaction.
  - VERIFIED against 47009a03e: `Runs::interactive` → `Runs::ready` already enqueues with the spec, records the loadout, then launches. The daemon's child path does the same.
  - A session ctxloom did not launch (hooks only, S20) cannot have it on its system prompt, so SessionStart re-delivers it on clear and compact, each as a new delivery under rule 6.
  - Written into the S14 and S20 rows as acceptance.
- **R-loadout-separate (Captain, 2026-12-12): the loadout stays its own event (`LoadoutRecorded`), not part of the launch plan.**
  - Interactive runs are launched like runs. Their terminal cooperation is in the plan: mode INTERACTIVE on the enqueue, and the spec's `surfaces`, `context` and sign-in.
  - Both the plan and the loadout are recorded before the engine starts.
  - Rejected: putting the initial loadout inside the plan.
  - Accepted cost: one launch writes two events, and a crash between them leaves a run with a plan but no loadout.
  - The loadout is separate so a refresh can re-record it at a new epoch while the plan stays fixed at enqueue.
- **R-hooks-only-context (Captain, 2026-12-12):** a session ctxloom did not launch (hooks only, S20) gets its LOADOUT ("loadout, not context"), in whatever form hooks can carry it, which today is the context assembled from it. The Captain presumes the first hook launches a runner; S20's design agrees: the station enqueues a HOOKS-face run for the session, and that run records the loadout before delivering it. It is delivered in three cases:
  - at its initial startup or connection, meaning the first time ctxloom sees it;
  - after a clear;
  - after a compaction.

  It must NOT be delivered repeatedly. Each delivery is keyed by the session and the conversation context it fills (startup or connection, then each clear and each compaction), so:
  - a resume, a hook that fires again, a daemon restart or a replay delivers nothing;
  - a DUPLICATE answer does nothing (rule 6).

  S20's tests pin both halves: it arrives once in each of the three cases, and never twice in one context.
- **R-hand-started-paused (Captain, 2026-12-12): the whole hand-started (hooks-only) session line is PAUSED and left for a future situation.** A hand-started session is one ctxloom did not launch: the user typed `claude` directly.
  - Until then, ctxloom's hooks in such a session silently no-op. VERIFIED at fb02956c0 that it does NOT today. With no CTXLOOM_SESSION, SessionStart can start the daemon (hook_daemon starts unless in_session), can mint and write the project id (library_registration Minting::AtRoot), and warns NoUsableHarp on stderr; a skill's PostToolUse can start the daemon; a wake-line prompt is blocked. The fix (every hook event with no launch environment exits 0 with no output and no side effect, decided once at the entry) is with anemic.
  - Paused, and kept as the spec for when the line resumes:
    - §7.5 (the station enqueues a HOOKS-face run);
    - §7.4's host-wide `hook` token;
    - S9's "started by the first hook of a hand-started session";
    - S20's HOOKS-face run for hand-started sessions and its `station-lost` end;
    - R-hooks-only-context above.
  - The Captain's notes for that future: the first hook launches a runner only if none is already serving the session's hooks, and ctxloom's MCP server in such a session will also need a runner.
  - Still in S20, for sessions ctxloom LAUNCHED:
    - the thin hook client over loopback with its per-run token;
    - the spool owned by the station;
    - SessionStart assembling and recording the loadout, replacing `rerecord_loadout`'s reconstruction;
    - `CTXLOOM_BEARER` and the per-fact TLS path removed from hooks.
- **Coordinator call (S9): `ctxloom station` is a hidden verb of the one binary, like `ctxloom runner`.** §7.10's "the CLI does not link it" is enforced as an arch rule: no driving-CLI crate depends on `site-station`, with a violating fixture.
