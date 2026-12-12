# Runner I/O and hosted duties: design (revised after the Captain's answers, round 8)

For the Captain's review. Design only. Read against the integrated worktree `ctxloom--straw-man` (branch `straw-man`, tip 8067d0165). Marks: **V** = read in code, **I** = inferred. Symbols are `crate: Symbol`.

## Rulings applied (Captain)

Round 1 (first draft):
- **Q1, ids only.** The library stream carries content ids and commit ids, never bytes (§3).
- **Q3, no daemon I/O.** The I/O port at the edge, on the machine whose files it touches, is a **station**. Hooks, CLI and runners are each their own thing with their own credential and scope; "runner" is not overloaded (§1).
- **Q4, home footprint:** read, plus a small predefined write set with no ask; any other home write is a `RequestGrant` ask (§5).

Round 2 (this revision):
- **D-layout.** `~/.ctxloom/library/` is the home library repo root (§4).
- **D-secrets.** MCP secret values live in an untracked overlay `library/secrets/`, mode 0600; committed files hold only references (§4).
- **D-janitor.** Owed file work is done by a **janitor**, not lazily and not by the daemon. It "may be the same setup as the sessionless runner for CLI work": here it is one duty of the site station (§1).
- **D-launch-plan.** The child's own runner station plans its launch (§3, row 5).
- **D-home-set.** The predefined home write set is C1 only (a distill run's own target); the scratch candidates are dropped (§5).
- **NEW, replaces the hooks-only credential question:** a long-lived **site station** serves every hook and is the janitor (the CLI does its own I/O, D-cli-fallback). Hooks become thin local clients with no credential of their own (§1, §7). Recommended shape, alternatives and costs are in §7.

Round 4:
- **D-tls-scope.** An endpoint bound ONLY to loopback and never exported (the site station's, the hook sink's) uses a token with a challenge-response handshake and no TLS. The daemon's endpoint KEEPS TLS (container bridges, a future remote machine). This is an AMENDMENT to the hook sink's "https only" rulings 35 to 37: those rulings stand for any endpoint that leaves the machine or the process's own loopback, and are lifted only for a loopback-only, never-exported endpoint (§7.4).
- **D-mount-owner.** The site that holds the bytes owns a bind-mounted checkout; the container's runner reaches it by the mount, and the owning site's janitor releases it even after the container is gone (§7.1, §7.6).
- D-site itself is REOPENED by the Captain for measurement: see `aggregate-measure.md`. §7.1 and §7.2 stand as the working design until that is settled.

Round 5:
- **Locations (Captain 2026-12-12, REPLACES the earlier L2 answer, which was asked on a misleading description):** the session holds its locations and sends them to the run; the run starts there and records where it started (`last_location` reads that). The session is NOT location-free. A resume on another site will be a session command that changes the location.
- **D-site shape, provisional: D.** The aggregate is a small `station` aggregate keyed by a plain site id and holding only the attachment (epoch, holder, ttl, credentials). No `SiteRegistered`; kind and parent ride on `StationAttached` for the `site-index`. "Site" stays a plain id on checkouts, runs, trees and owed items (`aggregate-measure.md` §3, §7). §7.1 and S8 are read with this adjustment.
- **Condition: concurrent stations.** A CLI may be called and live alongside a runner. Factored in at §7.10; the measured analysis and decider sketches are `aggregate-measure.md` §9.

Round 6:
- **D-pending-paths.** The library-tree aggregate refuses a write to a path that a pending intent covers, with an age bound after which the intent is superseded (§7.10; `aggregate-measure.md` §9.2).
- **D-cli-fallback (corrected).** The CLI may do library I/O in its own process WITHOUT the station, whether or not one is attached. Library reads and writes only, ordered by the aggregate; janitor and hook duties stay unreachable through the crate rule and the gate. The earlier bounded-wait and refusal behaviour is dropped.

Round 7 (this revision):
- **D-cli-observe.** The CLI writes library files directly and then records what changed as OBSERVATION facts (the external-edit path), with no intent command first. The aggregate does not decide CLI writes. Accepted cost: a CLI write can race a runner's pending intent on the same path, and the runner's step then fails at the file compare-and-swap and replans. It works with the daemon down, because the facts spool. D-pending-paths still serialises the intent-based writers (§1, §7.10, `aggregate-measure.md` §9).

Correction carried from the first draft: the daemon logic never read library content from the projection. `library_checkout: LibraryCheckout` "holds no content" (V, its header), and `LoadedFile`, the loadout and `sessions: owed_by_content` are ids already (V). The bytes in the stream (`FileContent`) have ONE reader in the daemon, the event printer `ctxloom-daemon: library_events` (V). What the daemon reads from FILES is the list in §2.

## 0. The shape

1. Every file the library, a session or a run owns is read and written by a **station** on the machine that holds it. The daemon does no file I/O for them; it keeps only its own state (V: `<home>/daemon/`, the store, keys). Where something still seems to need daemon I/O it is an open question, not an assumption.
2. A station never decides a change. The `library-tree` aggregate decides, by content id (V: `PlanStale`). The station plans on its checkout, sends the command, performs the step, commits, and records the outcome.
3. Logic that needs a file's content gets it as **evidence supplied by a station and judged by ids** against what the library stream recorded. No logic reads bytes.
4. A run's credential carries a recorded footprint granted at enqueue (D-scope). Work a station does for a run is bounded by THAT run's footprint, whoever the station is.
5. `Daemon.hosted` is retired; each field becomes a recorded fact, command or rule.
6. Two kinds of station on a machine: the **runner station** (one per run, hosts an agent) and the **site station** (one per site, hosts no agent). They share one layer and nothing else. A **site** is a small aggregate naming a filesystem domain; it holds the one live station attachment. Hooks are thin clients of the site station. The CLI is a third kind of station, in process and short-lived: it uses the shared layer's file-step and observe half and never needs the site station.

## 1. Stations

**Definition.** A *station* is a process on the machine whose files it touches. It performs file I/O for recorded work and records what it did, through the daemon's coordinator, under its own credential. It never opens the store (rule 4, one writer) and never decides.

| | Runner station | Site station (new) |
|---|---|---|
| Is | The run's long-lived client, hosting one agent engine | A long-lived, site-scoped maintenance process, hosting no agent. `ctxloom station`. Runner-like, not a runner. |
| Scope | One run | One **site**: a host's ctxloom home, a container, or a remote machine, each with its own station beside its files |
| Credential | Run `Attach`, the run's holder key (V: `CredentialKind`) | The site's `Attach` key, issued on attachment and revoked on lapse or takeover (§7.1); the same holder mechanism as a run's (§7.2) |
| Footprint | The run's recorded footprint (§5) | None of its own: work for a run is bounded by THAT run's footprint ("acting for", §7.2); janitor and CLI work are bounded by the site's own paths and the human's authority |
| Duties | Agent hosting, feed and turn streams, lease, outage grace, checkout placement and release, the run's own library writes and distill write | **Janitor** (owed file work) and **hook service** (every hook of the machine) |
| Clients | the daemon, over Attach/Turn | hook processes, over loopback TCP with a capability token (§7.4) |

**Shared layer (new crate `library-station`, extracted from `daemon-api`):**
- the write pipeline: plan, intend, perform one step, re-observe, record (V: today `daemon-api: library_writes`, `foreign`, `deps_writes`);
- tree observation (scan, content ids), the `LibraryVcs` port (§4) and `Operations`;
- a `Recording` port: how a station sends a fact or a command, over the runner protocol's `Record`/`Send` (V: `runner_writes`) or the site station's own client of the daemon API.

**Not shared, runner only** (`runner-core`, V): `Engine`, `Link`, `LaunchContext`, restart policy, outage, the Turn stream, agent hosting. **Not shared, site station only:** the loopback endpoint and tokens, the janitor's owed-work feed, hook assembly. A dependency check keeps `library-station` free of both.

**The CLI station (D-cli-fallback, D-cli-observe).** A `ctxloom` command that touches the library is a station of its own kind: one process, short-lived, on the machine whose files it touches, holding the user bearer. It does library I/O in its own process, whether or not a site station is attached, and never routes through or waits for the site station. It uses only the shared layer's **file-step and observe half** (below). It still sends non-library commands (sessions, trust) straight to the daemon under the user bearer, as today (V: `user_allowlist`).

**The write pipeline has two halves.**
- **Intent half** (runners only): plan on the checkout, send the command (`ReplaceFile{base_oid}` and the others), the aggregate decides (`PlanStale`, D-pending-paths), perform the step, re-observe, `RecordStepDone`.
- **File-step and observe half** (the CLI): plan on the files (the use case over its recording ports: refusals such as built-in read-only live here, in the application, not in the aggregate, V: `Evidence.builtin` was application-supplied), perform the file step through `Operations::operate` (its compare-and-swap is the CLI's own staleness check, V), commit if ctxloom owns the repo, then scan and record the result as an observation fact. There is no intent and no `RecordStepDone`. Because nothing is asked of the aggregate first, the CLI needs no daemon to write, and its etag is the content id it computed itself (V: etags are content ids).

**Which facts the CLI may record, and how each is keyed** (idempotency: the spool stores the finished fact with its key, so a resend is a DUPLICATE; V: the external id is the key, as for `obs:` and `listed:`):
| Fact | When | Key |
|---|---|---|
| `RecordTreeListed` (V: a full listing of the tree, diffed by the aggregate; "records nothing when they match") | after any write, and by a read's observe step | `listed:{tree}:cli:{invocation}:{H(sorted listing)}`: the existing key chains on `base_cause`, which an offline CLI cannot read, and a content-only key would collapse A to B to A; a per-invocation id keeps writes distinct and a resend identical |
| `RecordTreeObserved` | after the CLI committed in a repo ctxloom owns (the home library): `head_before`, `head_after` | the existing `obs:` key with the CLI's last known cause |
| `RecordTrashed{request_id, paths}` (new, additive) | the CLI moved paths into `state/trash/<id>/`, outside the pathspec the listing sees | `trashed:{tree}:{invocation}` |
| `RecordSlotPurged{request_id}` (new, additive) | the CLI purged a slot | `purged:{tree}:{request_id}` |
| `RecordTreeInstalled`, `RecordBundleExported` (V: existing facts) | a deps install or a bundle export | their existing keys, `request_id` = the invocation id |
**Ordering of a late fact.** A listing is absolute, so a late older one (a spool resent after a newer listing was recorded) would regress the folded ids until the next read corrects it (V: `observation()` keeps a change unless the record already holds its oid; `stale` is used only for baselines). So `RecordTreeListed` gains an additive `scanned_at` (the scan's start, as evidence, never read from a clock inside `decide`) and the state a `last_scanned_at`; an older listing records nothing (I). Facts also carry `by{invocation, verb}` for the audit trail `ChangeIntended.verb` gave (additive).
**Rule 6.** Nothing here feeds an LLM. The path from a CLI observation to a session's context is a chain of keyed facts and policies (observation, `RecordContentChanged`, `ContentOwed`, `PendingHanded`, the engine feed, V: W8b and rule 6): a spool resend is a DUPLICATE at the first hop and goes no further; a fact delayed by an outage produces ONE new delivery at the time it is recorded, decided by the session, never a replay.
**When the daemon is down.** The CLI writes the files, appends the finished facts to a **library spool** (the existing `fact-spool`, a file keyed by tree rather than session, V: `~/.ctxloom/held/<session>.held` is the session precedent), and exits. The next CLI command that reaches the daemon drains it under the flush lock, and the site station drains it at attach; both are safe together because every entry is keyed. This is a shared spool, not the exclusive hook spool of §7.
**Where it commits.** Only where ctxloom owns the repository: the home library (`~/.ctxloom/library`, D-layout). A project tree's CLI edit is left as a working-tree change and observed, as a human's edit is; ctxloom does not commit onto the user's project branch (I; open Q1).

## 2. Inventory: file I/O the daemon or host does today

"Daemon" = daemon-application, daemon-api, ctxloom-daemon (V: all in the daemon process).

| # | Site | What it does today | New owner |
|---|---|---|---|
| 1 | `daemon-api: library_writes` (`Api::write_planned`), `foreign`, `deps_writes`; `ctxloom_ports::Operations::operate` | Observes, plans, intends, performs the file step, re-observes, records, for CLI requests under the user bearer. (V) | **CLI station** (file-step and observe half) for CLI writes; **runner station** (intent half) for a run's writes. Same extracted layer. |
| 2 | `daemon-api: library_reads`, `setup_reads`, `ctxloom-daemon: places` (`Libraries`, `Wiring`) | The daemon opens the library "as a process at the caller's directory" and answers `show`, `list`, `doctor`, `init prompt`. (V: `library_reads` header) | **CLI station** reads the files in its own process. The daemon serves only recorded state (etags from the projection). |
| 3 | `library_api: observe`, `TreeScanner` (`LibraryScanner::scan/content_ids/read_files`), `listing_book`, `sealed_server` | Scans, hashes, READS BYTES, seals MCP secrets, records `RecordTreeListed{contents}`. (V) | Scan and ids: **the station on that tree**. Byte reading and sealing: **deleted** (Q1). |
| 4 | `CheckoutHarps` (`<tree>/state/checkout`) | Mints a checkout harp on disk. (V) | The station on that tree. |
| 5 | `Operations::purge_slot`, `sweep_staging`, trash sweep | Deletes trash and staging. (V port) | **Janitor** (site station), driven by recorded owed-work facts. |
| 6 | Distill write: `HostedDistilling`, `DistillWrites`, `Api::write_distilled` | The daemon writes the distilled file at the run's end. (V) | **The distill run's runner station**, in its checkout. All three deleted. |
| 7 | Loadout: `LoadoutSource` / `CheckoutLoadouts`, `Daemon::record_loadout`, `Daemon::snapshot_of`, `Api::rerecord_loadout` | Computes ids from the projection (not files); rebuilds the loadout after a redelivery. (V) | **The station that assembled** records what it read (section 3). |
| 8 | Launch planning: `ChildPlans::plan`, `ctxloom-daemon: child_plan_typed`, `child_library`, `Daemon::plan_child` / `child_spec` | The daemon opens the child's project library from files and dry-runs the plan (agent, profiles, context, permissions, MCP). (V) | **The child's runner station plans** and records the plan as evidence (section 3, row 5; D-launch-plan). |
| 9 | Output roots: `Daemon::output_of`, `child_output_root` | Opens the project's config files for `output_dir`, stamps it on the child's mint. (V) | **Evidence from a station** (section 3, row 4). |
| 10 | Container images: `ctxloom-daemon: containers` (`ChildProjectImages::settings`) | Reads the project's config to resolve image settings. (V) | Same as row 8: the child's runner station. |
| 11 | Checkouts and worktrees: `Placed`, `Hosted.checkout`, `Daemon::let_go`, `isolation_ports::Workspaces`, `LostCheckouts`, `isolation-application: worktrees` | The daemon places the checkout before spawning the runner and releases it at exit; a start-up sweep releases lost ones. (V) | **Runner station** places and releases. Orphans: the janitor. |
| 12 | Session home: `ChildHomes::records` (`SessionDirs`), `run_launcher: set_up_home`, `set_up_launch` | Prepares the session directory at launch. (V) | Runner station. |
| 13 | Session locks: `ChildHomes::hold_session`, `leave_session_lock`, `liveness: LockFiles`, readers via `Liveness::lock_state` | An OS lock held for a hosted child's life. (V) | Session aggregate's one-open-run rule + the run record (section 6). |
| 14 | Transcripts and capture: `daemon-application: Recorder{transcripts}`, hook spool `fact-spool` | `Recorder` reads transcripts for daemon-hosted engines; hooks spool facts they could not deliver. (V) | Hook spool: owned by the site station once hooks go through it (§7). `Recorder` disappears with the last daemon-hosted engine. |
| 15 | Project markers: `.ctxloom/project`, legacy `.project-id` via taskloom's registry in `project_dirs`, `Wiring::recorded_project` | The daemon resolves a project by reading markers. (V) | The enqueuing station reads the marker and records project harp plus the marker's content id as grant evidence. `remint` is a site-station verb. |
| 16 | `project_move`, `places: home_tree` | Reads locks and project dirs; returns the whole ctxloom home as the home tree. (V) | site station; `home_tree` moves with the layout (section 4). |
| 17 | `<home>/daemon/tls-identity`, `key_files`, the store | Daemon-private. | Stays. |

## 3. Ids only (Q1): where each reader gets its input

Options: **(a)** recorded evidence on a command or fact, supplied by a station from its own files; **(b)** a station read API; **(c)** logic that needs only ids. The judging rule for (a): the evidence carries the ids of the files it was computed from, and the daemon, gate or policy compares them with the ids the library stream last recorded. A mismatch is refused `evidence-stale`; the station re-observes and retries (the `PlanStale` pattern, V).

| # | Reader today | Input after | Class |
|---|---|---|---|
| 1 | Loadout (`LoadoutSource`, `record_loadout`) | Already ids (V: `LoadedFile{tree, path, content_id}`). The producer changes: the station that assembled records what it actually read (section 7). | (c) + (a) |
| 2 | `sessions: owed_by_content` | Unchanged. It compares the fact's `changed` ids with the loadout's ids (V). | (c) |
| 3 | Library change announcement (`tree_announce`, `viewers_fanout`) | Unchanged: paths and ids (V: `LibraryCheckout` carries "a thin notice. Never content"). | (c) |
| 4 | Output root from `config.yaml` | `output_dir` rides the `LaunchChild` / mint command as evidence, computed by the station from its `config.yaml`, with that file's id. The gate keeps overwriting evidential fields; this one it now judges by id instead of recomputing. | (a) |
| 5 | Launch plan (`plan_child`: agent, profiles, context, permissions, MCP, image settings) | The plan's outputs ride the enqueue as evidence with the ids of every file it read; the trust verdict stays the daemon's (V: trust index, not files). The child's own runner station plans (D-launch-plan): the daemon enqueues it with no spec, and the runner records the spec before the engine starts. | (a) |
| 6 | `library events` printer (the one byte reader, V) | Prints ids and commit ids. A `--content` flag asks the site station to read the revision from the VCS (`git show <commit>:<path>`). | (b) |
| 7 | Etag a client sends back | Unchanged: the content id the projection holds (V: `LibraryCheckout::etag`). | (c) |
| 8 | The station's own `base_oid` | Read from its file, judged by the aggregate against its folded id (V). | (a) |
| 9 | A station needs to know what the daemon recorded for its tree (to reconcile) | New runner/CLI read: `TreeState{tree}` returns the projection's `{path → id, head}` (V: `LibraryCheckouts::tree`). | (b) |

**Events whose shape changes** (all additive-or-reserved on `ctxloom.library.v1`):
- `RecordTreeListed.contents` (field 6) and `TreeObserved.contents` (field 9): removed, field numbers `reserved`. The `FileContent` and `SealedField` messages go with them.
- `StepApplied` and `TreeObserved` gain `commit` (the revision id the change was made as, or the revision observed); `RecordStepDone` carries it.
- `RunEnqueued` / `RecordLoadout`: the evidence block of rows 4 and 5 (additive on `ctxloom.runs.v1`). `Grant.footprint` (section 5).

**Upcast impact.** The persisted-shape rule applies on straw-man even though data is wiped at go-live (V: PROGRESS; CLAUDE "Stored data"). `library-tree` has no upcaster registry (V: only `sessions: upcast`). Ship one in `library-tree`: it lifts a pre-change `RecordTreeListed` / `TreeObserved` by dropping `contents`, with a test that reads an old-shape event. The `library-checkout` projection is derived data: a clearing migration, no upcaster. The sealing that existed only for recorded MCP bytes (`sealed_server`, `holds_secrets`) is deleted with `contents_of`.

## 4. The version-control seam and the layout (D-vcs, Q2)

### Port
`LibraryVcs` in `core/ports` beside `Operations` and `LibraryScanner`; adapter in `adapters/driven` over `git-cli` and `worktree-git`. By behaviour:
- **open**: a working checkout of a tree at a base revision for a station; re-enter the same run's checkout on a re-host.
- **list**: path → content id (ctxloom's SHA-256, never git's).
- **commit**: record chosen paths as ONE change with the request id and run as metadata (git trailers `Ctxloom-Request`, `Ctxloom-Run`); returns the revision id.
- **integrate**: for a tree shared by several runs (the home library), fast-forward the canonical branch to the revision; `Integrated(head)`, `Conflict(paths)` or `Unreachable`.
- **advance**, **diff**, **show(revision, path)**, **release** (WIP-safe, never forced).

### Which repositories ctxloom commits in, and how (coordinator decision 2026-12-12, from the S1 review; the Captain may overrule)
- **Ownership is positive.** `commit` records a revision only in a repository that ctxloom itself initialised and MARKED as its own when it did so (the D-layout `~/.ctxloom/library/`, from S6). A repository the human made, even one rooted exactly at a tree, is never committed into. Without the mark, no commit is recorded, the step's `commit` is empty and the write is unchanged.
- **In an owned repository only**, a commit skips the human's hooks (`--no-verify` with an empty `core.hooksPath`, so post-commit and global hooks are skipped too) and is unsigned (`commit.gpgsign=false`). Why: the commits are machine bookkeeping of changes the aggregate has already recorded, and a hook or a signing prompt would stall a write the daemon has already decided. The human's own repositories never see these flags, because ctxloom never commits there.
- **A VCS failure never fails the write.** The bytes are in place and the step is recorded with an empty `commit`. The failure is logged, and S23 or the janitor owes the commit.

### Mapping one recorded change to a commit
1. The station plans on its checkout, reads `base_oid`. 2. It sends `ReplaceFile{base_oid}`; the aggregate compares with its folded id and records `ChangeIntended`. 3. It performs the step, commits, records `RecordStepDone` with the observed ids and the `commit`. 4. For the home tree it integrates and records the result; on `Conflict` it records `RecordStepFailed`.

### Conflict, with the aggregate as the one order
A command whose `base_oid` is stale is refused `PlanStale` BEFORE any write; the station advances and replans (V: the W9 retry). A VCS conflict can arise only from a change made outside ctxloom between decide and integrate; the station records `StepFailed`, resets, and the work replans. Content is never auto-merged.

### Layout: what is the home library repo
Today the home tree IS the whole ctxloom home (V: `places: home_tree` returns `self.home`, `~/.ctxloom`), with the pathspec `content/bundles/v2/**`, `config.yaml`, `remotes.yaml`, `lock.yaml` (V: `library.proto` header) picking library files out of a directory that also holds the store, keys and sessions. The live home confirms the siblings: `ctxloom.db*`, `daemon/`, `coord/`, `frontends/`, `held/`, `keys/`, `projects/`, `records/`, `runs/`, `sessions/`, `state/`, `worktrees/`.

**Recommendation: the home library repo is `~/.ctxloom/library/`.**
```
~/.ctxloom/
  library/                 <- git root. Tree name users/me/library.
    .git/  .gitignore      (ignores state/, cache/)
    config.yaml  remotes.yaml  lock.yaml
    content/bundles/v2/**
  worktrees/library/<run>  <- a run's checkout of the home library (a git worktree on branch ctxloom/<harp>)
  ctxloom.db* daemon/ coord/ frontends/ held/ keys/ projects/ records/ runs/ sessions/ state/ worktrees/   <- never in VCS
```
Excluded by construction, not by `.gitignore` discipline: the repo root has no sibling of the store, the daemon state, sessions, held spool, run checkouts or keys inside it.

**Project trees:** the project's own repo, its `.ctxloom/` (V: the tree name `projects/{p}/checkouts/{c}/library`; pathspec as above, never `sessions/`, `state/`, `cache/`). A run's checkout is the git worktree `Workspaces::prepare` already places on its own branch (V). Its library commits touch only the pathspec. They stay on that branch; reaching another checkout is the human's git merge, seen afterwards as `TreeObserved{external}`. `integrate` is therefore a home-tree operation only.

**How a container runner reaches each (I):**
- Project: the checkout is bind-mounted rw; the repo's common gitdir is mounted at the same absolute path so the worktree's `.git` pointer resolves; commits land on the run's branch.
- Home: `~/.ctxloom/library/` mounted **read-only** unless the run's resolved footprint holds a home write entry (the predefined set of §5 included), in which case the repo's `.git` is writable. A mount fixed at launch cannot grant a write mid-run, so a home-write grant a container runner may use must be in the footprint at launch; a mid-run `RequestGrant` for the home tree from a container runner is refused `needs-relaunch` (D-container-grant).
- A VM (no shared filesystem): git over a transport (the `remote-git` adapter exists, V). Not designed here; no VM runner exists.

**Costs:**
- A one-time move of `config.yaml`, `remotes.yaml`, `lock.yaml`, `content/` into `library/`: every reader of `<home>/config.yaml` changes (`child_library`, settings, init). `library migrate`, run by the site station on first start, does it.
- Commits on the user's project branches (noise in history; needs a git identity, V: `git_user` is seeded).
- MCP server files change shape (D-secrets): see "Secrets" below.
- `integrate` is ff-only, so concurrent home writers serialise through `PlanStale` retries.

### Secrets (D-secrets)
MCP server files (`mcp/<n>.yaml`) carry `env` and `headers` values (V: `holds_secrets`). The committed file keeps only references (a name per secret); the values live in `library/secrets/<server>.yaml`, mode 0600, untracked (`.gitignore`, and absent from every worktree because untracked). The station resolves references against the main `library/secrets/` directory, not a worktree. Changing the file's shape is a stored-data break: `library migrate` splits an old inline file, and the reader keeps accepting the old inline shape (upcast on read), with a test that reads it. A container receives `secrets/` read-only only when its footprint reads MCP servers. Cost: a secret is no longer versioned or portable with the library, by design; `ctxloom` must say so when a reference has no value.

## 5. The grant model (D-scope, Q4)

Recorded at enqueue on the run (aggregate `runs`, `RunEnqueued.grant`, V: `Grant` holds MCP names and permissions today). Add `footprint`:
- `trees`: `{tree name, path set, access read|write}`;
- `checkout`: the one path the runner may place;
- `project`: the harp and the marker's content id the enqueuing station read.

**Default footprint:** write on the run's own checkout tree; **read** on the home library, plus the predefined home write set below. Any other home write is an ask. The enqueuer supplies it as evidence and the daemon stamps it; a runner never supplies its own.

**Gate** (`runs-application: RunGate`, V; generalised to a holder gate in §7.2): `RunRecord` gains `footprint`, read from the run stream (V: `RunRecords::record` folds the run stream from sequence 0 each call, so a snapshot is wanted before library writes ride this gate, I). `runner_fact_urls()` and `run_allowlist()` gain the library facts and commands (user-only today, V). `owns` accepts library covers whose root is a footprint tree; `stamp` decodes the payload and refuses a path outside the tree's path set or a write on a read-only tree, using the existing `refused_if_foreign` pattern. The aggregate stays unaware of grants.

**Asking for more:** run command `RequestGrant{tree, paths, access, reason}`, an ask on the run (V: W7 asks keyed by request id, `AnswerRunAsk`, `AskExpiry`); the answer records `GrantExtended`; the gate folds the effective footprint. A home write outside the predefined set is the default case of this ask. Work the site station does for the CLI is the human's own authority and never asks.

### The predefined home write set (Q4 addition)

**Principle.** The set is how the DEFAULT footprint is populated, not a second gate. Each entry is resolved at enqueue into ordinary footprint entries (`access write`, origin `predefined:<name>`) and recorded on the run, so the gate has one rule and the record shows exactly what a run could write.

**Where it is declared.** In code, as a table `home_write_set()` in `runs-application` beside `runner_fact_urls()` (V: that function is the existing precedent for a closed, code-declared allowlist). Never in the library, in a bundle, in a profile or in `config.yaml`: a run can write those, so a run could widen its own grant by writing a file (I). Each entry is `{name, path rule, ops, bound}`:
- path rule: either a fixed prefix with identity placeholders (`{run}`, `{session}`), or EVIDENCE-BOUND, meaning the one path named by recorded evidence on the run (for example a distill run's purpose, V: `DistillDue.purpose`, `reference`, `etag`);
- ops: the library commands allowed (`ReplaceFile`, `CreateDirectory`; never `TrashPath`, `MovePath`, `RunSequence` or foreign steps unless named);
- bound: `etag-required` (a replace must carry the `base_oid`) and a change count per run.

**Who may change it.** Only a code change (a release). The human may NARROW it at run time: a `user-settings` fact (V: the per-data-directory settings domain, user bearer only) can disable an entry by name. Nothing can widen it except the `RequestGrant` ask, which is per run and recorded.

**How the gate checks it** (`RunGate::stamp`, V): the same check as any footprint tree. The path, normalised lexically (no `..`, no absolute path, no `//`), must fall under an entry's resolved prefix or equal its evidence-bound path; the op must be in the entry's list; a replace without `base_oid` is refused. What the gate cannot check is byte size, because the stream holds ids only (Q1); a size cap is enforced by the station (and by disk quota where one exists), so the gate-level guarantee is path, op and count, not volume. Symlink components are refused by the station's `Operations` (V: it re-hashes under a lock; the symlink refusal is I). The staging and trash slots an admitted step uses (`state/staging/<request_id>`, `state/trash/<request_id>`, V: the write path stages under the tree's `state/`) are part of the step, admitted only for that step's request id, not separate entries.

**Container tie.** A container runner's mounts are fixed at launch, and the predefined set is known at enqueue, so the home mount mode derives from the resolved footprint: read-only when the home has no write entry, writable `library/.git` and the entry's paths when it has one. Only a `RequestGrant` that adds a home write mid-run stays `needs-relaunch` for a container runner (§9 Q4).

**Entries.** C1 only (D-home-set): a distill run's own target, the ONE file the recorded distill request names, replace only, `etag-required`, one change per run. Risk, for the record: LLM-authored text can enter future contexts through a home bundle; bounded by the single path the human asked to distill, the etag and `RecordDistillWritten`, not by size. The per-session and per-agent scratch candidates are dropped; any later entry is a code change the Captain approves.

**What is NOT a candidate, and why.** Session records and a run's own files outside any library tree (`<home>/projects/<id>/sessions/<harp>`, `<home>/records`, `<home>/runs`, V: listed in the live home) are the runner station's own data (D-scope: its own session's and run's footprint); they never go through the library aggregate or this gate, so they need no entry.

## 6. Hosted duties, field by field (D-hosted)

`Hosted` = `{at, who, control, _session_lock, checkout, held}` (V: `daemon-application: daemon.rs`).

| Field | Recorded replacement | Acts on it | Daemon crash | Runner crash |
|---|---|---|---|---|
| `at` | None: the run root is `UUIDv5(session root, n)` (K4). | none | nothing lost | nothing lost |
| `who` | None: `RunRecord.facts.identity`, read by the gate. The runner records under its own credential. | the gate | nothing lost | nothing lost |
| `control` | Stop, close, drain and handover are only `RequestStop{cause}` on the run (V: causes `drain`, `restart`, `closed`; W4-3, W6-3). The runner station learns it from its feed (V: `Down::Close{grace, cause}`). | the runner station | A new daemon needs no table; stop and drain wait for "no live runs" on the board (V, PROGRESS). | The lease lapses; `RecordLeaseLapsed` ends the run; the session records the incarnation end and owes `rehost` or `drain` (V: `rehost`). |
| `_session_lock` | The **session aggregate's one-open-run rule**: `ResumeSession` already refuses `SessionRunning` while `open_incarnation` is set (V: `sessions: lifeline::resumed`); every other path that opens a run gets the same refusal (I). "Reads live" comes from the run record (open incarnation, live lease), not an OS lock; `worktrees` scratch ownership, `project_move` and the sweeps read it. A runner station may keep an advisory OS lock beside its checkout; it records nothing. | the session aggregate | no daemon lock to leak | the lease lapse frees the rule |
| `checkout` | Run facts `CheckoutPlaced{site, path, branch, files}` (V: `RunnerStarted.workspace` records the cwd today; `RecordRunnerStarted` gains `site`) and `CheckoutReleased{removed or left(why)}`. | the runner station (`Workspaces::prepare`, `place_files`, `remove`) | unaffected | a placed checkout with no released fact on an ended run is **owed a release**: the next runner station of that session re-enters it (V: `prepare` re-enters), otherwise the janitor (site station) releases it |
| `held` | Runner state reported on the Turn stream (`Took`, `Refused`, V) and, at exit, as `unfinished` ids on `RecordRunExited` (V: conformance-fixes decision 1). `unhold_the_refused` and the `done` key set go. | the run feed (record-first, V) | The runner resumes from its last handled sequence (V: `Hello.resume_after`); nothing is replayed to the LLM (rule 6). | Held ids were never recorded fed, so they stay pending and reach the next run as a new delivery (R-at-most-once). |
| Lease | **The run's** (W4-1): holder recorded on the run, the client self-stops, lapse measured from daemon start (V: `lease.rs`). The runner station takes and renews it; `take_lease` goes for runner children. | the runner station | a holder gets a full lease time from the daemon's start (V) | see `control` |
| Process | The runner station's, placed by the `LaunchRunner` effect (V: W5-3). | the station | survives and reattaches | ended by the lease lapse |

## 7. Sites, the site station and the hooks (D-site, D-janitor, D-hook-runner, R-clear-loadout)

### 7.0 Why hooks cost what they cost today (V: `.plan/hook-latency-2026-12-10.md`, hook-sink-grpc, `compose::daemon`)
A hook is a new process per event. It finds the daemon through a discovery file (`hook_daemon`, `hook_daemon_unprobed`) and may start the daemon itself unless it runs inside a session (`in_session`: never spawns). It dials over TLS with `CTXLOOM_ENDPOINT`, `CTXLOOM_TLS_CERT` and a bearer `CTXLOOM_BEARER`. The report finds a new TLS connection for every fact (the sink's module doc says one channel per hook PROCESS; either way at least one handshake per hook). A session's hold file turns whichever hook wins the flush lock into a flusher (H1); the report's own suggested fix is "a drain owned by one process".

### 7.1 The `site` aggregate (provisional shape D: read as the `station` aggregate, see Rulings applied)
One domain `site`, one stream per site, a small aggregate in `core/domain/site` (the sessions, runs and projects domains are the precedent, V). It owns three things and nothing else.

**Identity.** `SiteRegistered{kind: HOST | CONTAINER | REMOTE, name}`. The id is a stable root: for a host, `UUIDv5(sites/{data directory id})`, one per ctxloom data directory (K2: each data directory is its own store, V: PROGRESS); for a container, minted by its launcher at launch, with the parent site recorded; for a remote machine, minted when the human enrolls it. Registration is a keyed fact, so a second registration is a duplicate.

**The one live attachment, epoch-fenced.**
- `StationAttached{epoch, station_id, ttl}`: recorded on the station's bootstrap exchange (§7.2). `epoch` is the previous epoch plus one.
- The aggregate refuses an attach while an attachment is live (`SiteHeld`), unless it is an explicit `TakeOver` by the human (user bearer; the daemon's `LaunchStation` effect never takes over). This is the whole of "one station per site"; the station's file lock is gone.
- Renewals are unrecorded liveness (V: `liveness.rs`, "never an event"), so the stream stays bounded: the daemon's in-memory liveness records a renewal against holder `station:<site>:<epoch>`; the daemon's watch records `StationLapsed{epoch}` (keyed `site:<site>:<epoch>:lapsed`, measured from the later of expiry and daemon start, as `RecordLeaseLapsed` is, V) when the holder is silent past its ttl. `StationReleased{epoch}` is the station's clean exit.
- A lapse or a takeover records `StationCredentialRevoked{epoch}`; a station whose renewal is refused for a stale epoch stops itself (the W4-1 self-stop, V: PROGRESS).

**The station's credential.** `SiteBootstrapIssued{digest}` (recorded by the launcher: the daemon's `LaunchStation` effect for a host or container, or the human's `ctxloom station` command under the user bearer), exchanged once for the attach key whose digest `StationAttached` records. The same shape as a run's two credentials (V: `RecordRunCredential`, `RunGate::exchange`).

**What the site stream does not hold:** checkouts, trees, runs, owed work, renewals, tokens for hooks. Those are referenced by site id.

**References.** `site` rides by id on: `RecordRunnerStarted` (the run's start), `CheckoutPlaced`, `RunEnqueued` (of a hooks run), and the first observation of a library tree (`TreeObserved`/`RecordTreeListed`, so a tree's stream names the site that holds its files). R-routing allows ids on events (V: RULINGS).

**Liveness as evidence (rule 5).** A command that needs a site live carries it as evidence: the application handler reads a `site-index` projection (live, epoch) and puts `{site, epoch, live}` on the command, for example `EnqueueRun{site, site_epoch}`. No aggregate reads the site aggregate or its projection. A policy such as `LaunchStation` reads the projection and issues the launch.

**Owed work.** Stays on the stream of the thing it concerns: `TrashDue{site}` and `StagingSweepDue{site}` on the library tree's stream, `CheckoutOwedRelease{site}` on the run's stream, each a routing id on the event. The station claims an item with a keyed fact on that same stream, `RecordOwedClaimed{item, site_epoch}` keyed `claim:<item>:<epoch>`, and records `RecordOwedDone{item}` keyed `done:<item>`. A claim at an older epoch no longer counts, so a restarted station reclaims what a dead one left. The janitor's feed is a PROJECTION (`owed-work`) over those streams, filtered by site and served on a position-tracked stream to the attached station (V: the `RunFeed` position pattern). Projections route; aggregates decide.

### 7.2 Holder generalisation of the runs gate
Today the gate is run-shaped (V: `runs-application: RunGate`, `RunRecords`, `RunRecord`, `Runner`, `Bearer <run>.<token>`, `exchange`, `issue`). Generalise, in place, to a **holder**:
- **Bearer:** `<kind>.<root>.<token>` with kind `r` (run) or `s` (site). `Bearer::parse` returns the holder (V: `run_ports::Bearer`, `Token`, `TokenDigest`, `TokenSource` are the shared pieces and stay). Nothing deployed speaks the old text and data is wiped at go-live, so the old two-part form is not kept.
- **Records:** `HolderRecords { record(holder) -> HolderRecord, issue(holder, digest) -> Issued }`, replacing `RunRecords`. A `HolderRecord` is `{principal, urls, bootstrap, attach, epoch}`; `principal` is `Run(RunFacts + footprint + delegation_limit)` or `Site(site root, kind, epoch)`. The run implementation is today's `store_records` (V: it folds the run and session streams); the site one folds the site stream (small, bounded).
- **Gate:** `identify` returns `Principal<Holder>`; `Holder` is `Run(Runner)` or `Site(Station)`. The allowlist of a site holder is closed and separate from a run's: its own facts and commands (`RecordOwedClaimed`, `RecordOwedDone`, `RecordRunnerStarted` for a hooks run it fronts, tree observation and write facts for its site's trees, hook capture facts, `EnqueueRun` of a hooks-face run) and nothing a run's allowlist holds that a station has no reason to send.
- **"Acting for":** a site holder may carry `acting-for: run R` (a request field the gate reads, never trusted from the body). The gate then admits the call only if R's record says R is live, R's `site` and epoch equal this station's, and the message is inside R's footprint, judged by the SAME `owns`/`stamp` footprint check a run holder gets (one function, called with R's `Runner` view). So a station's authority over a run is exactly that run's footprint, never the union.
- **Epoch:** every site call is checked against the current epoch in the site record; a stale epoch is `UNAUTHENTICATED`, which is what fences a lapsed or taken-over station.
- **Unchanged:** the user gate, the capture-fact placement (`EdgeCommands::placed`), the bootstrap exchange semantics (a bootstrap is void once an attach key exists).

The per-run `Hook` credential of the previous draft does not exist; a hook holds no daemon credential.

### 7.3 One host-scoped site station per site
**Scope:** one station per site; for the host site, one per machine and ctxloom home (not one per project). Reasons: the home library is shared by every project, so one process must serialise home writes locally; the janitor spans projects; one endpoint per home is simpler to find than one per project. Cost: a larger blast radius per process, so its authority is narrow (§7.2).

**Jobs:** the janitor (the owed-work feed of §7.1) and the hook service. The CLI is not a client of the station (§1); hooks fail open and spool. `ctxloom station status` (the daemon's attachment, epoch and last renewal, plus a probe of the endpoint) and `ctxloom station takeover` (user bearer, explicit) are the human's diagnostics and way past a hung station.

**Start, race and loss.** Started by the first hook of a hand-started session (a hook in a ctxloom-launched session never spawns: its launcher already ensured one), or by the daemon's `LaunchStation` effect when owed work is due and the site projection shows no live attachment. Two processes started at once both ask to attach; the aggregate refuses the second (`SiteHeld`) and it exits. A station started while the daemon is down cannot attach: it serves nothing, the hooks spool locally as today, and it retries. Idle exit after about 15 minutes (I) with no client, no fronted run and no owed work. If it exits with work owed, `LaunchStation` restarts it. When it is down or hung: hooks spool, the janitor pauses, the CLI is unaffected; nothing is lost because owed work is recorded on its streams.

### 7.4 Transport and the token (D-transport)
**Loopback TCP, one port per site, bound to `127.0.0.1` (and `::1`) only, never `0.0.0.0`.** The station binds an ephemeral port and publishes `<site home>/station/endpoint` (host and port). Hooks and the CLI read that file; there is no unix socket and no named pipe, so one adapter serves every platform.

**Why the capability is in the token, not the port.** A sandboxed child that may open loopback TCP can reach ANY loopback port, so a second port would not separate classes of right, as "not mounted" did. The server checks the capability of the token on every request. Two token classes, each 32 random bytes the station keeps only as a digest, minted by the station at start and stored under `<site home>/station/` in files of mode 0600:
- **`hook` token, per run:** minted when a run is registered with the station, delivered to its engine in the launch environment (`CTXLOOM_STATION_TOKEN`); valid for that run's hook RPCs only. A sandboxed child holds only its own run's token, so it can neither forge another run nor use the host-wide token's reach.
- **`hook` token, host-wide** (`station/hook.token`): for HAND-STARTED sessions, whose hooks have no launch environment. It is admitted only for sessions the station does not hold a per-run token for, so a ctxloom child with its own token cannot claim as a hand-started session, and a holder of the host-wide token cannot claim a ctxloom-launched one.
A request presented with a token of the wrong class is `PERMISSION_DENIED`, and which class a token is of is decided on the server by its digest, never by anything the client says.

**The token does not cross the wire.** Plaintext loopback with a bearer in metadata would let a rogue process that binds the published port first harvest it. So the handshake is challenge and response: the client sends a nonce; the station answers with its own nonce and `HMAC(token, client nonce ‖ station nonce ‖ "s")`; the client verifies it, then sends `HMAC(token, station nonce ‖ client nonce ‖ "c")`. This replaces the TLS handshake the hooks pay today with one extra loopback round trip, and no certificate pinning. (D-tls-scope: this amends the "https only" rule of the hook sink, V: rulings 35 to 37. The amendment is scoped. The endpoint must be bound only to loopback and never exported, and the rule stands unchanged for the daemon's endpoint and for anything reachable from another machine or a container bridge. The hook sink keeps one code path: a loopback-only endpoint takes the token handshake and no TLS; every other endpoint is https with the pinned certificate as today.)

### 7.5 Hand-started sessions, the hooks run, and D-station-lost

**PAUSED (Captain, 2026-12-12, R-hand-started-paused):** this whole section, §7.4's host-wide `hook` token, and the hand-started parts of S9 and S20 wait for a future situation. Until then a hook in a session ctxloom did not launch silently no-ops. What follows is kept as the spec for when the line resumes.

**The station enqueues the hooks run.** Recommended over "own the session's I/O without a run": D-scope's footprint is recorded on a run, and a runless act would be bounded only by the station's broad authority. The first hook of an unknown session makes the station enqueue a `HOOKS`-face run for the session's open incarnation, under its site credential (`EnqueueRun{site, site_epoch}`; the footprint is the default: own checkout tree write, home read, the marker's content id as project evidence). Hook facts record on that run (V: `EdgeCommands::placed` already places them on the latest incarnation's run).

**What the lease is tied to.** The hooks run's lease holder is `station:<site>:<epoch>`: the attachment epoch of the station that enqueued it, not a run. One renewal of that holder renews every run the station fronts (the daemon's liveness keys on the holder string, V). The run ends in three ways: the engine's session-end hook (V: `RecordEngineSessionEnded` is a capture fact); the station's clean exit (`StationReleased`, which releases its leases); or a lapse of the holder, which the daemon's watch records on the site (`StationLapsed`) AND on each run holding that lease (`RecordLeaseLapsed`, V: `watch_leases` already walks the open leases per holder).

**D-station-lost.** A lapse of a hooks run's holder ends the run with cause `station-lost`. The session's incarnation-end policy maps that cause to an end that owes NO re-host and does not count against `REHOST_BUDGET` (a hooks run hosted no engine; V: the budget counts `IncarnationOwed{reason rehost}`, `sessions: REHOST_BUDGET`). A takeover or restart attaches at a higher epoch and re-takes the leases of runs it can still front (`RecordLeaseTaken` with its new holder); one it cannot front lapses with the old epoch. The next hook of a lapsed session makes the new station enqueue a fresh run, a new incarnation. Runs with an engine (runner stations) are not held by the site: their lease is the runner's (§6).

### 7.6 Containers and remote machines
One station per site. A container is its own site (kind `CONTAINER`, parent recorded), registered and given a bootstrap by its launcher at container launch (the `LaunchRunner` / `LaunchStation` effects, V: W5-3, `container_work`). The container's station is a **separate process** from the container's runner: two processes, two attachments (the runner attaches as a run holder, the station as the container site's holder), no shared state beyond the shared layer. It binds loopback inside the container's own network namespace and keeps its own `hook.token` and per-run tokens in the container's own filesystem; the host's tokens are never mounted. With host networking the host station's port is reachable but useless without its tokens (the capability check holds). It attaches to the host daemon over the daemon's endpoint with the container site's bootstrap (V: the existing daemon TLS endpoint). A remote machine is the same: its station runs on that machine and attaches to its own `REMOTE` site; enrolment is a human command that issues the bootstrap. The host station never reaches into a container or a remote file system. A checkout the container reaches by a bind mount is owned by the site that HOLDS the bytes (D-mount-owner): `CheckoutPlaced{site}` names the host site, the container's runner works in it through the mount, and the host's janitor releases it after the container is gone. A checkout cloned inside the container belongs to the container's site and dies with it.

### 7.7 What the hook does with it (R-clear-loadout)
- **SessionStart (startup, resume, clear, compact):** one request to the station; it opens the run's checkout, scans the granted trees (its scan cache is warm in memory), assembles the context, returns it as hook context, and records `RecordLoadout{epoch = context_epoch}` keyed `loadout:<run>:<epoch>` (V: key shape and W8b epoch exist). The loadout lists the files actually read, so the run stops over-owing after a clear. A station that is down leaves the run over-owing, which is safe.
- **Other hooks:** capture facts go to the station, which records them on the run over its warm daemon channel and owns the run's spool (one writer, so no flusher race, H1). PreToolUse, PostToolBatch and Notification stay silent with no file I/O (V: `Setup::execute_hook`).

### 7.8 Latency against the report
| Cost in the report | After |
|---|---|
| TLS handshake per fact or per hook process | a loopback connect plus one challenge round trip; the station keeps ONE warm TLS channel to the daemon |
| Hold backlog flushed by whichever hook wins the lock (H1, up to the 8 s budget) | the station owns the spool and drains it off the hook's path |
| Kernel write per fact | unchanged, but batched by the station |
| Cold tree scan at SessionStart | warm in the station |
| First hook after the station is absent | pays a spawn, a daemon attach and a site attachment record (hundreds of ms, I) within the 10 s `hook_bound` (V); later hooks pay nothing |

New costs: one more long-lived process per site, an attachment write per station start, and a station that is a single point of slowness for every hook on the site (its work is bounded per request).

### 7.9 Alternatives, with costs
- **A. A per-run hook credential, each hook a station** (round 1). A credential file per session, a handshake per hook, a scan per hook. Rejected.
- **B. A station run of an internal session with a `STATION` face** (round 2). Reuses the run machinery but makes liveness and credential ride a run whose footprint model does not fit, and has no way to say "which filesystem". Replaced by D-site.
- **C. One station per project.** Smaller blast radius, but the home library and the janitor still need a host-wide process. Rejected.
- **D. The runner serves its own run's hooks.** Two paths for one hook, and a runner crash takes its hooks. Rejected.
- **E. `ctxloom mcp serve` serves its session's hooks** (V: one long-lived process per session). No shared spool or warm scan, and no home for the janitor or CLI. Rejected.

### 7.10 Concurrent stations on one site

One site can hold, at once, the site station, any number of runner stations (one per run), any number of CLI invocations (always in process, D-cli-fallback) and any number of hook processes, possibly on one library tree. Measured and sketched in `aggregate-measure.md` §9; the design consequences are:

- **The one-attachment invariant covers only the site station.** Runners hold their run's credential (one attach per run); CLIs hold the user bearer. Neither takes the site's attachment.
- **Two duty classes.** *Exclusive* (needs the attachment epoch): janitor claims and done facts, the hook service, the spool, the warm scan cache. *Shared* (no attachment): library reads and writes, observation, deps, setup reads. The gate keeps them apart: only a site holder with a current epoch may send `RecordOwedClaimed`, `RecordOwedDone` or an `acting-for` call.
- **Writes to one tree are ordered by the library-tree aggregate** (`fresh`, `PlanStale`, V) with the file compare-and-swap (`Operated::Stale`, V) as the second line. D-pending-paths closes the gap that two intents on one path decided before either settles were both recorded: `fresh` and `fresh_under` also refuse a path some pending intent's remaining steps touch. The age bound is judged on RECORDED time, not on evidence: the fold stores `intended_at` on the `Intent` from the `ChangeIntended` page's `recorded_at` (V: `library-tree: state.rs` already takes a page's `recorded_at` for `Trashed.trashed_at`); `decide` compares it with `ctx.recorded_at()`, the kernel's recorded time for the command (V: `runs: aggregate.rs` judges a lease lapse the same way). That is deterministic on replay and reads no clock, and it needs no projection read and no evidence on the command. A pending intent older than the bound (10 minutes, I) is superseded in the same decide (`IntentSuperseded`, V: the event exists) and the write is admitted; an intent with no `intended_at` (recorded before the field existed) counts as superseded; a younger pending intent refuses the write. The janitor supersedes abandoned intents on the same rule. I found no reason the recorded-time approach is wrong: it replaces the earlier `stale_pending` evidence, which needed a projection read and put a derived fact on the command.
- **Two local checkouts on one site** are separate trees, streams and branches; `commit` runs inside the tree's operation lock and commits only the step's paths; `integrate` into the home repo is a rebase plus a compare-and-swap `update-ref` (§4).
- **The CLI does library I/O in its own process, attached station or not (D-cli-fallback), and records what it did as observation facts (D-cli-observe).** The aggregate does not decide a CLI write. **How a runner learns of a CLI change that landed mid-plan:** the CLI's listing advances the folded content id of the path; the runner's next `ReplaceFile{base_oid}` is then refused `PlanStale` (V: `fresh`), and it replans from a fresh observation. A runner intent already pending on that path when the observation lands is superseded (V: `superseded`/`overtakes`, `IntentSuperseded`) and its retry refused. If the runner's command wins the race to the aggregate (the CLI wrote the file but its listing is not yet recorded), the intent is recorded, then its step fails at the file compare-and-swap (`Operated::Stale`) and it replans: the accepted cost. A CLI step that loses to a runner's step fails the same way locally and the CLI re-reads. D-pending-paths serialises intent writers with each other; it does not govern the CLI, which sends no intent.
- **Duties.** The CLI performs shared duties only. The janitor and the hook service live in a separate crate (`site-station`) that the CLI binary does not link (an `arch-rules.toml` rule), and the gate refuses the user class the exclusive facts (§1 table of facts, `aggregate-measure.md` §9.1), so the CLI cannot become a second writer of owed-work claims or the hook spool. It does append to, and drain, the shared library spool (§1).
- **A CLI touching a run's checkout:** its library writes order against the runner's by the aggregate; a release of the checkout is refused while the run is live (`checkout-in-use`, on the run stream).
- **The staging sweep is scoped by request id**, not by tree: `Operations::sweep_staging(tree)` drops everything staged (V), which would delete a live write's staging once writers are concurrent.

## 8. Migration slices

Each slice leaves the tree green. Lint fails on dead code (V: W2-3 was held back for it), so a slice that adds a port also wires it.

| # | Slice | Size | Depends on |
|---|---|---|---|
| S1 | `LibraryVcs` + `Operations` as ports behind the EXISTING daemon write path; commit id returned and recorded additively. | M ~900 | none |
| S2 | Grant footprint on the run: proto, enqueue evidence, `RunRecord`, gate path checks, `RequestGrant` / `GrantExtended`; home read default plus the predefined set (C1 only); user-settings narrowing; container mount mode from the footprint. | M ~1100 | none; after feed-only-delivery if it touches `runs.proto` |
| S3 | One-open-run rule on every run-opening path; liveness readers read the run record; OS lock acquisition removed from the hosted start. | M ~600 | none; before S19 |
| S4 | **Ids only:** `FileContent`/`SealedField` removed (fields reserved), `library-tree` upcaster registry plus old-shape test, byte reading and sealing deleted, `library_events` prints ids, `--content` reads the VCS; projection clearing migration. | M ~700 | S1 |
| S5 | **Shared layer:** extract `library-station` (the intent half and the file-step and observe half of the write pipeline, observation, the `Recording` port) from `daemon-api`; the daemon still calls it in process. No `runner-core` dependency. | L ~2500 | S1 |
| S6 | **Layout and secrets:** repo root `~/.ctxloom/library/`, `HOME_TREE` root, `library migrate`; MCP files split into references plus `library/secrets/` (0600, untracked) with an upcaster for the old inline shape and a test; readers of `<home>/config.yaml` re-pointed.  **Also (S1-fix review F-d):** S6 makes `~/.ctxloom/library/` a repository and marks it ctxloom's through `GitLibraryVcs::own`, the only writer of the `ctxloom.owned` mark. Until then library commits are dormant. Add an end-to-end scenario: a home library write produces a commit carrying the Ctxloom-Request trailer, and `library events --content` shows its bytes. | M ~1100 | S1, S5 |
| S7 | **Holder generalisation of the gate:** `<kind>.<root>.<token>` bearer, `HolderRecords`, `HolderRecord`, `Holder`, per-holder allowlists, epoch check, "acting for"; the run implementation moved onto it with no behaviour change. The user-class allowlist is re-cut (S10 applies it): the observation facts in, the library commands and step facts out. | M ~900 | S2 |
| S8 | **The `site` aggregate:** domain crate and proto (`SiteRegistered`, `StationAttached`, `StationLapsed`, `StationReleased`, `StationCredentialRevoked`, `SiteBootstrapIssued`), `site-index` projection, the lapse watch (daemon liveness keyed `station:<site>:<epoch>`), the host site registered at daemon start, `site` added additively to `RecordRunnerStarted`, `RunEnqueued` and the tree facts. Wired by `ctxloom site status`. | M ~1400 | S7 |
| S9 | **Site station core:** `ctxloom station`, loopback TCP endpoint file, the two token classes and the challenge handshake, the hook sink's loopback-only no-TLS mode (D-tls-scope amendment of rulings 35 to 37), attach, renew, self-stop on a stale epoch, `LaunchStation` effect, idle exit. Wired by `ctxloom station status`. | L ~2200 | S5, S7, S8 |
| S10 | **CLI station, do-then-record (D-cli-fallback, D-cli-observe):** library reads and writes, deps writes, setup reads, init and `project remint` done in the CLI process through the file-step and observe half; the CLI records `RecordTreeListed`/`RecordTreeObserved`/`RecordTreeInstalled`/`RecordBundleExported` and the new `RecordTrashed`/`RecordSlotPurged` keyed as in §1; `scanned_at` and `last_scanned_at` ordering; the library spool and its drain; the user-class allowlist loses the library commands and `RecordStepDone`/`RecordStepFailed`; daemon-api `library_reads`, `library_writes`, `foreign`, `deps_writes`, `setup_reads` RPCs deleted; contract family floor bumped. The daemon loses `Libraries`, `TreeScanner`, `Operations`. | L ~3200, mostly moved | S4, S5, S6, S7 |
| S11 | **Janitor:** `TrashDue`, `StagingSweepDue`, `CheckoutOwedRelease` carrying `site`, claim and done facts on the owning stream, the `owed-work` projection and the station feed; the daemon's `LostCheckouts` sweep and trash driver deleted. | M ~1100 | S8, S9, S10 |
| S12 | **Evidence on the command:** `output_dir` and the launch plan's outputs as evidence with source ids; gate and policies judge ids; `evidence-stale` refusal. | M ~900 | S2, S4 |
| S13 | **Runner station library I/O:** runner protocol revision (Record/Send library within footprint; `TreeState` read); distill write on the runner; `HostedDistilling`, `DistillWrites`, `Api::write_distilled` deleted. | L ~1500 | S2, S5, S7; **conformance-fixes** landed |
| S14 | **Launch plan by the child's runner (D-launch-plan):** the daemon enqueues the child with no spec; the runner station plans from its own files and records the spec before the engine starts; `plan_child`, `child_library`, `ChildProjectImages` deleted. Acceptance: the runner records the child's spec AND its loadout before the engine starts, and the spec's assembled context is what the engine gets as its system prompt (Captain, 2026-12-12: a ctxloom-launched agent has its loadout set before launch, so it is persistent context on the system prompt and is NOT lost on clear or compaction; today's `Runs::ready` and the daemon's child path already record it before launch, and the engines carry it as Claude Code's `--append-system-prompt-file` and opencode's session-home `AGENTS.md`). A test pins that a clear and a compaction keep it. `cli/launch_spec.feature`'s hosted-child steps (`the record's RunEnqueued event of "<harp>" says …`, added in the w22 fix 11df328ea) then read the spec where the runner records it, not on `RunEnqueued`. | M ~1200 | S12, S13 |
| S15 | Checkout and session home to the runner station: `CheckoutPlaced{site}`, runner `Workspaces`, `set_up_launch`; the janitor takes orphans. | L ~1500 | S11, S13; **launch-runner-effect** landed |
| S16 | Lease taken and renewed by the runner station. **Also (Captain 2026-12-12, task unvisited-affection):** bound a run that no runner ever attaches and an owed incarnation with no run, so neither wedges its session until a daemon restart (S3 review F4/F5); the end is recorded like a lapse and reads UNPROVEN. | S ~300 | W4-1 (done), S15 |
| S17 | Held on the run feed: runner reports held ids, `unfinished` re-queues; `Hosted.held`, `unhold_the_refused`, `done` deleted. | M ~600 | **feed-only-delivery**, **record-first feed**, S15 |
| S18 | Drain, stop, handover only as `RequestStop`; the daemon waits on the board; `control.end` paths deleted. | M ~700 | S3, S16, S17 |
| S19 | Retire `Daemon.hosted`, the `RunnerChild` stand-in, the `Spawned::Runner` arm, most of `hosted.test.rs`. | L ~2000, mostly deletion | S15 to S18 |
| S20 | **Hooks through the station** (the hand-started parts are PAUSED, R-hand-started-paused: only ctxloom-launched sessions' hooks are in scope; a hand-started session's hooks silently no-op): thin hook client over loopback with its token, spool owned by the station, `HOOKS`-face run enqueued for hand-started sessions with the holder lease and `station-lost` end (no rehost count), SessionStart assembles and records the loadout (a session ctxloom did not launch cannot have it on its system prompt, so its HOOKS-face run records the loadout and delivers it, in the form hooks can carry, at its initial startup or connection and again after each `clear` and `compact`, each a new delivery keyed by the session and the context it fills, and never twice in one context: a resume, a re-fired hook, a daemon restart or a replay delivers nothing (R-hooks-only-context; tests pin once-per-case and never-twice), `rerecord_loadout`'s reconstruction deleted; `CTXLOOM_BEARER` and the per-fact TLS path removed from hooks. | L ~2000 | S7, S8, S9, S13 |
| S21 | **Container and remote sites:** `CONTAINER`/`REMOTE` site registration and bootstrap at launch or enrolment, the station started inside the container as its own process, the secrets overlay mounted only when the footprint reads MCP servers. | M ~800 | S9, S20 |
| S22 | **Locations: the session holds them, the run starts there (Captain 2026-12-12, replaces L2).** The run records the location it started in (`RunLocation{project_dir, output_dir}` on `RunEnqueued`), passed from the session at enqueue; `session-index` gains `last_location`. The session keeps `project_dir` and `output_dir`; `transcript_path` stays on `EngineSessionBound`. No fields dropped, no upcasters. A resume on another site is a future session command that changes the session's location. | M | none |
| S23 | **Concurrency hardening:** `library-tree` refuses a same-path write while an intent is pending (D-pending-paths), with the age bound judged on recorded time (`intended_at` on the `Intent` against `ctx.recorded_at()`, superseding with `IntentSuperseded`); `Operations::sweep_staging` by request id; `LibraryVcs` commit and integrate under the tree lock with compare-and-swap; the user-class and `site` allowlist split; the `arch-rules.toml` rule keeping `site-station` out of the CLI fallback; `checkout-in-use` on the run. | M ~900 | S1, S7; before S10 |
| S24 | **Station diagnostics:** `SiteStatus` read, `ctxloom station status` (daemon read plus endpoint probe) and `ctxloom station takeover`. | S ~400 | S8, S9 |

S1, S2, S3 and S23's library-tree part start in parallel. First user-visible wins: S4 (stream holds no bytes), S10 (CLI I/O off the daemon, works offline), S13 (distill write moves), S20 (R-clear-loadout closes, hook latency drops). About 25k lines changed, most of it moving or deleting. After S10, S11 and S19 the daemon holds no library, session or run file I/O.

## 9. Open questions for the Captain

**Q1. May the CLI commit its edits to a project tree, or leave them as working-tree changes?** Under do-then-record the CLI observes what it wrote. In the home library (`~/.ctxloom/library`) ctxloom owns the repository, so the CLI commits there. In a project tree the repo is the human's: committing would add ctxloom commits to the human's current branch (this was a cost listed in §4). Options: (a) the CLI commits only in repos ctxloom owns (the home library) and leaves project-tree edits as working-tree changes, observed as a human edit is; (b) the CLI also commits project-tree edits on the current branch; (c) it commits to a side branch. Recommendation: **(a)**: it adds no commits to the human's history, and D-vcs's canonical record for a project tree is then the human's own commits, which ctxloom observes.
