---
name: run-target-two-part
description: "The two-part run (daemon host side + run client hosting MCP) is the TARGET design, not how the runner works today; angzarr refactor adoption is in progress"
metadata:
  node_type: memory
  type: project
  originSessionId: 5536fe66-1fe5-4018-b3d8-c4dbe96d83d7
  modified: 2026-12-12T03:21:49.747Z
---

Owner's target run design (stated 2026-12-11): a run has two parts. (1) Host side in the daemon (one per account): holds the run's data, serves the run client. (2) Run client (`ctxloom run`, used even for primary/terminal sessions): hosts an MCP server before launching the LLM, configures the LLM to use it, may talk JSONL to the LLM, directly controls the agent. Hooks are light: they call `ctxloom` commands that gRPC to the run.

Today's runner does NOT work this way. Problems with the earlier design led to a major angzarr refactor that ctxloom is in the middle of adopting.

**Why:** reviewers (and investigators) reading the code will describe today's runner and may mistake it for the intent.
**How to apply:** when drawing architecture, label the two-part run as target and show today's runner as the gap. Related: [[architecture-straw-man-2026-12]].
