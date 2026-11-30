# Messages only: design note (DRAFT 2026-11-25, for the owner's review)

Rulings this rests on (all 2026-11-25, owner): aggregates, projectors and
runners communicate exclusively via messages, as if in different processes
on different systems; ONE writer of the store, the daemon; a secret may ride a
message only as the exception, sealed; `Sealed` is its own crate in angzarr,
HPKE base mode over x25519-dalek + ring. Findings: `.plan/messages-only.plan.md`
(two sweeps, 45 rows; row numbers below are that file's, `N` the second sweep's).

## The five patterns every finding falls into

1. RECORD THE DECISION ON THE EVENT THAT MAKES IT. A value decided once and
   used later is a field of the deciding event, never re-derived from live
   config, files or git, never handed over in memory.
   - The LAUNCH SPEC on `RunEnqueued` (additive): engine, agent, model,
     effort, session_home, runtime, workspace axis, approval_timeout, the
     command, the program, env variable NAMES, surfaces and context by
     reference (content id) not text, the git user. Secret env VALUES ride as
     `Sealed` fields addressed to the launcher's key. The launcher acts on
     `pending-launches` alone; `run_launcher::Orders` is deleted.
     Covers: Orders, rows 4, 6, 7, 8, 9, 10, N11, N12, N13.
   - A hosted child's start reads its recorded launch spec (from its
     `LaunchChild`/enqueue), never `plan_child` against live config. T21 is
     kept by making each re-host/resume a NEW enqueue planned then, recorded.
   - The TURN'S ANSWER on `RecordTurnCompleted` (or a content reference to
     it); the caller follows the run's stream for it. Covers 1, 3, N5, and the
     distill reaction becomes a policy on that fact.
   - The turn number resolved by the run aggregate from `message_ids`, not the
     runner's map. Covers N4.
2. WATCHES TAIL THE STREAM. Every server-streaming read (`WatchRun`, `GetRun`,
   `WatchLibrary`, `WatchSession`, `WatchTop`) is a reader that follows the
   events it reports from a position, never an in-memory list, callback or
   wake channel. No blocking-pool thread is parked per watch (the hang's
   multiplier). Needs: an angzarr subscription/tail API usable from the
   service (to check: angzarr's projector subscription on the Bus). Covers 2,
   14, 15, 16, 18, and the WatchSession thread exhaustion.
3. LIVENESS AND CONTROL ARE FACTS. A runner holds a LEASE recorded as facts
   (taken, renewed, released, expired by the scheduler), not an OS file lock
   probed by others; adoption, orphaning and runner-lost are decided on the
   lease. Stop, drain, restart and frontend stop/notice are commands on the
   run/session/daemon streams the runner follows. "Wakeable" is a recorded
   watch-opened/closed fact. Covers 5, 13, 17, 20, 21, N3, N6, N7, N8, N14,
   N18; folds in spec/owner-channel and the inform-can't-wake problem (a
   primary's wake path becomes a command it follows, not a socket poke).
4. ONE WRITER. Every write is a command or fact to the daemon's coordinator;
   no CLI process opens a kernel or the store; the daemon's own components
   write through `core.edge()`. Reads the CLI still folds itself are served.
   Covers N1, N2, N10, seed.rs, and row 12's direct purge (a destroy becomes
   a recorded tombstone the projectors fold).
5. SECRETS SEALED. `angzarr-sealed` (name for review): the `Sealed` message
   (key_id, algorithm {kem, kdf, aead}, encapsulated_key, ciphertext; key_id,
   algorithm and the field's context bound as AAD) and `seal`/`open` helpers;
   RFC 9180 base mode, one suite (DHKEM-X25519-HKDF-SHA256, HKDF-SHA256,
   ChaCha20-Poly1305), held to RFC 9180 App. A vectors; data-key wrap with
   ring's AEAD for per-subject crypto-shredding. Default is still a reference
   (a variable NAME, a credential source), sealed only where none will do.

## Guards (existing tooling first)

- G1 ONE WRITER, by clippy `disallowed-methods` (the file-system seam's
  mechanism): `InProcessCore::start*`, `SqliteStores::open*` and the store
  opener refused workspace-wide; the daemon's composition the one site,
  `#[expect(clippy::disallowed_methods, reason = ...)]`. Tests allowed via
  their own config where needed.
- G2 DEPENDENCY SHAPE, by `arch-lint`: split `ctxloom-wiring` into the CLI's
  composition and the daemon's (`root/lib/ctxloom-daemon`), so a rule can say
  no CLI path depends on the store crate or the kernel host. (A crate split:
  owner call.)
- G3 NO IN-MEMORY HAND-OFF TYPES, by ast-grep (installed; a rules dir plus an
  allow file with reasons, run in `just lint` like exec-mode-check): in
  `crates/core/application/**` and `crates/root/**`, a struct field or static
  of `Mutex|RwLock<{BTreeMap,HashMap,Vec,VecDeque}<..>>`, `Condvar`,
  `mpsc::Sender<T>` with a non-unit `T`, or `Box<dyn Fn..>` callbacks in a
  port, is refused unless allow-listed with why (a runner's own state is a
  legitimate entry). Heuristic, so it errs loud and keeps an allow list.
- G4 THE BEHAVIOURAL GUARD, a two-process contract test: the daemon's
  components run as separate processes over the store and the coordinator
  only (e.g. enqueue a one-shot from process A; launch, answer, watch and
  stop from process B; a hosted child started by a daemon that did not hand
  it off). Any in-memory side channel fails it. Grown one scenario per phase.
- G5 A WORKSPACE TEST (the existing `workspace.test.rs` style): the
  "decided once" fields of the launch spec appear on `RunEnqueued`, and no
  launch code reads config after enqueue (grep-level, like the status-root
  test).

## Phases (each: red spec first, owner review, then green; one landing each)

- P0 (now): the hang fix (6d4da0cfb) lands; reinstall.
- P1 angzarr: `angzarr-sealed` crate; the store test leak fix (d206579);
  the CatchUp purge-and-rewrite gap (to confirm at 8dc7da9); a stream tail
  API if pattern 2 needs one. Push, family repin.
- P2 one writer (pattern 4) + G1, G2.
- P3 launch spec and turn answers as events (pattern 1) + G4 first
  scenarios, G5. top's DETAIL is specified on this.
- P4 watches tail streams (pattern 2), WatchSession without parked threads.
- P5 liveness, control, wake (pattern 3) + owner-channel.
- G3 lands with P2 (its allow list then names every remaining row, and
  shrinks to the runners' own state by P5).
- Mutation: a fresh full baseline after P5.

## Open for the owner

1. The crate split of ctxloom-wiring (G2).
2. Lease facts replacing OS locks (pattern 3): every liveness rule changes.
3. Context by content id on the launch spec: the assembled context is
   stored as content (where? a content store keyed by id) or re-assembled
   from recorded library positions (covered positions already exist).
4. Whether the order P2..P5 is right, or P3 first (it unblocks DETAIL).
5. The crate's name.

## Owner rulings on this note (2026-11-25)

- NO DUPLICATION (owner): "Everything needs to be in the streams, but the
  projectors and aggregate work over time, so they will get all messages
  prior to receiving any new one. We don't need, then, for the new one to
  carry everything it needs if what it needs exists a priori in the stream."
  So pattern 1 is revised: a new event carries only what is DECIDED NEW at
  that moment; anything already recorded earlier (the mint's engine and
  workspace axis, the loadout's agent and covered positions, the grant, a
  prior run's settings) is read by the projector from the stream, never
  restated. The launch spec is the DELTA, audited field by field against the
  existing messages before it is specified (audit in progress).
- Context: INLINE TEXT in the event (owner), not a content store, not a
  re-assembly. (Still subject to the no-duplication rule: recorded once, at
  the decision that produced it.)
- Guards: G1 (clippy one-writer), G2 (arch-lint + the ctxloom-wiring split
  into CLI and daemon composition crates), G3 (ast-grep hand-off rules with an
  allow file). G4 (two-process test) and G5 not chosen.
- Liveness: LEASES, in P5.
- Order: not ruled as such; the owner asked first for the de-duplication
  pass over the proposal and the existing messages.
- CONFIG AS VALUES (owner 2026-11-25: "the config files may need to be full
  text. I don't see why they're hashes ... or not files, but config"). The
  library stream records today only content ids (CLAUDE.md "Nothing holds a
  file's text, a config value or a key"; library.proto Evidence "Never a
  file's text"); no recorded reason found (step 10a U0's plan is not in the
  repository; inferred reasons: store size, secrets, files as the truth).
  PROPOSED: when the library observes a change to a config layer (home and
  project config.yaml, remotes.yaml, lock.yaml), it records what the config
  now SAYS, as values, once per change. A run's settings are then a
  projection of the config at the positions its loadout covered plus its
  request; nothing per run restates them. Bundle CONTENT is not recorded as
  values (the assembled context rides the run inline, owner). Secret risk to
  check in the schema: MCP server files may carry literal header/env
  secrets (Sealed, or names only). Still recorded at launch, being outside
  the library: the user's engine settings files a launch copies, the git
  identity, the caller's env (names; values Sealed only where needed).
- REVERSAL (owner 2026-11-25): "never a file's text was wrong. We'll need
  file and assembled context in the streams for cross platform." So: the
  library stream records FILE CONTENT (every library file it observes:
  config layers, remotes, lock, and bundle content), not only content ids,
  and a run records its ASSEMBLED CONTEXT. A process on another machine can
  then rebuild the library and a launch from the streams alone. Supersedes
  the config-as-values cut above and CLAUDE.md's "Nothing holds a file's
  text" (to be corrected in the branch that implements it; library.proto's
  Evidence comment too). No duplication still holds: a file's bytes are
  recorded when its content changes (the observation already sees a new
  content id), never restated per read or per run. To settle in the spec:
  secrets in recorded files (MCP server headers/env: Sealed or refused),
  large/binary files (skill packages; a size bound or chunking), and the
  existing streams (a baseline that records current bytes once).
- OWNER 2026-11-25: secrets in recorded files are SEALED (angzarr Sealed
  crate), never refused or dropped. Large/binary files (skill packages) are
  recorded as they are for now; COMPRESSION is a possible future
  optimisation, not part of this work.

## Launch-input audit (2026-11-25, read-only; F = read in code)

ALREADY ON A STREAM: harp, mode, project/root, output dir, engine
(SessionMinted), workspace axis (SessionMinted), resume native id
(EngineSessionBound), permissions document (RunEnqueued.grant; NOT for
terminal sessions), MCP server NAMES (Grant), a hosted child's prompt
(ChildLaunched/MessageSent), resolved agent (LoadoutRecorded, best effort),
trust (trust stream), launcher lock.
DECIDED IN MEMORY, NEVER RECORDED: model, effort, session_home,
approval_timeout (only restated per ask), engine command, credential source
names, env names and values, surfaces' content (hooks, statusline,
deny_tools, commands, skills, MCP specs), assembled context, a one-shot's or
terminal's prompt, git user, user settings files copied, client program
(HandedPrograms), requested agent (hand-off file only), runtime (inconsistent:
RunnerStarted.runtime is the engine name for one-shots, "host" for children).
STRUCTURAL ISSUES:
1. ORDER (F): a new one-shot is ENQUEUED BEFORE its session is minted, and
   its loadout is recorded after; a hosted child's loadout too. So mint and
   loadout are not "prior" to RunEnqueued.
2. The loadout is BEST EFFORT (a failure only logged / ignored): it cannot
   be the only record of the agent.
3. A resume runs in the CALLER'S directory, not SessionMinted.project_dir.
4. Cross-stream "prior" depends on angzarr delivering several streams to a
   projector in commit order: unchecked.
5. One-shots record covered: [] (no library positions).
DELTA (audit's proposal, before the owner's rulings): RunEnqueued gains model,
effort, session_home, approval_timeout, engine command, auth names, env names
(+ values Sealed), context inline, one-shot prompt, surfaces (MCP env/headers
Sealed), git user, (runtime); LaunchChild/ChildLaunched gains requested
agent, client program, settings places, env Sealed (replacing the hand-off
file, HandedPrograms, Daemon.envs). Owner call: user settings file bytes.

## Owner rulings on the audit (2026-11-25)

- RECORD THE DECISION'S OUTPUTS (owner: "that's the point of the aggregate
  and event system. The events are what was actually decided by the
  aggregate. We don't even persist commands and facts."). RunEnqueued records
  what the plan decided: resolved settings (model, effort, session_home,
  approval_timeout, engine command, auth names), surfaces, the assembled
  context inline, env names (+ values Sealed), git user, prompt. Inputs
  already recorded elsewhere are not restated. Corollary: whatever a decide
  needs as input must reach it in the command/fact it judges (commands and
  facts are not persisted), so the plan's outputs belong on the event the
  decide emits.
- ORDER: keep enqueue-first (73g). The LOADOUT becomes reliable (its failure
  fails the launch, never a log line). The launcher acts only once the run's
  session has its mint AND its loadout recorded. To check: cross-stream
  ordering in angzarr (a launch owed on events of two streams).
- RESUME DIRECTORY: a resume launches in SessionMinted.project_dir (the
  recorded directory), not the caller's.
- USER SETTINGS: recorded on a stream of their own ("user settings": claude
  settings.json, opencode config, model.json), bytes when they change,
  secrets SEALED; a launch reads them from the stream.

## angzarr at 8dc7da9a (research 2026-11-25, read-only)

- NO CROSS-STREAM ORDER, by design (decision 14.35; projector.rs:22-23; the
  Bus orders within a stream only). The kernel's inline projectors see one
  call's chain in write order, nothing across calls. So "launch once mint
  AND loadout are recorded" is a condition on FOLDED STATE of both streams,
  never on delivery order. (The store keeps an internal commit seq in its
  `changes` table; not exposed.)
- REMOTE READING today: gRPC `EventStreamService.Subscribe` to ONE known
  stream (feature `subscribe`, off by default), catch-up then live;
  `ListStreams`, `GetEventBook`, `GetCorrelatedEvents`, `CorrelationFrom`
  UNIMPLEMENTED; no remote Changes feed, no remote Transport. Cross-process
  on one host works by polling the SQLite change token. The "ephemeral
  projector on the Bus" is in-process, rebuilt from 0.
- PURGE: a purged stream is detected ("gone" book); a stream PURGED AND
  REWRITTEN at least as long as the old position is resumed at the old
  position (projector.rs:401-409): a real gap (stored CatchUp, and the Bus
  after a restart; Subscribe has no purge handling). Stale angzarr docs say
  a purge deletes positions.
- MULTI-PROCESS: Registry::remote routes a domain's commands elsewhere, but
  no production gRPC CoordinatorPort client exists (only fakes); a remote
  domain's events can't feed a local policy/projector.
- NO crypto today (Sealed starts from nothing).
ANGZARR WORK THIS DESIGN NEEDS (P1): (a) angzarr-sealed; (b) fix the
purge-and-rewrite gap (+ Bus restart scan, + docs); (c) remote tailing of a
scope: ListStreams, Changes over gRPC, a remote ChangeSource/ReadStore so
CatchUp/Bus/watches run in another process; (d) a production gRPC
CoordinatorPort client for writers that are not the daemon (the CLI's
one-writer path needs it, or ctxloom keeps its own daemon client RPCs).
- OWNER 2026-11-25: angzarr phase 1 INCLUDES REMOTE TAILING now: Sealed,
  the purge-and-rewrite fix, the temp-leak fix, and ListStreams + Changes
  over gRPC + a remote ChangeSource/ReadStore so CatchUp/Bus/watches can run
  in another process.
- SEALED RED SPEC: angzarr feat/sealed 5792a19 (worktree angzarr--sealed):
  crate angzarr-sealed, proto io.angzarr.sealed.v1 in the crate, API
  skeleton, 52 tests (47 red: RFC 9180 A.2.1 vectors, tamper, redaction,
  wrap/shred). New lock: x25519-dalek 2.0.1, curve25519-dalek 4.1.3 (+3
  small); cargo-deny ok. ring's HKDF suffices. Owner review pending.
- OWNER on the Sealed red spec (2026-11-25): proto IN THE CRATE; AAD layout
  and HPKE info label: REVIEW THE BYTES FIRST (worked example requested);
  a KeySet (by key_id, one current for sealing, open_with) IN THE CRATE now;
  then IMPLEMENT, then an INDEPENDENT reviewer pass over the construction,
  then landing; nothing pushed before the owner sees the review.
- RUNNING: Sealed worked bytes + KeySet red (feat/sealed); purge-and-rewrite
  fix (angzarr fix/purge-rewrite); remote tailing red spec (angzarr
  feat/remote-tail).
- OWNER on the Sealed bytes (2026-11-25): name stays `angzarr-sealed`, in
  angzarr (a brief "just sealed" was retracted); the caller's bound input is
  named DATA, not "context" (API, tests, docs; the wire layout and labels
  `angzarr-sealed v1` / `angzarr-sealed v1 aad` unchanged); layout approved
  with a typed refusal + test for a key_id or data too long for its u32
  prefix; UnknownKey stays distinct from Failed (documented: a relaying
  service maps both to one failure).
- PURGE = TOMBSTONE EVENT (owner 2026-11-25: "gone book? should it not be a
  closeout event?"). A purge deletes a stream's events but keeps the stream,
  recording ONE closeout event at the next sequence (e.g.
  StreamClosed{reason, at}); readers fold it as an ordinary message; no
  synthetic gone book; sequences never restart, so a later write continues
  after the tombstone (no ABA). Replaces fix/purge-rewrite's first-event
  digest: that branch is reworked, not landed. Subscribe and remote tailing
  carry the tombstone as a normal event (Subscribe's purge folded into the
  remote-tail design). Cost: an angzarr store-contract change (Purge
  semantics, every store's purge, the gone paths removed); a purged stream
  keeps one small record and its numbering.
- TOMBSTONE DETAILS (owner 2026-11-25): streams dense from 0 or from the
  latest tombstone (replay, check_run, forks read from it; "a tombstone
  resets" replaces "a book at 0 starts afresh"); the FRAMEWORK resets an
  aggregate's state at a tombstone (domains never see it), readers get it as
  an event; destroyed = last event is a tombstone, stream stays listed; a
  repeat purge removes events after the last tombstone and appends one only
  if it removed any. Tombstone type in angzarr-ports (Any). In progress on
  fix/purge-rewrite (ports gate fix f3a4dbd kept).
- SEALED GREEN: feat/sealed 58ce0d2 + 6a4683a: 70/70 tests (all A.2.1
  vectors), lint/deny/fmt ok, mutation 96% (5 survivors: 4 zeroizing Drop
  bodies, 1 unreachable TooLong arm). x25519-dalek narrowed to no default
  features (lock adds x25519-dalek, curve25519-dalek, fiat-crypto only).
  Implementer's doubts: best-effort wiping (Copy arrays), the all-zero DH
  check is an OR-fold, open's Malformed/UnsupportedAlgorithm before
  decryption, Schedule panics on sequence exhaustion, the WRAP layout (label
  `angzarr-sealed v1 wrap` over key_id, aead number, subject) NOT yet seen by
  the owner, test hooks public. Independent review running.
- REMOTE TAIL RED: feat/remote-tail 4591500: docs/design/remote-tail.md;
  StoreTailService (GetChangeToken, GetChangesCursor, ListChanges,
  WatchCommits doorbell, bidirectional ReadUnit holding a server-side read
  transaction); ListStreams served; RemoteStore implementing the existing
  ports; Tailed<local, remote> (positions stay local); bearer gate; purge as
  the tombstone. Red: the existing ports and bus contract suites run against
  RemoteStore over loopback (116 red) + 16 tail tests. No new third-party
  dependency. Owner questions pending (below).
- OWNER 2026-11-25: WRAP layout approved (label `angzarr-sealed v1 wrap`;
  key_id, aead number, subject length-prefixed). Remote read units: 4 per
  identity, 30 s each. ListStreams gains an optional domain filter;
  PERMISSION_DENIED for a valid bearer without Follow; CatchUp's bound
  narrowed to what it uses. §16.7: owner asked why it is invalid (pending).
- SEALED INDEPENDENT REVIEW (2026-11-25): verdict SHIP AFTER FIXES. RFC 9180
  schedule correct (43 vector constants checked against the RFC text).
  Medium: the hazmat API is public (rfc9180 module, seal_with_ephemeral,
  Schedule::at_sequence, pub Copy Schedule fields): nonce reuse possible.
  Low-med: unused fields unchecked (HPKE open ignores nonce; DataKey::open
  ignores encapsulated_key): malleable encoding. Low-med (docs): base mode
  has no sender authentication (anyone with the public key can substitute a
  fresh value): sign the containing event or use Auth mode if origin
  matters. Low: random 96-bit nonces under a long-lived KEK (bound or
  XChaCha); "destroy" overpromises: a WrappedKey stored in an append-only
  stream is never shredded, so WRAPPED DATA KEYS MUST LIVE IN A MUTABLE KEY
  STORE, NOT IN EVENTS (design consequence); no end-to-end known-answer test
  of the crate's own format; panics (export > 8160, sequence, huge
  plaintexts). Notes: zeroize gaps (inline arrays, plaintext Vec, ring
  intermediates, x25519-dalek zeroize off), no oracle in errors, low-order
  points covered by clamping, ChaCha20-Poly1305 not key-committing; small:
  WRAP_LABEL doc says 21 bytes (22), AEAD failure reported as RngFailed, an
  always-true assertion, KeySet::insert silently replaces the current key,
  a mislabelled TooLong field.
- REMOTE SHAPE (owner 2026-11-25: "yes, this is the correct shape"): PUSH
  FROM THE WRITER. A remote subscriber is handed the committed books at the
  kernel's projector step (handle.rs finish -> run_projectors -> project_all,
  after the events are committed and the chain settled), as one more
  projector whose handler sends down its gRPC stream; events only (the
  snapshot is the writer's load optimisation); per-subscriber credit; out of
  credit or disconnected, the writer stops sending and never blocks; the
  subscriber catches up from its own positions via GetEvents/ListStreams
  (domain filter) and rejoins the push, de-duplicating by stream sequence;
  tombstones arrive as events. No WatchCommits doorbell, no ReadUnit, no
  held read transactions; §16.7 stands (the daemon is its broker).
  feat/remote-tail is reworked to this.
- SEALED FIXES: feat/sealed ba0da3a, 79 tests, mutation 96%; every review
  finding disposed (x25519-dalek zeroize feature left off: adds a proc-macro
  crate). TOMBSTONES: fix/purge-rewrite green (14ae457..117200d), no
  migration; open: angzarr-project scenarios C-0772/C-0773 to rewrite
  (skipped by tag meanwhile), edition streams still purge the old way.
- NAME (owner 2026-11-25): the writer-push subscriber is a REMOTE PROJECTOR
  (read-side counterpart of Registry::remote). Policies cannot be remote this
  way (their commands/outbox are in the writer's transaction).
- OWNER 2026-11-25: editions are TOMBSTONED too; rewrite angzarr-project
  scenarios C-0772/C-0773 to the tombstone semantics and bump the spec in the
  same angzarr landing (drop the skip tag); LAND angzarr now (temp-leak fix,
  ports gate fix + tombstone purge, angzarr-sealed) and REPIN the family
  (taskloom, harp, cherenkov, ctxloom), ctxloom's repin carrying the
  destroy-path adaptation test-first. The remote projector lands later as its
  own change.
- REMOTE PROJECTOR RED: feat/remote-tail f205480: RemoteProjectorService
  .Follow(name, domains, credit) -> stream EventBook, ListStreams(domain?);
  Registry::remote_projector(sources, impl RemoteProjector) in
  angzarr-embedded; TailHub (per-subscriber credit, drop with
  RESOURCE_EXHAUSTED); RemoteStore: EventRead over GetEvents/ListStreams;
  RemoteProjectorTransport for the hub; the bus_contract suite against it
  over loopback (38 red), embedded 3 red. Open: credit numbers (tests use
  16), ListStreamsRequest's Rust type change (wire unchanged), resume
  positions on the transport vs head announcements, no end-to-end Kernel
  test yet. Waits for fix/purge-rewrite for its purge tests.
- OWNER 2026-11-25: remote projector credit default 64, max 1024; resume by
  head announcements; ListStreamsRequest type change accepted.
- ANGZARR LANDING PREPARED: land/2026-11-25 (worktree angzarr--land, from
  origin/main 69dc4a9): ec54fdc temp-leak, 6072afe purge-rewrite (tombstones
  incl. editions 65f455d/9586865), a262740 sealed. Full gate (build, check,
  wasm) green with the spec still pinned at 7cd1205 and C-0772/C-0773
  skipped. angzarr main now pins the spec as a cargo git package (no
  submodule). Spec rewrite: angzarr-project spec/tombstone-purge 95f9da2
  (worktree angzarr-project--tombstone-purge; C-0772/3 rewritten, C-0880..2
  added, decision 14.68 amended); its proto-breaking hook prints RED
  (implementer says unrelated: no proto touched) and blocks merging to main.
  Not yet: mutation on the landing branch; the final pin bump (push spec
  first, bump Cargo.toml/lock rev, drop the skip tag, re-check).

## P2 one writer: red spec and guards (2026-11-25, branch spec/p2-one-writer)

Audit, read in code at origin/main f48afab4c (each verified):
- `session keep|rename|import` and project naming: `Wiring::sessions()`
  (ctxloom-wiring lib.rs) builds `Service`/`Importer` over `SqliteStores`; the
  use cases call `ProjectStores::open` and `Kernel::new` (sessions-application
  write.rs, import.rs x2, projects.rs x2, orchestrate.rs, typed.rs). The CLI
  process is a second writer on the one SQLite store.
- `session transcript list` (and the read half of read.rs): `open_existing`
  then folds its own index from the store file (read.rs x2).
- A hosted one-shot names its project through `Wiring::named_project`, the same
  use cases on a second connection (oneshot.rs `hosted_setup`); the sites are
  the same sessions-application ones.
- The test seed and the test commands (`ctxloom test seed-session|record|
  seed-rehosts|library-events|open-store`) open the store and start a kernel
  (seed.rs x3, record.rs x3, library_events.rs, lib.rs `open_store`), all
  test-support.
- NOT a violation: the daemon's `core_link::begin` (`App::builder`) and
  `daemon/serve.rs` (`Stores::open`), the one writer's composition.

Guards landed (all in `just lint`):
- G1 clippy `disallowed-methods` (root and crates/core clippy.toml, kept
  equal): `angzarr_embedded::Kernel::new`, `angzarr_embedded_host::App::builder`,
  `ctxloom_store_sqlite::Stores::{open,open_for,open_existing}`,
  `session_ports::ProjectStores::{open,open_existing}`. The daemon's two sites
  and the store adapter itself carry `#[expect(.., reason = "the daemon is the
  one writer" | "the store adapter is the opener")]`; 17 sites carry `reason =
  "P2 one-writer debt: ..."`, ceiling `scripts/one-writer-debt.max` (17,
  `just lint-one-writer`); 29 test functions `#[allow(..., reason = "a test
  kernel or store of its own")]` (per function, never a module).
  `SqliteStores::new` is not itself disallowed (construction opens nothing).
- G3 ast-grep (scripts/handoff-rules/, `just lint-handoffs`, allow list
  scripts/handoff-allow.txt): 34 hits today, 11 `debt:` (inventory rows 2, 5, 6,
  14, 16, N9 and Orders), 23 runner state or test plumbing. Heuristic: it sees
  only fields and statics of the listed shapes, not a `Mutex<Option<..>>`, a
  `Held` handle or a struct of state behind one lock.
- G2 arch-rules.toml: the rule written, commented out (arch-lint judges roles,
  not crates; see the block's TODO).

Split plan (the implementation step after the owner's review of the red spec):
1. New crate `crates/root/daemon/ctxloom-daemon` (role root/daemon), depending
   on what ctxloom-wiring does today for the daemon. Moves from ctxloom-wiring:
   `daemon/` whole except what the CLI's clients need (`daemon/flush.rs`'s
   command-side flush, `daemon/heard.rs`, `daemon/shutdown.rs` stay CLI: they
   reach the daemon, never the store), `core_link.rs`, `scheduling.rs`,
   `record.rs`/`seed.rs`/`library_events.rs` stay test-support in the daemon
   crate behind its own `test-support` (they read the store: the hidden `test`
   commands become daemon RPCs or run inside `daemon serve`), the one-shot and
   terminal HOSTING halves of `oneshot.rs` (`HostedOneShots`, `hosted_wiring`,
   `hosted_setup`) and `frontend.rs` (`HostedTerminals`, `StoreReports`); the
   `Core for InProcessCore|SharedCore` impls with them.
2. What stays in `ctxloom-wiring` (the CLI's composition): `Wiring`, commands,
   every client (`client_one_shot`, `client_terminal`, `DaemonServed`,
   `Reach`, capture/hooks), setup, sessions' CLI face, top, signals,
   root_flag, program, rebind, process_env, interview, mcp. `Wiring::sessions()`
   returns clients of the daemon, not use cases over `SqliteStores`.
3. The sessions-application write and read use cases split the same way: the
   command planning (decide inputs) stays a use case the daemon runs; the CLI
   sends `KeepSession`, `RenameSession`-as-title (`SetSessionTitle`),
   `ImportSessions`, `ResolveProject` requests. `ProjectStores` leaves
   sessions-application's CLI-reachable surface; the debt sites vanish with it
   and the ceiling goes to 0 except the test-support ones.
4. arch-rules.toml: uncomment G2, move `ctxloom-store-sqlite` to
   `adapters/store`; `ctxloom` (bin) keeps both compositions.
5. CLAUDE.md: the layout paragraph names `root/daemon`; the one-writer
   sentence; the guards' counts.
- P2 RED SPEC APPROVED (owner 2026-11-25): spec/p2-one-writer fc7bf0f9d
  (guards) + f2a4e3f5c (red scenarios). G1 debt 17 sites (ceiling
  scripts/one-writer-debt.max), G3 34 hits (11 debt). Rulings: new ROLES
  `root/daemon` (crates/root/daemon/ctxloom-daemon) and `adapters/store`
  (crates/adapters/store/ctxloom-store-sqlite): only root/daemon may depend
  on adapters/store and the kernel host; the test-support `handled
  <CommandType>` daemon log line approved; unknown session refused in the
  domain's words (sessions-session-unknown). IMPLEMENT P2 green.

## P3 launch spec and turn answers as events: red spec and implementation plan (2026-11-25, branch spec/p3-launch-spec)

Owner rulings it rests on (2026-11-25): record the decision's outputs on the
event the decide emits; inputs already recorded earlier are not restated; the
context inline; secrets sealed; keep enqueue-first (73g) with the loadout made
reliable; a resume in `SessionMinted.project_dir`; file content in the library
stream; the user's settings a stream of their own; asks from the recorded spec.

### The wire (additive; compiled, in the branch)

- `runs.proto`: `LaunchSpec spec = 17` on `EnqueueRun` and `RunEnqueued`
  (numbered alike), with `LaunchSpec` (model, effort, session_home,
  approval_timeout_seconds, engine_command, auth_variables, auth_file, env,
  context, prompt, surfaces, git_user, runtime, client_program,
  user_settings_sequence), `EnvEntry{name, SealedValue value}`, `SealedValue`,
  `GitIdentity`, `ClientProgram`, `LaunchSurfaces{hooks_json, statusline,
  deny_tools, commands, skills, mcp_servers}`, `SurfaceFile`, `McpSpec`.
  `string answer = 6` on `RecordTurnCompleted` and `TurnCompletedRecorded`.
  `RecordTurnCompleted.turn` 0 with `message_ids` names the turn by them.
- `sessions/daemon.proto`: `agent = 10`, `client_program = 11`,
  `settings_places = 12`, `env = 13` on `LaunchChild` and `ChildLaunched`
  (numbered alike); `ChildProgram`, `ChildEnvEntry{name, sealed, plain}`.
- `library.proto`: `FileContent{path, content_id, content, sealed_fields}`;
  `RecordTreeListed.contents = 6`, `TreeObserved.contents = 9`; the header and
  the `Evidence` comment corrected (the stream holds the content).
- `settings/v1/settings.proto` (NEW, not compiled: no wire crate yet): the
  user-settings domain, `RecordSettingsObserved` fact, `SettingsObserved`
  event, `SettingsKind`.
- SEALED: `angzarr-sealed` is not in the lock, so every secret field is a
  `bytes sealed` carrying the encoding of `io.angzarr.sealed.v1.Sealed` (an
  embedded message is wire-identical to bytes). Each carries
  `TODO(angzarr-sealed)`; the structural test
  `test_no_sealed_todo_is_left_once_angzarr_sealed_is_locked` fails when the
  crate is locked and a TODO stays. Swapping the field type is not a wire change.

### The red tests (each fails today, on behaviour; production code carries
skeletons that record nothing: `spec: None`, `answer: String::new()`,
`contents: Vec::new()`, `launchable()` = `launches()`)

1. spec on the event: `runs` aggregate.test.rs (3 tests); run-application
   one_shot.test.rs `the_enqueue_carries_what_the_plan_decided`,
   `a_terminal_sessions_enqueue_carries_its_plan_and_its_opening_prompt`;
   daemon-application hosted.test.rs `a_hosted_childs_enqueue_records_what_its_plan_decided`;
   features launch_spec.feature rules 1.
2. a hosted child's inputs: sessions daemon.test.rs
   `a_launch_records_the_requested_agent_...`; hosted.test.rs
   `a_rehost_after_a_config_edit_records_its_own_plan_and_leaves_the_first`
   (T21: a re-host is a NEW enqueue, planned then, recorded; the first stands);
   workspace-style `launch_spec.test.rs` (no hand-off port, no handed programs,
   no environment cache); the feature's hand-off scenario.
3. the answer: runs turns.test.rs (answer; the number resolved from the
   messages, for a wrong or missing one, for failures too); run-application
   `a_one_shots_turn_records_its_answer_on_the_run_stream`; the feature; the
   structural test that no `Reaction` port remains.
4. the launcher acts on the record: pending-launches lib.test.rs (a run waits
   for the mint AND the loadout of its incarnation, every cross-stream order
   forced, a fresh session fold forgets them, the spec rides the listed
   launch); run-application `a_loadout_that_cannot_be_recorded_fails_the_launch`;
   `a_terminal_sessions_run_journals_its_grant_too` (the old test inverted);
   structural test that `Orders` and `orders.rs` are gone.
5. resume directory: run-application
   `a_resume_launches_in_the_directory_its_session_was_minted_in`. (No
   acceptance scenario: the caller's directory resolves to the project root, so
   it differs only for a git worktree or a moved project, a harness cost the
   unit test does not need.)
6. library content: library-tree aggregate.test.rs (bytes recorded at the
   change, not restated, none for a deleted file); the feature's three
   library scenarios (bytes, a change, a sealed MCP secret).
7. user settings: the feature's scenario and the structural test that a wire
   crate builds `settings.proto`.
8. asks: daemon-api approvals.test.rs
   `an_ask_takes_its_run_engine_agent_and_timeout_from_the_record_not_the_loops_memory`;
   structural test that no `Asker` remains.

Not red-testable here, said plainly: the sealing itself (needs angzarr-sealed
and a key); a kill between the loadout and the launch (the pending-launches
test is the forced interleaving; an acceptance kill needs a `test-die-at`
point `loadout`, added with U4).

### Implementation plan (units, in order; each green, one commit)

U0 prerequisite: angzarr lands and the family repins (angzarr-sealed in the
   lock). Then the `bytes sealed` fields become `Sealed`; `SealedValue` becomes
   a re-export. No ctxloom unit below needs it to compile, so U1-U5 may go
   first with sealing stubbed behind one port (`Sealing::seal(name, bytes)`),
   its adapter the last piece.
U1 `runs` domain: `decide_enqueue` copies `cmd.spec`; the turn facts carry
   `answer`; the aggregate resolves the turn number from `message_ids` against
   its open turns (state.rs `free_the_gate` already finds the open turn: the
   event takes ITS `turn`). Deletes: the runner's message-to-turn map
   (`Hosted.turns`, daemon.rs `feed`/`hear`). Green: the 6 domain tests.
U2 `sessions` domain + `session-policies`: `child_launched` copies the four
   fields; the launch policy's mint and `LoadoutRecorded` stay as they are.
   `pending-launches`: fold `RunEnqueued.spec`, `SessionMinted`,
   `LoadoutRecorded` (keyed by incarnation); `launchable()` = waiting AND
   minted AND loadout of the run's incarnation; a fresh session fold forgets
   them. `launches()` stays (the sweeper's view of every run owed a runner).
U3 `run-application`: `Runs` builds the `LaunchSpec` from the plan (one
   function, `spec_of(plan, env, git_user, program)`, sealing the env values
   and the MCP secrets through the port) and puts it, and the grant for a
   terminal too, in `EnqueueRun`; `record_loadout` becomes `?` (a failure
   `abandon`s the run launch-failed); a resume plans in
   `SessionMinted.project_dir` (read from the session's fold, as `resume`
   already reads the claim) instead of `Place.project_dir`. Deletes the
   `Orders::place` call.
U4 `run-launcher`: `Launcher::step` acts on `Pending::launchable()` alone;
   `launch_of` reads the spec (open the sealed env through the port) instead
   of an `Order`. Deletes `orders.rs` (+ test) and `Orders` from every
   constructor (`Launcher::new`, daemon, wiring `oneshot.rs`, `frontend.rs`).
   G3 allow-file: removes `orders.rs | placed: Mutex<BTreeMap`; the `locks`
   row (the run's own lock handed to the launcher) STAYS until P5's leases,
   moved to a type of its own (`RunLockTable`) so P3 deletes `Orders` whole
   and the debt is named (open question 3).
U5 `daemon-application`: a hosted child's `start` plans ONCE, at its enqueue,
   records it (`spec`), and every later step reads the record: deletes
   `HandOffs`/`HandOff`/`Kept`, `Daemon.envs`, `child_env`, `sweep_hand_offs`
   and `HandedPrograms` (wiring `daemon/files.rs`, serve.rs), and the
   hand-off RPCs' file half (`CreateHandOff` keeps its PRE-CHECK, no file;
   `DeleteHandOff` goes). `LaunchChild` carries agent, program, places, sealed
   env (daemon-api `launch.rs`, `caller.rs`). `Terminals`' table of prepared
   launches goes: the frontend reads its `Launch` from the run's spec through
   `GetRun`. G3 allow-file: removes `terminal.rs | table`, `terminal.rs |
   ended`. (`one_shot.rs` table/ended/changed are P4's.)
U6 `daemon-api`: `create_approval` reads engine (mint), agent (loadout) and
   timeout (spec) from the folded streams (the session index's run and
   loadout) and deletes `Hosting::asker`, `Asker`, `Round.askers`. The distill
   `Reaction` becomes a policy on `TurnCompletedRecorded.answer` for a run
   whose spec says it is a distill (a `purpose` on the spec's prompt? OPEN:
   question 4): the write keeps its request id derived from the run. `WatchRun`
   and `GetRun` answer a turn's reply from the stream (the table remains for
   P4).
U7 library content: the scanner reads bytes (`LibraryScanner` returns
   `(path, id, bytes)`), `RecordTreeListed.contents` carries those it read anew
   (the memo keyed by stat reuses ids, so bytes are read only when the id
   changed); `listing_changes` copies the changed paths' entries onto
   `TreeObserved`; MCP files go through the sealing port (secret header and env
   values replaced by their sealed form, named in `sealed_fields`);
   `library-checkout`'s `Library` fold keeps the bytes by path (`content(path)`),
   the rebuilding reader for another machine. CLAUDE.md's "stream holds the
   content" paragraph (already corrected as RULED) is made true.
U8 user settings: wire crate `core/wire/user-settings-proto`, domain
   `core/domain/user-settings`, a scanner adapter beside content-fs, the
   daemon's observation at each launch; `LaunchSpec.user_settings_sequence`
   names what the launch read; `claude_user_settings` and the opencode readers
   in the wiring read the stream's fold (`user-settings` projector in the
   daemon's kernel) instead of files. arch-rules.toml gains the crates.
U9 test-support: `test record` rows carry each event's fields as the feature
   steps read them (`RunEnqueued.spec`, `grant`; `TurnCompletedRecorded.answer`;
   `user-settings` rows); `test library-events` rows carry `contents`
   (`content` as UTF-8 text, lossy). Deletes the skeletons. All the feature
   scenarios green. CLAUDE.md: the run, launcher, daemon and library
   paragraphs rewritten for the facts above (Orders, hand-off, HandedPrograms,
   envs, the best-effort loadout, the grant "none" for terminal sessions).
U10 G3 allow-file and docs: remove the rows above; `just lint-handoffs`
   ceiling lowered accordingly (P2's `scripts/handoff-allow.txt`).

### Files this branch touches that other branches also touch

- feat/p2-one-writer (slot-1): `crates/root/bin/ctxloom/src/main.test.rs` (one
  `mod` line), `gherkin.test.rs` (one `mod` line), `gherkin_features.test.rs`
  (one list entry); the P2 split MOVES `ctxloom-wiring/src/daemon/*`, which U5
  edits (`files.rs`, `serve.rs`, `places.rs`), and `oneshot.rs`/`frontend.rs`
  which U3/U4 edit: rebase U5 after P2 lands. `scripts/handoff-allow.txt`
  exists only there (U10).
- feat/log-tool-summaries (slot-2): adapters (engine-claude, engine-opencode)
  and log rendering. P3 touches `run-ports` (`PrepareRequest` reads a spec in
  U4) and `session-index` only through test literals today; real overlap is
  the engine adapters' `prepare` if U4 changes its inputs.
- Test-literal churn in this branch (additive fields forced
  `spec: None`/`answer`/`contents`/`agent...` into existing struct literals) in
  ~25 files across `daemon-board`, `session-policies`, `pending-messages`,
  `library-checkout`, `daemon-api`, `runs-application`, `ctxloom-wiring`: any
  branch adding such a literal needs the same fields on merge.

### Open questions for the owner

1. The sealing key: whose public key does a CLI process seal to, and where is
   it published (the discovery file's new field), and where do the daemon's
   wrapped data keys live (the review: a mutable key store, never events)?
2. A hosted child's `Daemon::start` plans and enqueues in one step today; the
   plan is the daemon's at that instant. Is "planned once, at the enqueue,
   recorded, then read" the whole ruling, or must the PLAN move to
   `CreateHandOff`/`LaunchChild` (the owner's request) and the enqueue only
   copy it? The red tests hold the first reading.
3. `Orders.locks` (the run's own lock handed to the launcher) is P5's lease
   work; P3 deletes `Orders` whole. Name a stand-in, or keep `Orders` with the
   lock map alone until P5?
4. How the distill policy recognises its run (a `purpose` on the spec, the
   one-shot's `no_context` plus a marker, a reaction table in the record).
5. Late bytes: a scanner that read a changed file's id but not its bytes (a
   race) records the change without them; does a later read of the same id
   record them (an observation with no change)? The test for it was left out.
6. `user_settings_sequence`: the sequence the launch read, or a content id?

### Finding on open question 4: recognising a distill run from the record (2026-11-26, read only)

What the distill's reaction is today (`daemon-api` `distill.rs`,
`DistillReaction`, wired by `Api::distill` through
`daemon_application::OneShots::create_reacting`): on the run's end it takes
the turn's answer and writes it as the item's distilled form, under the
request id `distill:<run>` (`write_key`, then `keyed_request_id`), planned
with the ask's `ItemWrite` and the source's digest.

What the run's own record holds of it, and what it does not:

- `CreateRunRequest{mode: ONE_SHOT, prompt: <model.request>, no_context:
  true, caller}`. The enqueue (`RunEnqueued`) holds the mode, the lock, the
  grant and (P3) the spec: its `prompt` is the distill request text and the
  spec's `surfaces` carry no ctxloom MCP server (no context).
- `no_context` is not a mark of distill: `run --no-context` by a user is the
  same run. The prompt text is an assembled request (`ctxloom#prompts/
  distill` with the body in `<content_to_compress>`), so recognising it by
  content would be string-matching, which the rules forbid.
- The `distill:<run>` key exists only on the WRITE the reaction makes, after
  the answer. It is derived from the run, not recorded on it.
- Everything the write needs is in the reaction's memory only: the
  `ItemWrite` (item reference and kind, `force`, the caller with its
  environment and directory, the etag of the form's file at the ask) and the
  digest of the source the model was sent. None of it is on the run's stream
  or on any event.

So a policy on `TurnCompletedRecorded.answer` cannot tell a distill run from
any other one-shot, and could not perform the write if it could: the run's
record does not carry the item, the digest or the etag. Recognition needs a
decision, because it is a new recorded fact. Options for the owner:

1. A `purpose` on `LaunchSpec`: `oneof { Distill { reference, kind, digest,
   etag } }` (empty for an ordinary run). The enqueue records it (inputs the
   caller decided), the policy reads it with the answer. The caller (the
   daemon's `Api::distill`) already holds all four at the enqueue. The write's
   caller environment (the `Caller` for the library read) would be the
   daemon's own (a distill's write is a daemon-side library write) or must be
   recorded sealed with the rest of the environment.
2. A `RunPurposeRecorded` fact/event of the runs domain, after the enqueue
   (keyed `purpose:<run>`): the same content, a separate event; costs an
   ordering condition (the launcher must not start before it), as the
   loadout's.
3. Leave the Reaction in memory (a daemon that dies during the run loses the
   write, as today: "the reaction is in memory as the one-shot is"), and
   drop only the structural test for it. This keeps P4's one-shot table work
   the place it ends.

Recommendation: 1. It is the same pattern as the rest of P3 (the decision's
inputs recorded on the event the enqueue emits) and it removes the
"a daemon that dies during the run loses the write" cost. The structural
test "no `Reaction` port remains" holds only with 1 or 2.

## P4 watches tail streams: red spec and implementation plan (2026-11-26, branch spec/p4-watches)

Pattern 2 of this note, built after P3's spec (the reply a watch reports is
`TurnCompletedRecorded.answer`, P3 U1). The owner authorized P3 to P5
unreviewed for tonight; every fork below is taken with the recommended
option and listed again in "Open questions".

### Finding: does P4 need an angzarr change? (read at 329a8b2, ctxloom pins 8dc7da9a)

NO, nothing is required. What angzarr gives, and what P4 uses:

- `angzarr-ports` `CommitSignal`/`CommitWait`/`CommitNotify::next_commit`: an
  async, drop-safe wait for the next commit (a future, no thread). The
  `Bus`'s `Host::pushed_by` already rides it. It is a doorbell only.
- `angzarr-embedded` `CatchUp::{step, step_if_changed, follow}` and the
  `Bus`/`Hub` (credit, positions as a mark per subscription and stream,
  at-least-once, tombstones as events). Both are PROJECTOR drivers: a
  watch is a read of one stream, not a subscription with a stored position,
  so P4 does not register a subscription per watch (that would write
  positions to the store per client).
- A reader of one stream from a sequence: `ReadStore::read(stream, from,
  None)` (what `CatchUp::catch_stream` itself uses). A watch is
  "read from `next`; if nothing, await growth (doorbell); read again".
- `Held::watch_into` (held-projection, ctxloom's) wakes through a std
  channel; only blocking threads can `recv` it. P4 changes ctxloom's `Held`
  to expose its fold POSITION and an async `changed(since)`, built on a
  tokio `watch` of that position. It lives in `core/read-model`, which G3
  does not scan, and it is the reader's own wait on the projection it
  reads, not a hand-off between components.

Two limits found, neither blocking:

1. `ChangeToken` (`Watch::change_token`) is compared for EQUALITY only and
   only within one handle: no ordered commit position exists. "Folded
   everything committed before this read" is therefore stated per STREAM
   (the stream's head from the store, against the projection's per-stream
   position, which is ordered), not as one global position. A list read
   (no stream named) waits on the heads of the domain's streams
   (`covers`). OPTIONAL angzarr nicety, not requested: an ordered commit
   counter on `Watch`, which would make every read one comparison.
2. `CatchUp::token` is private; irrelevant here, as ctxloom's loop keeps
   its own positions and the watch reads the stream, not a `CatchUp`.

Remote tailing (feat/remote-tail, the remote projector) is not needed: every
watch is served by the one daemon, which is the stream's one writer.

### What is red today (each test names the row it removes; all fail on behaviour or on a structural fact, none on a compile error)

Skeleton (production code that reports nothing): `daemon_application::{RunLog,
RunTail, Logged}` (`tail.rs`): `RunTail::next` returns `None`, `position()`
returns its start.

Unit (`daemon-application/src/tail.test.rs`):
1. `test_a_watch_reports_its_streams_events_in_order_and_ends_at_the_end`.
2. `test_a_watch_resumed_at_its_position_reports_what_follows_once`
   (removes one_shot `table`/`ended`: a watch a restart cannot resume).
3. `test_a_watch_of_an_ended_run_is_served_from_its_stream_alone`
   (removes `table` and `ENDED_KEPT`: a run the daemon never hosted or forgot).
4. `test_a_watch_waits_for_an_event_without_a_thread_and_hears_it`
   (removes `changed: Condvar`).
5. `test_many_concurrent_watches_hold_no_blocking_thread`: 256 watches on a
   runtime with ONE blocking thread (removes the `spawn_blocking` pump and
   `Watch::next_event`'s `Condvar::wait`).
Unit (`daemon-api/src/watch.test.rs`):
6. `test_a_read_waits_on_the_session_indexs_position_not_the_loops_round`:
   `GetSession` and `WatchSession` of a session the index holds ask the loop
   for no round (removes `done: watch::Sender<u64>` and `Hosting::fresh`).
Structural (`bin/ctxloom/src/watches_tail.test.rs`):
7. `test_no_watch_parks_a_blocking_thread` (daemon-api-grpc's four watch
   handlers).
8. `test_no_watch_is_an_iterator_a_blocking_thread_pulls` (daemon-api
   `SessionStream`, `RunStream`, `TopStream`; daemon-application
   `SessionWatch`, one-shot and terminal `Watch`).
9. `test_the_one_shot_and_terminal_tables_keep_no_event_list_or_wake_channel`.
10. `test_no_read_waits_on_the_loops_round_counter`.
11. `test_no_watch_is_woken_through_a_callback` (daemon-api's `Wake`).
12. `test_the_handoff_allow_file_holds_no_pattern_two_row`.
Acceptance (`features/cli/watches.feature`, steps `gherkin_watches.test.rs`,
red on the missing hidden `ctxloom test watch-run <run> [--from <position>]`):
13. a one-shot's run is watched from its stream after the daemon that hosted
    it is gone; 14. a watch resumed at a position after a daemon restart
    reports what follows, once.

NOT red-testable here, said plainly: a crowd of watches holding no thread
as an acceptance scenario (it would only count a daemon's threads; tests 5,
7, 8 hold it); `WatchTop` and `WatchLibrary` resuming from a position (their
reader is specified by the plan, their first red test is U4/U5's, written
with the position type U1 fixes: writing them now would fix a wire shape the
owner has not seen); the freshness of a LIST read (needs the per-stream head
port U2 adds).

### Decisions taken (recommended option; for the owner's review)

D1. A run's `RunLog` reads the run's STREAM from the store (not a new
    projector holding every run's events in memory). The resume token is the
    stream sequence. Alternative: a `run-events` projector (a list per run in
    memory, rebuilt at each start): a read model's usual shape but a second
    copy of events and unbounded memory.
D2. The position is on the wire, additive: `WatchRunRequest.from_position`
    (uint64, the next sequence owed) and `RunEvent.position` (uint64); same
    on `WatchSessionRequest`/`SessionSignal` and `WatchLibraryRequest`/
    `LibraryChange` where the stream has one. No field changes meaning.
D3. A run's `notice` and `end` events (code, args, refusals, exit) are today
    only in the hosting thread's `Done`. They must be on the run's stream to
    be tailed: ADDITIVE fields on `runs.v1.RunEnded` (`code`, `args`,
    `refusals`) and a `notices` list on `TurnCompletedRecorded`/`RunEnded`.
    Not non-additive; a run recorded before has none and reports its end from
    `cause`/`exit_code`/`detail`.
D4. A one-shot's STOP is a command its hosting thread follows on its own run
    stream (`StopRequested`, which the run already records), so `OneShots`
    keeps no table of stop handles and the P4 rows reach zero as ruled.
    Alternative (smaller, reviewable): keep the stop-handle table, reword its
    allow row to `(pattern 3, P5)`.
D5. `WatchSession`'s "watched" count stays in memory until P5 records
    watch-opened/closed (row 5 stays); only the blocking iterator and its
    Condvar wait go.

### Implementation plan (units, in order; each green, one commit)

U0 held-projection: `Held::position()` and `async changed(since)` (tokio
   `watch` of the fold count); a model's per-stream next-sequence map readable
   (`Held::position_of(stream)`). Keeps `watch`/`watch_into` until U4/U5
   migrate. Deletes nothing yet.
U1 wire (additive, D2/D3) and `daemon-application::tail`: `RunLog` real
   (adapter in `ctxloom-daemon`: `ReadStore::read` of the run stream folded
   into `RunEvent`s by one function, doorbell = the store's `CommitSignal`),
   `RunTail`. Green: tests 1-5. The hidden `test watch-run` lands with it
   (`ctxloom-daemon::store_tests`).
U2 daemon-api freshness: `Hosting::fresh` is replaced by a `Fresh` port,
   `up_to(stream heads)`, backed by `Held::changed` of the read's projection
   (index, board, pending) against the store head of the streams the read
   names; a list read waits on the domain's `covers` heads. Deletes
   `Hosting::fresh`, `FRESH_WAIT`, serve.rs `done`, `round_done`, `started`
   round counting, the loop's `wake.notify_one` for reads. All
   `hosting.fresh().await` sites (runs, trust, top, watch, hand_off, destroy,
   server) call `Fresh`. Green: tests 6, 10. G3 row removed: serve.rs `done`.
U3 `WatchRun`/`GetRun` (hosted one-shots and terminals): `OneShots` and
   `Terminals` stop holding events; both serve from `RunTail`; the hosting
   thread records notices and end on the stream (D3) instead of `Told::done`
   building a list; stop follows the stream (D4). Deletes `Watch`
   (one_shot and terminal), `Entry`, `State.events`, `ended`, `ENDED_KEPT`,
   `changed`. Green: tests 9 (half), 13, 14. G3 rows removed: one_shot.rs
   `table`, `ended`, `changed`; terminal.rs `changed`.
U4 `WatchSession` and `WatchTop`: async streams (`impl Stream`, built on
   tokio-stream if already in the lock, else a small poll-fn over `Held::
   changed` and a `tokio::time::interval` keepalive); `TopWatch`'s 100/400/1500
   ms looks become timer arms of the same select. Deletes `SessionWatch`'s
   iterator and Condvar wait, `TopStream` iterator and `stopper`, the
   `spawn_blocking` pumps in daemon-api-grpc for these two. Green: tests 7
   (half), 8 (half), 10.
U5 `WatchLibrary`: the checkout fold's per-tree sequence is the position; the
   stream is `LibraryChange`s from `from_position`. Deletes `Wake`,
   `library_checkout::Wake`, the poll closure, the Notify bridge in the grpc
   edge, `Held::watch`/`watch_into` and their std channels. Green: tests 7, 8,
   11 complete.
U6 CLAUDE.md and allow file: the paragraphs on `WatchRun`, `WatchSession`,
   `WatchTop`, `WatchLibrary`, `Hosting::fresh`, the one-shot table, the
   terminal table, and the G3 counts (11 debt -> 8 after P3, 3 after P4: orders `locks`, watches `changed`, serve `tell`; P4's five
   rows go: one_shot `table`/`ended`/`changed`, terminal `changed`, serve
   `done`). Green: test 12 and the whole spec.

### Files P3's branch (spec/p3-launch-spec, slot-3) also touches

Source files both change: `daemon-application/src/daemon.rs`, `adopt.rs`
(P3 U5; P4 U2 loses the loop's round wake there), `daemon-api/src/caller.rs`,
`hand_off.rs`, `library_reads.rs` (P3 U5; P4 U2/U5 change their
`fresh()`/`Wake` use), `daemon-api/src/approvals.rs` (P3 U6; P4 U2),
`runs-application/src/facts.rs` and `domain/runs/src/aggregate.rs` and
`proto/ctxloom/runs/v1/runs.proto` (P3 U1 adds `answer`; P4 D3 adds `notices`
and the `RunEnded` diagnostic fields: adjacent additive fields, field numbers
must be chosen after P3's 17/6 are merged), `ctxloom-daemon/src/places.rs`.
Files P3 will touch when it is implemented that this red spec leaves alone
but U3 rewrites: `daemon-application/src/one_shot.rs` and `terminal.rs` (P3
U5/U6 delete the `Reaction` and the terminal `table`/`ended`; "the table
remains for P4" in P3 U6): MERGE ORDER: P3 first, then P4 U3 on top. P4's
red spec adds only: `daemon-application/src/{lib.rs, tail.rs, tail.test.rs,
Cargo.toml}`, `daemon-api/src/watch.test.rs`, bin `src/{watches_tail.test.rs,
gherkin_watches.test.rs, main.test.rs, gherkin.test.rs,
gherkin_features.test.rs}`, `features/cli/watches.feature`. Textual conflicts
to expect: the three one-line `mod`/list entries in `main.test.rs`,
`gherkin.test.rs`, `gherkin_features.test.rs` (P3 adds `launch_spec` beside
P4's `watches`); `scripts/handoff-allow.txt` (P3 U10 and P4 U6 delete
different rows). `Cargo.lock`/`Cargo.toml` of the workspace: P4 adds none
(daemon-application's dev tokio features only).

### Open questions for the owner

1. D1: stream read (recommended) or a `run-events` projector?
2. D4: may the one-shot's stop follow the stream in P4 (zero rows, larger
   unit), or is the stop-handle table relabelled `(pattern 3, P5)`?
3. D3: are the additive `RunEnded` diagnostic fields acceptable on the runs
   domain, or does the end's diagnostic live on a separate fact?
4. Is an ordered commit counter on angzarr's `Watch` wanted (optional; makes
   list-read freshness one comparison)?
5. `WatchTop`'s detail (P3: "top's DETAIL is specified on P3") reads session
   timelines; U4 keeps its snapshot-then-changes shape. Confirm the position
   it resumes from is the timeline's `seq`.

## P5 liveness, control and wake as facts: red spec and implementation plan (2026-11-26, branch spec/p5-leases)

Pattern 3 of this note, built after P3 (the launch spec) and P4 (watches that
tail streams; a frontend's follow of its run is P4's `WatchRun`). The owner
authorized P3 to P5 unreviewed for tonight and ruled "Liveness: LEASES, in P5".
Every fork below is taken with the recommended option and listed again in
"Open questions". Spec only: the commits add wire (additive), skeletons that
record and send nothing, and red tests; nothing in the old lock and file path
is changed or removed.

### What P5 replaces (read in code at origin/main ae90d75c6)

OS file locks other processes PROBE, as liveness:
- a run's own lock `<home>/.ctxloom/runs/<run>.lock` (`RunLockFiles`,
  `RunLocks::{hold_run, probe}`, journaled as `RunEnqueued.launcher_lock`),
  held by the enqueuer until the runner's start is recorded: a run owed a
  runner whose lock reads free is `launch-orphaned`;
- a session's lock `<session dir>/session.lock` (`LockFiles`,
  `SessionLock`, `RunLocks::session`), held by the run from the mint to its
  end: a STARTED run whose lock reads free is `runner-lost`; a session's
  state, `session remove`'s refusal and `sessions-session-running` read it;
- the frontends' locks `<home>/.ctxloom/frontends/<pid>.lock`
  (`FrontendLocks::live`): how `ctxloom shutdown` and a drain find live TUIs.
Both judged by `run_launcher::Sweeper` (start-up and each launcher step) and
the adoption (`daemon-application` `adopt.rs`).

Files as COMMANDS: `<pid>.stop` (`FrontendLocks::ask_to_stop`, a frontend
polls every 200 ms) and `<pid>.notice` (`FrontendNotice`: text, `stop_at`).

In-memory state that is a fact in disguise: `SessionWatches` (open
`WatchSession` calls; "wakeable" is read from it: row 5); the pumps' channel
(`serve.rs` `tell`, N9: a hosted child's observations); `Orders.locks` (the
run's own lock handed to the launcher).

### The design

THE LEASE (runs domain, on the run's stream; additive wire, in the branch).
- Facts: `RecordLeaseTaken{holder, ttl_seconds}`, `RecordLeaseRenewed{holder}`,
  `RecordLeaseReleased{holder}`, `RecordLeaseGraced{}`; events `LeaseTaken`,
  `LeaseRenewed{ttl_seconds}` (the lease's own, decided by the aggregate, never
  restated by the holder: no duplication), `LeaseReleased`, `LeaseGraced`.
- `RunState.lease: Option<Lease{holder, ttl_seconds, expires}>`. A take
  replaces any lease (the last take holds: the hand-over daemon -> frontend, or
  daemon -> the daemon that re-hosts); a renewal or release by anyone but the
  holder, on no lease, or on an ended run, records nothing (a renewal after the
  lapse cannot revive a run).
- EXPIRY IS THE SCHEDULER'S ALARM, as the approvals' is: `ArmsLeaseExpiry`
  (runs -> scheduler) arms `run-lease:<run root>` at the recorded instant of a
  take, renewal or grace plus the lease's time (re-arming moves the alarm: the
  earlier instant is never reached) and cancels it on release and on the run's
  end; `DeliverToRuns` (`scheduler::delivery!`) hands the run
  `RecordAlarmReached`, which the aggregate re-checks (live, its alarm, the
  instant it armed) before it records `RunEnded` with `detail "lease expired"`:
  RUNNER_LOSS for a run whose runner started, LAUNCH_ORPHANED for one still
  owed a runner. One more `core_link::ALARM_CONSUMERS` entry, resumed at start
  (an alarm that came due while no daemon ran fires once, late: see GRACE).
  No separate `LeaseExpired` event: the end is the record. The judging clock is
  the store's `recorded_at`, one clock (the daemon's); a holder's own clock is
  never consulted.
- WHO HOLDS: a terminal run: the daemon takes it at the enqueue (`daemon:<pid>`,
  the launch phase) and the frontend takes over with its start report
  (`frontend:<pid>`), renewing every `renew_every(ttl)` (`run-ports`, a third
  of the time) beside its `WatchRun` follow, releasing with its exit report. A
  hosted one-shot or child: the daemon (`daemon:<pid>`), renewed each round at
  that cadence, released at the run's end. Default lease `LEASE_SECONDS` 30;
  `CTXLOOM_TEST_LEASE_SECONDS` (test-support) sets it, passed to the daemon a
  client spawns.
- RENEWALS ARE DELIVERED OR DROPPED, NEVER HELD: a renewal sits in no hold
  (`fact-spool`): flushed late it would extend a lease on stale evidence.
  A take and a release may be held as every capture fact is.
- GRACE AND ADOPTION. The daemon that starts holds `daemon.lock`, which proves
  every previous daemon dead (the one lock that stays a file lock: the daemon,
  not a run). So at its start, from `pending-launches`' `Leases::open`: a lease
  held by `daemon:*` (another) is ended at once (`RecordRunnerLost` /
  `RecordLaunchOrphaned`, which stay, now keyed to that proof); a lease held by
  a `frontend:*` gets `RecordLeaseGraced` (one more period from the start), so
  a TUI that was alive while no daemon served can renew to this daemon; one
  that cannot lapses after the grace. This is the adoption, and the sweep, with
  no probe of any file.
- THE SESSION'S STATE needs no lock: it is its open incarnation
  (`IncarnationOwed` without `IncarnationEnded`, already on its own stream),
  ended by the run's end, which a lapse records. `session remove`'s refusal
  and `--even-if-live` read that state.

CONTROL AS COMMANDS the runner follows.
- A frontend is stopped by `runs.RequestStop` (exists: `StopRequested`) and
  told by a new command `NotifyHolder{text, stop_at}` -> `HolderNotified`, both
  on its run's stream, which it follows (P4's tail). Sent by `ctxloom shutdown`
  and the drain for each OPEN LEASE whose holder is `frontend:*`
  (`Leases::open` through an additive daemon RPC): no `<pid>.stop`,
  `<pid>.notice`, `frontends/<pid>.lock`.
- Drain, restart and a one-shot's stop are already commands or the daemon's own
  state (`RestartOwed` on the session stream; P4 D4's `StopRequested`; the drain
  flag is the daemon's runner state, not a hand-off between components).

WAKE AS FACTS.
- `RecordWatchOpened{watcher}` / `RecordWatchClosed{watcher, cause}` on the
  SESSION stream (additive); `SessionState.watchers`; `wake::wakeable` is the
  session's `wakeable` (what `supported` offers a wake on). The daemon's edge
  records opened when a `WatchSession` is served and closed when its stream
  ends (the existing `stopper`); a started daemon closes what the one before it
  left open (`cause daemon-start`), since a watch's stream died with its
  daemon.
- A primary's wake is a COMMAND IT FOLLOWS, not a poke from the daemon: the
  daemon's policy issues `IssueWake` (exists, journaled) when a wake is pending
  and the session is wakeable; the ctxloom MCP server, the runner of the
  terminal edge, follows the session's stream (P4's tail), sees `WakeIssued`
  and posts it on its engine's own messaging socket. That last hop is a foreign
  process's input (claude's socket, undocumented) and stays a socket write by
  the runner; nothing of the daemon's is handed over in memory (`SessionWatches`
  and the `SessionSignal` publication go).

PUMPS. A hosted child's observations (`serve.rs` `tell`, N9) are recorded as
facts by the pump as it hears them, keyed, through `core.edge()`; the channel
and its draining step in the loop go.

THE OWNER CHANNEL, folded in (`spec/owner-channel`, merged into this branch
with its rulings unchanged). Overlaps P5 and is built on it: the child's
question is `MessageSent` (the one messaging system, owner 2026-11-24, later
ruling) with a reply id; a question STEERS a hosted owner through the existing
steer; a primary takes a steer at its next tool call (the post-tool hook pulls,
as the prompt hook does); `owner_ask_timeout` is an alarm consumer
(`question-expiry`) exactly as the lease's; "unwatched primary" (Q9) is
`!wakeable`. The 33 scenarios of `child_channel.feature` are still the draft
shape (`owner_ask`, `child_answer`, `QuestionAsked`...) and are to be reworked
around the one messaging system before they go green (U10): NOT done in this
spec (see Deferrals).

### What replaces each lock guarantee

| Guarantee the file lock gave | Replacement | Cost, stated |
|---|---|---|
| A run owed a runner whose launcher died is found orphaned | the launch-phase lease (daemon's, then the frontend's): the alarm ends it LAUNCH_ORPHANED | noticed within the lease's time, not at once |
| A started run whose owner died is found lost (the lock dies with the process, kernel-guaranteed, any crash) | its lease lapses: the alarm ends it RUNNER_LOSS | a dead holder is noticed within `ttl` (30 s), not instantly; a daemon that was down notices one `ttl` after its start (grace) where the start-up sweep ended it at once |
| A hung or stopped holder keeps its lock | the lease lapses (nothing renews it): scenario 1 freezes the frontend, lock still held | a gain: a lock cannot tell "alive" from "stalled" |
| At most one runner of a session (`sessions-session-running`, at once or refused) | the aggregate: `ResumeSession` is refused while an incarnation is open (exists); `session.lock` goes | a resume right after a crash waits for the lapse (the refusal says when) |
| A session reads live only while its run is | its open incarnation, closed by the run's end (lapse included) | after a crash it reads live until the lapse |
| `session remove` refuses a live session; Windows refuses to rename a directory with the lock open (D18, `sessions-session-lock-held`) | the same refusal from the incarnation state; no lock file is in the directory, so D18's lock-held refusal and `RemovalEvidence.blocking_lock` go; an engine's own open file still fails the rename step as it does (retried) | none beyond the above |
| Windows, macOS, containers: the platform `file-lock` crate | none needed: no platform-specific path, no pid, no NFS/advisory-lock caveat | the lease needs the daemon's scheduler running; with no daemon nothing expires (a daemon's start grants and then judges) |
| `ctxloom shutdown` finds live TUIs with no daemon | `Leases::open` read by a daemon; OPEN QUESTION 1 (a TUI has no way to hear a command while no daemon serves) | see open question |
| One daemon per user | UNCHANGED: `daemon.lock` stays a file lock (a daemon, not a run), and is the proof the previous daemon is dead | |
| Mutual exclusion over one held-facts file between processes | UNCHANGED: `fact-spool`'s append and flush locks | |

### The red set (each fails today; none on a compile error)

Domain and read models (skeletons record nothing):
1. `runs` `lease.test.rs` (12 red): a take on a live run records and folds; a
   take replaces and the old holder's renewal records nothing; renewals record
   the lease's own time, by another holder or none nothing; a release cancels
   and a later renewal revives nothing; a grace by the lease's own time; the
   alarm ends a STARTED run RUNNER_LOSS and an OWED one LAUNCH_ORPHANED,
   once; an alarm of a renewed, released or another lease, or after the run's
   own end, ends nothing; the policy arms at recording + ttl, moves on
   renewal/grace, cancels on release and end. Replaces the sweep's probes
   (`RunLocks::probe`, `RunLocks::session`).
2. `sessions` `wake.test.rs` (3 red, 2 guards): a watch opened is recorded and
   the session wakeable; twice by one watcher is one; wakeable until the last
   closes; a close with none open records nothing. Replaces `SessionWatches`.
3. `pending-launches` `leases.test.rs` (3 red): `Leases::open` lists a taken
   lease with holder, time and whether the runner started; renewal/grace keep
   it; release and the run's end close it; a purge forgets it. Replaces the
   lock scans (`FrontendLocks::live`, the adoption's probes).
4. `run-ports` `lease.test.rs` (3 red): `renew_every` is a third of the time,
   never zero, a third renewal falls inside the lease.
5. `runs-application` `user_gate.test.rs` (1 red, 1 guard): the user may take,
   renew and release a lease as facts and never grant the grace.
6. `ctxloom-daemon` `scheduling.test.rs` `mod leases` (3 red): through the
   daemon's core with production's alarm consumers and a fake clock, a lease
   nobody renews ends its run RUNNER_LOSS at its time and not a moment before;
   a renewal moves the alarm; a release cancels it.
Structural (`bin/ctxloom/src/leases_structure.test.rs`, 9 red, 1 guard): no
frontend stopped or told through a file; no frontend found by a lock file;
no run judged by a probe (`locks.rs`, `Sweeper`, `LockProbe` gone); no session
or run held by a lock file (`lock_path`, `SessionLock`, `RunLockFiles`,
`launcher_lock` reserved); the runs' lease is an alarm consumer of the core; no
watch counted in memory; no channel buffering a child's observations; the
frontend renews at `renew_every` and the test lease time reaches the daemon;
the allow file holds no P5 row. Guard: `daemon.lock` stays a file lock.
Acceptance (`features/cli/leases.feature`, steps `gherkin_leases.test.rs`, 7
scenarios, all red on the record): a frontend frozen with its locks held ends
its run RUNNER_LOSS "lease expired"; an orderly end releases before it ends;
a restarted daemon grants a grace and the live frontend renews to it; a drain
tells a frontend then stops it as commands in that order; a watch opened is
recorded and makes the session wakeable; a watch that ends is recorded and the
session no longer wakeable; a daemon that starts closes the watches the one
before it left open.
Owner channel: `child_channel.feature` and its tool texts, merged unchanged
(red, undefined steps).

Not red-testable here, said plainly: that a killed holder lapses within the
real 30 s (the scenarios set the lease to 3 s; a unit test of the cadence is
(4)); the grace's start-up pass (it is `Daemon::start_up`, whose fakes are P3's
to churn: the scenario "grants a grace" is its test); a pump recording facts
(the structural test holds the channel's absence; its behaviour needs the loop
under U9); a no-daemon `ctxloom shutdown` (open question 1 first).

### Implementation plan (units, in order; each green, one commit)

U1 runs domain: aggregate decides and folds the lease (`apply` gains the page's
   `recorded_at`; `Lease.expires`), `ArmsLeaseExpiry`/`DeliverToRuns` armed,
   registered in `core_link::ALARM_CONSUMERS`; `user_allowlist` admits the three
   facts. Green: red set 1, 5, 6. Deletes: nothing.
U2 sessions domain: `watch_opened`/`watch_closed` decide, `SessionState.watchers`
   folded, `wakeable`. Green: red set 2.
U3 `pending-launches`: `Leases` folded (and registered in the daemon's `Folds`
   beside the board); `record.rs` rows carry `detail`, `holder`, `cause` for the
   new events. Green: red set 3.
U4 holders: `run-ports` `renew_every` and the test time passed to the daemon
   (`daemon_env`); the daemon takes, renews each round and releases the leases
   of runs it hosts and takes the launch-phase lease at a terminal run's
   enqueue; the frontend takes over, renews beside its follow and releases with
   its exit report. Deletes: `Frontend.run_lock`, `Frontend.locks`/the session
   lock in `run-application`; `RunLocks::hold_run` and its callers
   (`oneshot.rs`, `frontend.rs`, the launcher's `Orders.locks`); proto: reserve
   `launcher_lock` on `EnqueueRun` and `RunEnqueued` (NOT additive: see Open
   questions 2). Allow row removed: `orders.rs locks` (or its P3 stand-in).
U5 start-up: `Daemon::start_up` ends a dead daemon's runs by its proof of
   `daemon.lock`, grants frontends' leases their grace, closes the previous
   daemon's watches. Deletes: `Sweeper`, `RunLocks::{probe, session}`,
   `LockProbe`, `run-ports/src/locks.rs`, `adopt.rs`'s lock reads and
   `Releases` plumbing the sweep fed; `liveness`'s `RunLockFiles`, `LockFiles`;
   `session-ports` `lock_path`, `SessionLock`, `Liveness`. Session state read
   from the incarnation, `SessionStates` and `blocking_lock` (D18) removed
   (a domain field removal: Open question 2).
U6 control: `NotifyHolder` / `HolderNotified` on runs; the daemon sends stop
   and notice to open frontend leases (additive RPC); `ctxloom shutdown` and
   the SIGTERM drain use it; the frontend acts on what it follows. Deletes:
   the whole of `liveness/src/frontends.rs` (`FrontendLocks`, `FrontendNotice`,
   `FrontendHeld`), `watch_for_stop`'s polling, `shutdown.rs`'s scan. Green:
   structural 1, 2 and the drain scenario.
U7 watches and wake: the edge records opened/closed; `supported` reads
   `wakeable`; the MCP server follows the session stream and posts on
   `WakeIssued`. Deletes: `SessionWatches` (`watches.rs`), `SessionSignal`
   publication, `Round.watchers`. Allow row removed: `watches.rs changed`.
U8 pumps: the pump records each observation as a fact keyed by its id; the
   loop no longer drains a channel. Allow row removed: `serve.rs tell`.
U9 owner channel on the one messaging system: rework `child_channel.feature`
   (33 scenarios, draft on branch `spec/owner-channel`, whose tool texts are
   obsolete) and its tool texts to `send` with `in_reply_to`;
   `owner_ask_timeout` as a second alarm consumer; then green.
   Owner rulings (2026-11-24 Q1, Q4, Q8 still hold; 2026-11-30 below):
   - A child may INFORM and WAKE its parent, never STEER it (steer stays the
     owner's, `sessions::message_sent`). STRIKES 2026-11-24 Q3 ("a question
     steers a hosted owner") and with it the post-tool steer for a primary.
   - The blocking ask (`message_ask`: send to the parent, wait for a reply
     `in_reply_to` it, up to `engines.<e>.owner_ask_timeout`, default 10m)
     reaches the owner as a WAKE: an idle owner starts a turn, a busy one
     takes it at its next turn. Accepted cost: the child may wait out the
     owner's turn, bounded by the timeout.
   - A person answers with `session send <harp> <urgency> <text>
     --in-reply-to <id>` (additive flag); `session show` marks a message
     awaiting a reply. No `session questions`/`session answer` noun, no
     project-wide listing (accepted cost: a question is found from its
     session).
   - ONE size cap on every send, `message_send` and `session send` alike:
     8,000 characters, refused up front with a typed refusal (shorten it, or
     write a file and send its path); no unread-count limit.
   - Gap to close: a hosted child's fed turn does not carry `in_reply_to`.
U10 CLAUDE.md: the locks paragraph ("The locks a run is judged by"), adoption,
   the sweep, DRAIN, SHUTDOWN, the terminal wake and the G3 counts rewritten;
   `handoff-allow.txt` holds runner state only; test-support (`test-hold-alarms`
   already holds the scheduler: the lapse scenarios use the lease time instead).

### Hand-off allow rows that go (scripts/handoff-allow.txt)

- `run-launcher/src/orders.rs | locks: Mutex<BTreeMap` (P5; U4) — or P3's
  stand-in type if P3 keeps one (P3 open question 3).
- `daemon-application/src/watches.rs | changed: Condvar` (row 5; U7).
- `ctxloom-daemon/src/serve.rs | tell: Mutex<Sender<(String, ChildObservation)>>`
  (N9; U8).
After P3 (orders `placed`, terminal `table`/`ended`), P4 (one-shot `table`/
`ended`/`changed`, terminal `changed`, serve `done`) and these, the file holds
the runner-state rows only (`say`, `lock_path`, doctor's closures, clock,
`SAID`, foreign recording store, fakes). `terminal.rs lock_path` goes with
`session_ports::lock_path` (U5).

### Files P3 and P4 also touch (merge order: P3, then P4, then P5)

- `crates/core/domain/runs` (`aggregate.rs`, `state.rs`, `lib.rs`) and
  `proto/ctxloom/runs/v1/runs.proto`: P3 adds `spec = 17`, `answer = 6`; P4 D3
  adds `RunEnded` diagnostic fields; P5 adds four facts and four events in the
  fact/event regions and reserves `launcher_lock`: choose field numbers after
  theirs merge (mine add no field to an existing message).
- `proto/ctxloom/sessions/v1/daemon.proto` (P3 adds fields 10-13 to
  `LaunchChild`/`ChildLaunched`; P5 adds two facts and two events in their
  regions) and `sessions.proto` (`watchers = 32`).
- `crates/core/domain/sessions` (`aggregate.rs`, `state.rs`, `lib.rs`,
  `wake.rs`): P3 adds fields to the child launch only.
- `pending-launches` `lib.rs`/`lib.test.rs` (P3's `launchable`, spec, mint and
  loadout folds): P5 adds `mod leases;` and `pub use`, and its own file;
  its test literal `RunEnqueued {..}` needs P3's `spec: None`.
- `run-launcher` (`orders.rs` deleted by P3; `launcher.rs` `Sweeper` by U5),
  `run-application` (`frontend.rs`, `one_shot.rs`: P3 U3/U4, P4 U3; P5 U4),
  `daemon-application` (`daemon.rs`, `adopt.rs`, `terminal.rs`, `one_shot.rs`,
  `watches.rs`: P3 U5, P4 U3/U4, P5 U5/U7/U8), `daemon-api` (`watch.rs`,
  `caller.rs`, `server.rs`, `reactions.rs`: P4 U2/U4/U5, P5 U6/U7),
  `ctxloom-daemon` (`serve.rs`, `core_link.rs`, `hosted_terminals.rs`,
  `record.rs`: P3 U9 and P4 U2 edit serve.rs and record.rs; P5 U1/U3/U5-U8),
  `ctxloom-wiring` `daemon/{files,shutdown,mod}.rs` and `frontend.rs`
  (P3 U5, P2's split already moved them).
- Test lists: `main.test.rs`, `gherkin.test.rs`, `gherkin_features.test.rs`
  each gain one line here (P3 `launch_spec`, P4 `watches` beside); this branch
  adds `mod leases_structure`, `mod leases`, feature `leases`.
  `gherkin_daemon.test.rs` gains two `pub(super)` accessors at its end.
- `scripts/handoff-allow.txt`: three rows deleted here, others by P3/P4.

### Open questions for the owner

1. `ctxloom shutdown` with no daemon serving: the live TUIs are leases in the
   store, which only a daemon opens, and a TUI hears commands only through a
   daemon. Recommended: shutdown starts the (new) daemon, reads the open frontend
   leases, sends the stop and notice commands and stops the daemon (a TUI with
   no daemon starts one on its next report already). Alternatives: keep one
   discovery-only file per frontend (a file again, against the ruling), or let a
   TUI with no daemon be left to its human. The spec does not decide it; one
   scenario is added once it is ruled.
2. NON-ADDITIVE proto removals the implementation needs (hard migrate, as slice
   2's reserved fields): `launcher_lock` on `EnqueueRun`/`RunEnqueued`, and
   `blocking_lock` in `RemovalEvidence` with the `LOCK_HELD` refusal reason.
   Reserving is wire-compatible (old events still decode) but is a removal;
   needs the owner's go, at U4/U5, not in this spec.
3. Lease time and the store's growth: 30 s with a renewal every 10 s is about
   8,600 `LeaseRenewed` events a day for one always-open TUI, plus an alarm
   re-arm event on the scheduler stream each (unmeasured; the store grows
   without bound, ruling 90). Options: a longer default (60/20 or 120/40), or
   renew only while something else is happening. Recommended 60 s / 20 s until
   measured.
4. Frontends and hosted runs with no daemon: nothing expires while no daemon
   runs (no scheduler); the grace after a start is the compensation. Accepted
   as above; say if a shorter detection for a stalled TUI matters more.
5. The holder's identity string (`frontend:<pid>`) is compared, never probed;
   confirm it may carry a pid (it is not trusted for anything).

### Deferrals (surfaced, not filed)

- The owner channel's 33 scenarios are merged as drafted, not reworked to the
  one-messaging-system shape (the later ruling): the rework is U9, because it
  depends on P5's watch/wake facts and `wakeable`.
- A scenario for `ctxloom shutdown` with no daemon (open question 1).
- `record.rs` rows for the new events beyond `type` (the scenarios assert
  `detail`, `cause` on the end): added with U3, as its test-support half.
- A real kill (SIGKILL of a frontend) lapse scenario at the 30 s default:
  too slow for a gate; the 3 s scenarios and the cadence test stand for it.

## OWNER RULINGS 2026-11-27 (relayed by the coordinator, verbatim where quoted)
- **SEALING:**
  - Verbatim: "the sealed needs to live and be initialized by the client code (ioc). it'll pass in the seal secret. the seal can be kept in .env".
  - angzarr-sealed is constructed and injected by the consuming code, ctxloom's composition, through constructor injection.
  - The seal secret is passed in, not created or discovered by angzarr. ctxloom keeps that secret in a `.env`.
  - Open for the architecture follow-up:
    - which `.env` (the daemon home's, the project's, or the account's);
    - the variable's name;
    - who reads it (the daemon alone, or every client that seals);
    - first-run initialization when none exists;
    - rotation through the KeySet.
- **FILE BYTES:** update library_changes.feature, and CLAUDE.md's "nothing holds a file's text", to the file-content ruling: the stream holds a library file's bytes, and its secret fields are sealed.
- **DISTILL (Q4):** option (a). A recorded `purpose` on LaunchSpec marks a distill run at the enqueue.
- **OwedContexts:**
  - Verbatim: "owedcontexts is an aggregate, is it not? It can reuse parts of read models if need be".
  - So it is the write side: its decision is an aggregate's, on its own folded state. It reuses the read models' pure fold functions and value types, and holds no read-model handle (rule 5).
  - It stops reading SessionIndexes and LibraryCheckouts inside its handler.
- **SEAL SECRET, clarified:**
  - Verbatim: "secret in env, .env is how we're going to populate it".
  - The seal secret is a process environment variable that ctxloom's composition reads and injects. A `.env` loaded by whoever starts ctxloom populates it, and ctxloom reads no file for it.
  - Consequence: the detached daemon's spawn environment (`daemon_env`) is an allow-list, so it must pass that variable on explicitly.
  - Open: the variable's name, and what a daemon does when it is unset (refuse to seal, or refuse to start).
- **P5 RULINGS (owner, 2026-11-27):**
  - **Q1:** with no daemon serving, `ctxloom shutdown` STARTS one to record the stop and notice commands, then drains it.
  - **Q2:** go at units 4 and 5: RESERVE EnqueueRun/RunEnqueued.launcher_lock, and REMOVE RemovalEvidence.blocking_lock. A hard migrate.
  - **Q3:** a lease of 60 s, renewed every 20 s, until measured.
  - **Q4:** renewals are delivered or dropped, never held in the fact-spool.
- **P4 RULINGS (owner, 2026-11-27):**
  - **D1:** RunLog reads the run's own stream, with the stream sequence as the resume token. Tailing one stream is not a list read.
  - **D4:** the one-shot's stop follows its own run stream (StopRequested), and the stop-handle table is deleted. P4's rows end at zero.
  - **D3:** additive `code`, `args` and `refusals` on RunEnded, and `notices` on TurnCompletedRecorded and RunEnded.
  - **Q4:** no commit counter on angzarr's Watch.
  - **Q5:** WatchTop resumes from the timeline's `seq`.

### P4 plan revised for the rulings (2026-11-27, branch spec/p4-watches, merged with main 55f731551)

Main moved: daemon-api split into server, client and contract (ctxloom-compose
above them), `daemon-api-grpc` at `crates/adapters/serving/`, the purge flavour
landed. The red spec follows (structural test paths updated); the units below
replace the earlier D1 to D5 and the unit list where they differ.

- D1 (ruled): `RunLog` reads the run's OWN stream, the stream sequence the
  resume token. No `run-events` projector. CLAUDE.md's general flow says so
  (tailing one stream is not a list read), already written in the branch.
- D2 (additive wire, as proposed): `WatchRunRequest.from_position`,
  `RunEvent.position`; the session and library watches likewise
  (`WatchSessionRequest.from_position`, `SessionSignal.position`,
  `WatchLibraryRequest.from_position`, `LibraryChange.sequence`'s existing tree
  sequence as its position).
- D3 (ruled, additive): `RunEnded.code`, `.args`, `.refusals` and
  `.notices`; `TurnCompletedRecorded.notices`. A run recorded before reports
  its end from `cause`/`exit_code`/`detail`. The runs aggregate's behaviour
  tests (a command's `notices`/`code` land on the event) are written at U1,
  after P3 lands, because they extend the commands P3 adds `answer` and `spec`
  to; the red spec holds the wire fields (structural test) now.
- D4 (ruled): a one-shot's stop follows its run stream (`StopRequested`):
  `daemon_application::stop_requested` (skeleton, red tests) resolves for the
  hosting thread, which then asks its engine to stop. `OneShotControl`,
  `OneShots::{stop, stop_all, unstopped}` and the handle table are deleted;
  `hosting()` and `live()` come from the board's started-and-not-ended runs.
  No allow row of one_shot.rs remains (structural test), none relabelled P5.
- Q4 (ruled): no angzarr change, no ordered commit counter. List-read
  freshness waits on the domain's per-stream heads.
- Q5 (ruled): `WatchTop` resumes a session's log from the timeline's `seq`:
  `WatchTopRequest.log_from_seq` (additive).

Units (order unchanged; U1 now also adds the D2/D3 wire fields and waits for
P3's U1 for the aggregate's tests):
U0 held-projection position and async `changed`; U1 wire + `RunLog` over the
run's stream + `RunTail` + `stop_requested` + hidden `test watch-run`; U2
freshness port replacing `Hosting::fresh` (server.rs in daemon-api); U3
`WatchRun`/`GetRun` from the stream, the one-shot and terminal tables and
the stop-handle table deleted; U4 `WatchSession` and `WatchTop` as async
streams; U5 `WatchLibrary`; U6 CLAUDE.md paragraphs, allow file to its three
remaining rows (P3's `locks`, P5's watches `changed` and serve `tell`).

Red set now (additions to the earlier list): `test_a_stop_is_followed_from_the_run_stream_when_it_is_recorded`,
`test_a_stop_already_recorded_is_found_by_a_follower_that_starts_late`
(daemon-application tail tests); `test_no_one_shot_stop_is_a_handle_in_a_table`,
`test_the_handoff_allow_file_names_no_one_shot_row`,
`test_the_wire_carries_the_end_the_notices_and_the_positions_a_tail_needs`
(watches_tail). `test_a_stop_follower_of_a_run_that_ended_unstopped_ends_with_none`
is green on the skeleton on purpose (the rule a real follower must keep).
- **OwedContexts design (owner, 2026-11-27, follow-up):**
  - The SESSION aggregate decides. It folds its loadout and handed positions, and receives an additive fact `RecordLibraryChanged{tree, sequence, paths}`, recording the owed event on its own state. Keys and behaviour are unchanged.
  - Routing: OwedContexts folds its own tree→sessions index from the loadout events and sends the fact only to those sessions.

### P5 plan amended by the owner's rulings (2026-11-27; branch spec/p5-leases)

- Q1 SETTLED: with no daemon serving, `ctxloom shutdown` STARTS one to record
  the stop and notice commands, then drains it. Replaces "open question 1".
  Scenario added: "A shutdown with no daemon serving starts one, which records
  the stop as a command" (leases.feature, red: today the stop is a file).
- Q2 SETTLED: units 4 and 5 go: `launcher_lock` RESERVED on `EnqueueRun` and
  `RunEnqueued`, `RemovalEvidence.blocking_lock` (projects.proto) REMOVED and
  the `LOCK_HELD` refusal with it; a hard migrate. Structural tests:
  `test_no_session_or_run_is_held_by_a_lock_file` (launcher_lock),
  `test_no_removal_evidence_names_a_blocking_lock` (new).
- Q3 SETTLED: lease 60 s, renewed every 20 s, until measured:
  `run_ports::LEASE_SECONDS` is 60, `renew_every(60)` is 20 s (test updated;
  it stays red until `renew_every` is built). The store-growth estimate falls
  to about 4,300 renewals a day for one always-open TUI.
- Q4 SETTLED: a renewal is delivered or dropped, never held. Structural test
  `test_a_lease_renewal_is_never_held` (red: `runs-application` `hold.rs` does
  not name `RecordLeaseRenewed`; the exemption is built in U4).
- Merge with origin/main 55f731551 (ctxloom-compose, daemon-api split into
  server/client/contract, the purge flavour): structural-test paths moved to
  `crates/root/compose/ctxloom-compose/src/{frontend.rs,daemon/files.rs,
  daemon/mod.rs}`; the plan's file lists read compose for wiring's `frontend.rs`
  and `daemon/{files,mod}.rs`. The destroy-path text of unit 5 (blocking_lock,
  `sessions-session-lock-held`) now lives behind the `purge` feature.
- Merge order P3, P4, P5; P5 is spec only and unimplemented.
