# Runner as the launch reactor, and the owed-incarnation lease: design

Status: design note for the Captain's 2026-12-17 ruling ("runner/launch issuing a command, aggregate turns into an event, gets passed back to the runner and launches the session"). Written before the build; the last section says which slices are built and which are not.
Labels: **V** verified in code at straw-man ee8f81efe. **I** inferred.

## 1. The ruling in one picture

The process that wants a session running is the reactor (architecture fragment, "The four kinds of component": event-triggered, does I/O, sends keyed commands through the coordinator, safe to run twice). It sends a command, an aggregate turns it into an event, the event goes back to that process, and the process launches.

| Step | Primary (`ctxloom run`, its own runner process) | Child (daemon's launcher spawns its runner) |
|---|---|---|
| 1. command | runner sends `MintSession`, key = the session uid it chose on the filesystem | owner's `LaunchChild` → `ChildAdmitted` → policy `MintChild` (key derived by the kernel from policy name and event) |
| 2. event | `SessionMinted` + `IncarnationOwed{n}` on the session stream | the same |
| 3. who hears it | the runner, on its session's watch stream (no polling sleep) | the daemon launcher, on `IncarnationOwed` |
| 4. command | runner sends `EnqueueRun` built from its own `Previewed` plan (`Runs::ready`), key = `<session>:<n>` (the run's root) | the spawned runner sends `EnqueueRun` from the sealed `AgentLaunch` that rode `MintChild` |
| 5. event | `RunEnqueued` on the run stream | the same |
| 6. claim | runner sends `RecordLeaseTaken{holder: runner:<run>}`; this CLAIMS the owed incarnation | the same |
| 7. launch | runner launches the engine and drives it | the same |

A resend of 1, 4 or 6 after a reconnect is a DUPLICATE: the coordinator answers with the existing state and the runner carries on from the event it already has.

## 2. Keys and who holds what, when

| Window | Owed lease (new) | Run lease (existing) |
|---|---|---|
| mint committed → run's lease taken | armed by a policy on `IncarnationOwed`, alarm id `owed:<session uuid>:<n>`, due `recorded_at + OWED_LEASE_SECONDS` (60 s, the run lease's length) | none yet; no run |
| enqueued, lease not yet taken | still armed (the claim is the lease, not the enqueue) | none; the enqueuer takes it as its next fact |
| `RecordLeaseTaken` committed | cancelled by a policy on `LeaseTaken` (the event names the session and incarnation) | held by the runner (primary: `runner:<run>`; child: the same once its runner takes over from today's `daemon:<pid>` / `frontend:<pid>` holders) |
| nothing claims it in time | `AlarmFired` → delivery policy → `RecordOwedAlarmReached` on the session → session re-checks (still the open incarnation, same alarm) → `IncarnationEnded{cause: orphaned}` | n/a |

The re-check is the aggregate's, as the ask-expiry's is the run's: a late or stale alarm records nothing. `orphaned` is the cause a sweep already ends a lost run with, so the run-end paths, the owner notice and "an unbound child is started fresh" read it unchanged (`lifeline::ended`).

**Why an alarm and not a sweep.** The alarm is a commit on the scheduler's stream, so it survives a daemon death: the daemon's start resumes its outbox (the arming that a kill between the commit and the policy would have lost) and the scheduler's due fold finds the alarm past due (the two restart-alarm tests in `ctxloom-daemon` `scheduling.test.rs`). Nothing is caught up at daemon start (bound ruling): the only start-time work is the existing outbox and the scheduler's own due fold.

**Owed-output resend (angzarr 4ad482e9, not pinned here).** The arming is a policy output, so it is owed until delivered. Today the daemon's start sends the outbox once (`resume_at_start`), which is what re-arms a mint killed between commit and policy. With `Kernel::resend_owed` on the host clock a running daemon would also resend an arming that failed to deliver, so the alarm no longer depends on a restart. The lease needs no change for it: the arming and cancel are keyed commands (a resend is a DUPLICATE), and the lapse's `RecordIncarnationEnded` is idempotent on the open incarnation. The three policies here are pure (no I/O), so none is a reactor; nothing in this change moves to `Registry::reactor`.

**Lease length.** `OWED_LEASE_SECONDS = 60`, a constant of the sessions domain beside the run lease's (`run_ports::LEASE_SECONDS`). A runner's whole path from mint to lease is local I/O plus two commands; 60 s is the run lease's own tolerance for a stalled holder. Tests move the daemon's clock, not the constant.

## 3. How the runner waits

Existing watch stream (`WatchRun`/session watch over the daemon API), never a sleep. On a daemon death the stream breaks; the runner redials (the discovery file names the next daemon, started by the client when none serves) and re-sends its last keyed command. A DUPLICATE answer carries the existing state, so it then waits for the same event on the new stream.

## 4. What the ruling deletes

- Daemon-hosted `ctxloom run`: `HostedOneShots` for a user's one-shot, `HostedTerminals` for an interactive session, and `CreateRun`'s hosting (`ctxloom_compose::oneshot::client_one_shot`, `frontend::client_terminal`'s prepare step). Internal one-shots (titler, distiller) stay in the daemon: they are the daemon's own work, not a user's runner.
- The daemon's `plan()/take()` `Step::Start` for children: replaced by the launcher spawning the runner on `IncarnationOwed`, the runner enqueuing.
- The window in which a mint exists with no run and no one to end it.

## 5. What the code says today (premises checked)

1. **V** A primary's mint, enqueue and lease happen in ONE thread inside the daemon (`Runs::ready` in `run-application/src/one_shot.rs`, hosted by `HostedOneShots` or `HostedTerminals`). A kill between mint and enqueue kills that thread, leaves `IncarnationOwed` open, and nothing ends it. This is the red `cli::daemon` "after the session is minted" row.
2. **V** `Runs` is generic over `Core`, whose `edge()`, `store()` and `catalog()` are the embedded kernel's. A command process holds no store (T1, "one writer"), and there is no `Edge` over the daemon API: the only non-test implementation is `EmbeddedEdge`. `Runs::session_state` reads the session's pages through that edge.
3. **V** Planning (`Planner::plan`) is the library's, run in the daemon over the daemon's one store with the client's environment and directory.
4. **V** For a child the daemon's `Step::Start` already does plan, enqueue, lease (`daemon:<pid>`) and spawn in one step, polled by the launcher round; the sealed launch rides `MintChild`.
5. **V** Every run, whoever hosts it, takes a lease as its first fact after the enqueue (`take_lease`), so "the lease is taken" is the one claim all current paths already make.
6. **V** `RecordIncarnationEnded` with `orphaned` already ends an incarnation that is open but never ran: `lifeline::ended` keys only on `open_incarnation`.

Premise 2 makes the primary half of the ruling (a runner process that enqueues from its own plan) a re-platforming of `Runs` onto a remote edge, not a move of a call. It is not in this change; see §7.

## 6. Refusals

Unchanged. A launch refusal is reported as today (`launch_refused`: `IncarnationEnded{launch-failed}` and, for a child, `RecordChildLaunchFailed{reason: code}`); the Captain's pending decision on carrying a coded notice is not preempted. The lapse's cause is `orphaned`, a code already in the vocabulary; no new refusal exists. `RecordOwedAlarmReached` for an incarnation that is not the open one records nothing, as a stale ask alarm does.

## 7. Slices, and what this change builds

| Slice | What | Built here |
|---|---|---|
| A. owed lease | `IncarnationOwed` arms the alarm; `LeaseTaken` (now naming session and incarnation) cancels it; the delivery policy and `RecordOwedAlarmReached` turn a fired alarm into `IncarnationEnded{orphaned}`; registered as an alarm consumer in the daemon's core. Covers: a primary killed between mint and enqueue (the red acceptance row), a child whose runner was never spawned, a double crash; all across a daemon restart. | yes |
| B. keyed resend | Mint and enqueue resends answer DUPLICATE and the runner carries on. | already true of the coordinator; pinned by tests in A where it touches the lapse |
| C. remote edge for a runner | `Edge` and session reads over the daemon API, so `Runs` can run in a command process. | no: re-platforming; needs its own design review |
| D. primary runner process | `ctxloom run` / `--one-shot` as a runner: plan locally, mint, wait, enqueue, take lease, launch; delete `HostedOneShots` (user one-shots) and `HostedTerminals`. | no: depends on C |
| E. child runner enqueues | the launcher spawns a runner on `IncarnationOwed`; delete `Step::Start`'s plan/enqueue. | no: depends on C |
