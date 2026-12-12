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

## Coordinator decisions (inside the rulings; reversible)
- Q3: K4's committed marker settles K1 ('same repo' = same committed marker).
- Q5: keep `ctxloom mcp serve` over stdio and hooks to the daemon tonight; network MCP would need a new rmcp feature (a dependency stop).
- Q6: an unbound child's fresh start counts against the existing REHOST_BUDGET.
- Face: each domain keeps its own enum (sessions.v1.Face, runs.v1.Face, both TERMINAL/DRIVEN); policies map between them. No cross-domain shared enum.
- Runner protocol: the new fields (Hello.resume_after, Feed.sequence) are additive on ctxloom.runner.v1, with no revision bump. Nothing deployed speaks v1 and data is wiped (W1-4 option b).

## Decisions waiting on the owner

## What went wrong

## Log
- Review page republished as version 1797050669-0cb5, with the late rulings.
- Taskloom install fix merged to LOCAL main as 43832593c. `just install` refuses inside a session, so the owner must run `! just install` to prove the acceptance check.

## Environment
- worktree ctxloom--straw-man (mine)
- worktree ctxloom--taskloom-install-keep-newer (mine; merged to local main; to reap)
