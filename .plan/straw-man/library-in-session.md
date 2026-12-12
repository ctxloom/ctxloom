# Library in session: attacking three claims (snapshot 495e59a93)

Source: scratchpad/src. Tags: VERIFIED = read in code; INFERRED = reasoned from code/doc, not traced end to end.

A fact that matters to the whole redesign: **the library has no git oids.** The content id is the SHA-256 of a file's bytes (`library_tree::content_id`; `ctxloom_ports::scan` doc: "The library is git-free"; `content_fs::operations::content_id`). VERIFIED. Read "oid" below as "content id".

---

## Claim 1: hooks fire often enough on every run kind to carry owed context. Verdict: PARTLY

**Delivery path today (the only one).**
- Owed context reaches an LLM only through `daemon_api::hook_context::Api::deliver_hook_context`, then `daemon_api::reactions::Api::redeliver_context` and `Api::collect`, then `AgentFeed::hand_context`. VERIFIED.
- Nothing else reads `owed_positions`/`owed_bundles`/`owed_paths` or sends `RecordContextRedelivered`. Grep shows `reactions.rs` as the only sender. VERIFIED.
- There is no turn-feed path for owed context. `AgentFeed::send` in `engine_claude::child::Control` writes only messages. VERIFIED.

**Which hook events carry it.**
- `setup_application::hooks::Setup::execute_hook` calls the daemon on two branches only:
  - `turn_start`, through `prompt_delivery` → `carried`;
  - `post_tool`, through `carried`, after the skill-mates line.

  VERIFIED.
- The engine must also say yes. `engine_claude::drive::Claude::carries_context` returns `matches!(hook, "UserPromptSubmit" | "PostToolUse")`. VERIFIED.

**Which runs register those hooks.**
- `engine_claude::hooks::HOME_EVENTS` (interactive primary) and `CHILD_EVENTS` (daemon-hosted child, `claude -p` stream-json) both include `turn_start`. Neither includes `post_tool`. VERIFIED.
- `PostToolUse` is registered only by the package's own callback, `library_application::package` `("post_tool", "skill-mates", "skill")`. It is rewritten by `surface_ports::Hook::installed_as` to `hook claude-code execute PostToolUse`, and `matcher_of("skill")` = `"Skill"` narrows it. VERIFIED.
- **So owed context arrives only at a user/turn prompt, or after a Skill tool call.** A long autonomous turn (primary or child) that calls no Skill gets nothing until its next prompt. VERIFIED (registration); INFERRED (runtime cadence).
- Primary: UserPromptSubmit fires only when the human types or a wake line is posted. VERIFIED (`hooks_wake` doc).
- Daemon child: one long-lived process (`engine_claude::child` doc). UserPromptSubmit per fed turn. VERIFIED for registration. INFERRED that claude fires it for stream-json user messages.
- The child's hook knows its session: `run_ports::SESSION_VARIABLE` is on `drive::ENV_ALLOWLIST`, and `DaemonHookContexts::caller` needs it. VERIFIED.
- One-shots (user `run -p`, titler, distill; `run_application::one_shot`):
  - one turn, so the single UserPromptSubmit fires before any change can matter;
  - titler and distill are `no_context: true` (`daemon_api::titles`, `daemon_api::distill`);
  - they still `record_loadout`, with no bundles.

  Nothing is owed in practice. VERIFIED (no_context, record_loadout). INFERRED (irrelevance).

**Run kinds with no hook delivery.**
- **opencode (and mock): never.** `run_ports::Engine::feed` defaults to `NoFeed`, and only `engine_claude::drive::Claude` overrides `feed`. So `carries_context` is false and the session "stays owed" forever. VERIFIED.
- Context delivered without a hook: only at launch or relaunch. A new incarnation's prepared `ctxloom-context.md` (`--append-system-prompt-file`) goes with a new `RecordLoadout`. VERIFIED.

**Effect on the redesign.**
- The redesign does not lose cadence. Today's path is slower: a hook's `session_trees` observation is recorded, `OwedContexts` tells it on the next daemon round, and it is collected at a **later** hook (`redeliver_context` comment: "collected at a later hook"). VERIFIED.
- A hook-time compare delivers at the same hook that observes the change.
- The cadence gap (no PostToolUse except Skill, no opencode feed) is the same in both designs.

---

## Claim 2: only owed-context needs library tree positions. Verdict: HOLDS (with one caveat)

| Consumer | What it uses | Can a content id replace it? |
|---|---|---|
| `sessions` domain: `TreePosition` in `RecordLoadout.covered` / `LoadoutRecorded`, `RecordLibraryChanged{tree,sequence,recorded}`, `ContextOwed.sequence`, `RecordContextRedelivered.covered/cause`; keys `owed_key` (`tree@seq`), `redelivery_key` (UUIDv5 of `positions_text`); `context::owes` | sequences, plus `loaded_at` for an empty `covered` | Yes. Record path→content id of the files assembled; owes = current ids ≠ recorded; key the redelivery by a hash of the id set. VERIFIED (use) / INFERRED (replacement) |
| `session_index` `owed_positions`, `cover`, owed list | sequences | Yes (goes with the above). VERIFIED |
| `daemon_application::positions::positions` (child launch `covered`, `Daemon::positions_of`) | `Library.resources[*].sequence`, `baseline_sequence` | Yes: the ids of what was assembled. This is the ONLY reader of `resources.sequence` and `baseline_sequence` (grep). VERIFIED |
| `daemon_application::owed::OwedContexts` | library events, sequences, recorded instants | Deleted by the redesign. VERIFIED |
| `library_checkout` log (`Recorded.at`, `.sequence`), `since`/`gapped`, `daemon_api::reactions::LibraryTail` (`WatchLibrary`) | read-model place `at` (not a stream sequence); `sequence` passed through as data | Needs a change feed, not positions. The **only client is `ctxloom test watch-library`** (`ctxloom_wiring::daemon::watch`, test-support). VERIFIED |
| Etags (`Library::etag_at`, `library_tree::etag_of`) | content ids only | Already id-based. VERIFIED |
| Intent retry: `library_checkout::intent` / `Observations::known` (used by `library_writes::write_planned`, `carry_out`, `clean`, `init`, `deps_writes`), `export` | request_id → intent/end | Not a position. It needs a durable request log (see claim 3). VERIFIED |
| `run_application::settings_log` | `user-settings` stream sequence; only borrows `library_tree::content_id` | Not library. VERIFIED |
| Run specs / `runs` domain / `run_launcher::record` | no library position (grep) | n/a. VERIFIED |
| `reclaim_application` | no library use at all (grep for library/checkout is empty); the notes' "reclaim_application::held" is about capture holds | n/a; the notes were wrong. VERIFIED |
| `ctxloom_daemon::library_events` (test-support) | reads library streams | test only. VERIFIED |

**Caveat.** Library events carry file **bytes**: `RecordTreeListed.contents` / `FileContent`, with MCP secrets sealed (`library_api::observe::contents_of`). The only reader is the test command `library_events`. VERIFIED. Dropping the aggregate drops this content history; no product reader depends on it.

---

## Claim 3: oid-check + swap under a per-tree lock in the daemon covers every write path. Verdict: PARTLY

**What already exists.**
- The CAS is **already** a check-then-swap under a lock, in `content_fs::operations::TreeOperations`:
  - `replace`: sidecar lock per path (`lock_path` under `state/`), re-hash, `found == new_oid` → Done (idempotent retry), `found != base_oid` → `Stale`;
  - `trash` / `move_path`: `changed_since(bases)` under the lock; "missing source + slot/target exists" → Done;
  - `create_dir`: NOREPLACE rename → `Exists`.

  VERIFIED.
- The aggregate's `fresh`/`fresh_under` re-check is against the *record* (`Library.dirty`, `listing_at`). That is a weaker, earlier duplicate of the filesystem check. VERIFIED.
- The lock is **per path**, not per tree. A multi-step plan is not atomic across paths. VERIFIED.

| Write path | What the aggregate adds beyond the fs CAS | Does a lock + id check reproduce it? |
|---|---|---|
| `library_writes::carry_out` / `make_step` (replace, create, trash, move) | `ChangeIntended` recorded before the op; `RecordStepDone` after; `OneChangePerCall` (`one_file`), `BuiltinReadOnly`, `PlanRejected` from evidence | CAS: yes (already there). `one_file`, builtin, plan-rejected: pure checks, movable to the app. VERIFIED |
| Retry by request_id (`answered_before`: Done → answer the etag; Superseded → `PlanStale`; Failed → error; Pending → resume at `done`) | AIP-155 idempotency: needs a durable request_id → outcome record | **No.** Lock + id gives convergence for replace/trash/move (the fs ops are idempotent), but `create_dir` retried after success → `Exists` refusal. A Done write whose path was edited since cannot be told from a new conflicting write, and "Failed before" is lost. Needs some durable request journal (could be on-disk under `state/`). VERIFIED (behaviour) / INFERRED (gap) |
| Multi-step `RunSequence` (`deps_writes` pull/upgrade, `clean`, `bundle move`, foreign writers) | intent lists every step; resume "from the first step not done" on retry (T28) | Partly. Idempotent fs ops let a retry re-run from step 0; `Purge` and `Create` steps are not idempotent this way. No resume at daemon start either way: resume is the client's retry (VERIFIED: no at-start resume; `carry_out` takes `pending` only from `known`). |
| Supersession (`LibraryAggregate::superseded` / `overtakes` → `IntentSuperseded`) | a pending intent whose step an outside edit overtook makes its retry refused stale | Reproduced by the fs CAS at retry time (stale base). The only loss is the explicit "superseded" answer. INFERRED |
| Step attribution (`attributed` → `StepApplied` vs `TreeObserved` external) | tells ctxloom's own writes from outside edits, for `WatchLibrary` `Cause::Intended` | Only a test client consumes it (claim 2). VERIFIED |
| Purge (`Observations::purge_due` → `PurgeTrash` → `purge_slot` → `RecordStepDone`) | `trashed: request_id → {trashed_at, kept}` drives the 7-day keep; `SlotNotDue`/`NoSuchSlot` | Needs `trashed_at` from somewhere: slot mtime, or a file under the slot. Not a lock concern. INFERRED |
| Foreign writers (`daemon_api::foreign::foreign_step`, `deps_writes` foreign steps) | `base_oid` is **empty** and `Operation::Outside` has no base, so there is NO CAS on foreign files today; the aggregate only lists them (`Intent.foreign`, `Library.foreign`, which nothing but the snapshot reads) | Nothing to reproduce beyond resume. VERIFIED |
| `init` (`TreeInstalled`), export (`BundleExported`, retry by `export(request_id)`) | request_id idempotency | Same as the retry row. VERIFIED |

**Writers outside the daemon.**
- No client sends library commands. No crate outside daemon-api / library-api uses `command_book`, `listing_book` or `step_book`. VERIFIED.
- But the user gate still admits every library command and fact from a user-bearer client (`runs_application::user_gate::user_allowlist`, "Step 10a U0"). That is a dead allowance. VERIFIED.
- `setup_application::config_write` (`util config-write`) writes foreign JSON in-process. It is not the library. VERIFIED.
- Outside writers the aggregate only *reconciles*, never guards: the user's editor, an agent's Edit tool on `.ctxloom/content/...`, git branch switches and checkouts. They arrive as `RecordTreeListed` → `TreeObserved` external. INFERRED (from `observe` design).
- A lock taken by the daemon cannot exclude these writers. Today's design doesn't exclude them either: only the fs re-hash catches them.

---

## 4. Library as part of the project aggregate (`sessions::projects::ProjectAggregate`)

**(a) Trees per project.**
- One per **checkout directory**: `projects/{p}/checkouts/{c}/library`.
- `{c}` is a harp minted into `<checkout>/.ctxloom/state/checkout` at the tree's first read (`ctxloom_compose::checkout`, `library_tree::name`).
- `/state` is git-ignored, so "a git worktree of a project, or a clone, is a checkout of its own". VERIFIED (doc + code).
- This includes per-session worktrees under the ctxloom home (`isolation_ports::session_worktrees`). VERIFIED (`ctxloom_daemon::places::LibraryTrees::trees`).
- A session does **not** record its checkout harp. It records `project_id` and `project_dir`. Its trees are derived at the time of asking from `project_dir` plus the session's worktrees directory read from disk (`LibraryTrees::trees`). VERIFIED.
- Children's launch `covered` takes **every** checkout tree of the project plus home (`Daemon::positions_of` prefix `projects/{harp}/checkouts/`). VERIFIED.
- Different branches in two worktrees hold different library content: the library files (`content/bundles/v2`, `config.yaml`, `remotes.yaml`, `lock.yaml`) are tracked, only `/state` is ignored. INFERRED.
- **A project-level aggregate would still have to key every path by checkout**, i.e. hold N trees.

**(b) User library.**
- `users/me/library` is rooted on the home's own checkout harp (the UUIDv5 of `users/me/checkouts/{c}/library`), so each `CTXLOOM_DATA_DIR` is its own stream. VERIFIED (`library_tree::name` doc).
- A candidate account stream exists: `user_settings` `users/me/settings` (`SETTINGS_NAME`, `settings_root`), one per store. VERIFIED.
- But it is keyed per store, not per home directory. Two homes on one store would collide unless the home harp is kept as a key inside it. INFERRED.

**(c) Write volume.**
- Every library RPC scans the trees (stat memo). Hooks rescan at most every 300 s (`HOOK_TRUST_SECONDS`).
- A `RecordTreeListed` is sent **only when the scan differs** from the held listing (`observe::listed_as_held`), and is deduped by key (`listing_key`). VERIFIED.
- Each write adds `ChangeIntended` plus a `StepApplied` per step (and `TreeObserved` when attributed late). Purges add `PurgeTrash` and a step done. VERIFIED.
- Project stream today:
  - `NameProject` once;
  - `RegisterProject` on each `resolve_project` (deck, init, session client), usually emitting nothing;
  - `RecordSealKeySeen` occasionally;
  - about 5 events per session removal.

  VERIFIED (callers).
- So library events would become the bulk of the project stream: by file-change frequency, not RPC frequency. INFERRED.
- They also carry file bytes, which bloats the project aggregate's fold. Snapshots exist (`Snapshots`). INFERRED.

**(d) What the project stream carries, and conflicts.**
- Contents (`sessions::projects`):
  - identity: `ProjectNamed`, `ProjectRegistered{root, git_common_dir, root_commit}`, `ProjectIdentityAdopted`, `ProjectIdMoved`;
  - `SealKeySeen`;
  - the session-removal saga (`SessionRemovalIntended`, `RemovalStepDone`).

  VERIFIED.
- No rule conflicts. But one stream means per-stream optimistic concurrency serializes:
  - writes in *different* checkouts;
  - writes against the removal saga and the seal-key facts.

  INFERRED.
- Root mismatch:
  - project root = `project_id_root(project_id)`;
  - tree root = UUIDv5 of the tree name (which carries the project **harp**);
  - harp → id needs the `project-names` claim.

  VERIFIED.
- `ProjectRegistered.root` is a single root, while a project has N checkouts. VERIFIED.

**(e) Lifting stored streams.**
- Upcasting is per payload, at read time, on the same stream: "The store is never rewritten" (`sessions::upcast` doc; tidemark registries behind angzarr `Upcaster`). It cannot move events to another root. VERIFIED (doc). INFERRED (that it is per stream).
- Lifting needs either:
  - the project aggregate (or a read model) to read the old `library` streams; or
  - a one-time copy using the existing `store_migrations` pattern: write keyed facts, then the `migration:<name>` marker; a half-done run re-runs as DUPLICATEs. VERIFIED (the pattern exists; `AGENT_LAUNCH_MIGRATION`, `FEED_BUFFER_MIGRATION`).
- Either way, merging N per-checkout streams renumbers sequences. That breaks every stored `tree@sequence` in sessions (`covered`, `owed_key`, `redelivery_key`), unless those move to content ids first (claim 2). INFERRED.
