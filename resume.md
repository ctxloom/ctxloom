# Resume: ctxloom orchestrator state, 2026-12-11

Written at shutdown. Last pushed: ctxloom origin/main 4ea4f53ce.

## Landed today (on origin/main, each through a green 7-gate close-out or lint)
- 7acc9dc03: WatchRun incremental fold (operable-overhaul, closed).
- 10d292879: test locks, ctxloom side: `just lint-test-locks`; the landing gate refuses `.ltk/locks.yaml` (stainable-rut, closed).
- 8fea7f48b: session runner R4 remainder: the runner process, daemon mount, Up keys; switch still test-only (thumping-quack, closed; deferrals noted on skilled-slate R5 and spiffy-sandblast R8).
- 4ea4f53ce: CI pins ctxloom/ci at 47a01d2; release passes the NATS pin (`nats-server: true`).
- Other repos: ltk main 18a2433 (lock/unlock/locks check, worktree-root fix; Rust ltk INSTALLED at ~/.local/bin/ltk); ctxloom-personal 6394bb7 (red-review locks approved tests); ctxloom/ci e944015 (NATS release packaging), ba52f8f (setup-ltk builds Rust ltk), 47a01d2 (self-pins).

## Unlanded work on branches (commits are safe; nothing pushed)
- X1 store export at the old angzarr pin: branch ctxloom/chatty-mangy-activity/developer-opus (04cc2b5c8 red, 435e2157e green, gates green). `ctxloom store export`. Logs ~/workspace/worktrees/ctxloom--x1.logs/. To land: merge onto main, full close-out, push. Review the Cargo.lock shared-version moves (windows-sys, itertools, getrandom) the report mentions.
- P1 taskloom port to angzarr da4a13c plus store crossing: taskloom branch port/angzarr-da4a13c (2665d15 port, e55a431 crossing), worktree ~/workspace/worktrees/taskloom--angzarr-da4a13c. Suite 1905/1906; the 1 red waits on the DIGEST decision below. Logs ~/workspace/worktrees/taskloom-p1.logs/.

## Decisions waiting on the owner (were about to be asked)
1. Digest gate for the store crossing. At 82f01b8, fold_digest records state only for aggregates that take snapshots. taskloom's Task/Schema don't, so every stream is `not_compared` and `all_equal()` never passes. ctxloom's X1 found the same: every aggregate must offer a snapshot (proved only for sessions and trust; 11 unchecked). Options: (a, recommended) the old-side releases add snapshot forms so digests carry state; (b) also compare the tool's own listing old vs. new; (c) accept equal heads (weak).
2. Purged streams: angzarr bug creamlike-omission. The 82f01b8 export refuses any store with a purged stream (no StreamClosed descriptor). Options: (a, recommended) angzarr fixes it on an 82f01b8-compatible maintenance rev that the old-side releases pin; (b) allow hand-adding the descriptor (an exception to no-workarounds).
3. X1 found the live ctxloom.db ledger is at migration 9, but 82f01b8 runs 1-10. The X1 daemon's first start migrates it to 10; X2 must assume that. Real-store export memory peak is unknown (670 MB store, angzarr holds rows in memory).
4. Port decisions still open: D5 (alarm-delivery policy names; renaming resets positions), D7 (licence of linked group-A angzarr crates), D8 (keep EmbeddedEdge), D11 (edge port returns Answer), D12 (host config). Plan: .plan/angzarr-port-e7123a6.plan.md (refreshed for angzarr da4a13c; rulings D1, D2, D4 and D10 recorded at its end).
5. R4 gaps with no row: runner engine/link/process have no unit tests; grant and fact_urls not widened; Queueing.turn unread; design section 2.2 stale.
6. Install: you chose to wait. Installed ctxloom is still c56ebef and taskloom 4bb800b. The next `just install` brings everything plus the one-time project move.

## angzarr (orchestrator: projects/bouncy-shifty-tapioca/sessions/degrading-hatless-treason)
- main da4a13c has all five ctxloom bugs fixed, plus rule 14.154 (only RecordAlarmReached is affected in ctxloom).
- In progress there: countable-hacksaw (coded refusal for old-ledger stores), outright-swimming (projectors and process managers in their own crates, which blocks ctxloom port S8/S11), creamlike-omission (purged-stream export).
- Owner rulings in effect: port via the generator, file bugs and don't work around them, red WIP is OK on the port branch only, taskloom ports first, ctxloom waits for projector support.

## Next steps, in order
1. Answer decisions 1-2; then finish P1's red test and X2.
2. Land X1 (merge, close-out, push).
3. Send angzarr the trust-index projector probe as the S8 repro.
4. Start the ctxloom port S1→S7 on branch feat/angzarr-da4a13c once X1 lands.

## Housekeeping
- Disk was fine (~313G free).
- Seven older worktrees are left for review: absurd-coherent-chase (2 extra T08 deletions), freezable-spotty-paver, gentile-sulphuric-bolt, tingly-undivided-suitcase, unvalued-unfrosted-upswing (unmerged), paternal-sandy-clock (.logs only), untamed-undesired-carton (process was live).
- Children may need relaunching after shutdown; their commits are on the branches above.
