# Brief for every straw-man slice implementer

You are a LEAF developer: you implement ONE slice of the ctxloom straw-man redesign. You launch no children.

## Where
- Your worktree and branch are named in your task. Work ONLY there, with absolute paths.
- Run `git log -1` on arrival and confirm the base.
- Read in /home/babbitt/workspace/worktrees/ctxloom--straw-man/.plan/straw-man/:
  - SLICES.md: your slice's section, plus its contract tables;
  - RULINGS.md: the owner's rulings, which ARE the architecture on this branch;
  - run-target-two-part.md.
  Read other notes there only as you need them.
- The owner's goal: the redesign WORKING by the morning of 2026-12-12. Tonight is claude-code only; opencode and ACP stay on the old path.
- Engine interop already works: launch, hooks, MCP, PTY, JSONL. Reuse it. Don't rebuild it.

## How
- TDD: write the failing test for your behaviour first and watch it fail, then implement. Update tests your change falsifies; never weaken what an unrelated test asserts.
- Every test fn has a `///` doc comment (lint-test-docs). Tests force the race they are about: they call the transition or inject the interleaving, and never sleep or poll for it.
- Prefer extending existing code over new code. Read before you write.
- Data is wiped at go-live: no upcasters for shapes the redesign replaces.
- COMMIT after every meaningful unit, WIP included, with hooks ON. Never use --no-verify; a failing hook is a finding: fix it. Commit hooks can take about 2 minutes, so give the commit command an explicit timeout of 600000 ms. Name the slice id in each commit body.
- The commit hook may rewrite Cargo.lock's `source` lines (a local-pin repin). If Cargo.lock shows modified after a commit and you didn't change dependencies, `git checkout Cargo.lock`.
- Before writing code, check for open tasks on your target: `~/workspace/ctxloom/taskloom/target/release/taskloom tasks list --term <symbol>`. Don't create or edit tasks.

## Gates: ONLY these
- `just test-pkg <the crates you touch>`, run with an explicit Bash timeout of 600000 ms. Never run it in the background.
- `just lint-arch`, `just lint-test-docs`, and `just lint-unused-deps` if you changed Cargo.toml.
- Write each gate's FULL output to /home/babbitt/workspace/ctxloom/ctxloom/main/.plan/gate-logs/straw-man/<slice-id>/<gate>.log and cite exit codes by file and line.
- Do NOT run `just build`, `just test`, `just lint` (the whole set) or `just install`. They outrun your tool timeout, and a backgrounded command never notifies a sub-agent, so you would stall forever. The coordinator runs the full gates when your slice lands.

## Deciding open contracts (owner, 2026-12-11)
Speculative answers are tolerable when BOTH hold:
- they do not contradict a ruling in RULINGS.md or PROGRESS.md;
- they are defensible by existing tooling and by the patterns of similar projects, mostly in the CQRS and event-sourcing space (e.g. Axon, EventStoreDB, Marten, Eventuous, and angzarr's own idioms).
So DECIDE contracts that SLICES.md or RULINGS.md leave open, rather than stopping. List every such decision in your report under "Speculative decisions", each with its one-line justification. Prefer the most conventional choice.

## STOP and escalate (do not decide), in your report
- a new external dependency, or a version or feature change to one;
- a decision that contradicts a ruling, or two rulings that contradict each other;
- needing to edit a file another slice owns (SLICES.md lists owners);
- anything needing an angzarr change (angzarr's own agent owns that);
- a premise in SLICES.md that proves false in the code. That is a SUCCESSFUL finding: report it rather than force a fix.
Where only part is blocked, finish the rest.

## Done
- Your branch's tests pass, its HEAD is committed, and `git status --short` is clean.
- Then message your parent (message_send to `parent`) with:
  - the slice id and branch HEAD sha;
  - what changed, by crate and symbol;
  - the gates you ran, cited by log file and line;
  - deviations from SLICES.md;
  - escalations;
  - "Deferred:" naming anything skipped, or "nothing".

## Gate timing (measured)
A first `just test-pkg` in a fresh worktree took 448 s, nearly all of it compiling, because other builds share the machine. If one times out at 600 s, run the SAME command again in the foreground: compiled artifacts persist, so the rerun is faster. Never background it.

## Before you report (added 2026-12-12 overnight)
- Run `just lint` once, in the foreground, before your final report (5–8 min). The landing gate's clippy denies `too_many_lines` (100) and the disallowed-methods seams (`std::env::temp_dir`, `Path::exists`, …); four landings tonight went red on exactly these in slices whose narrow lints were green.
- Never wait on a backgrounded command: its completion notification does not reach you. Run in the foreground with a narrower filter instead.
- Questions go to the coordinator with `message_send` (to `parent`). AskUserQuestion from a child session reaches nobody: two slices tonight stalled on unanswered prompts.
