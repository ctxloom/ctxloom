mcp-server-no-session = ctxloom's MCP server serves a session, and { $variable } names none
mcp-server-no-session-fix = an engine ctxloom launched starts it; nobody runs `ctxloom mcp serve` by hand
mcp-server-failed = ctxloom's MCP server could not serve: { $ext_err_txt }
mcp-server-argument-missing = { $tool } needs its { $argument } argument
mcp-server-unknown-argument = { $tool } takes no argument { $argument }, so the call did nothing; use only the arguments its schema declares
mcp-server-argument-type = { $tool }'s { $argument } argument must be of type { $expected }, so the call did nothing
mcp-server-unknown-tool = ctxloom's MCP server offers no tool { $tool }
mcp-server-delivery-invalid = { $given } is no delivery: wake, steer, urgent or interrupt
mcp-server-agent-required = child_launch needs its agent argument: choose the agent whose purpose fits the child's task, from these:
    { $agents }
# Step 8 U4 (texts.md §2, D14), said to the model in a deny: accepted verbatim (owner, 2026-11-16; reviewed before release).
mcp-server-approval-expired = No one answered this permission request within { $timeout }, so it was denied. Do not retry it unasked; tell the user what you wanted to run and why, and go on without it.
mcp-server-approval-denied-at-once = This session denies every permission request at once (engines.{ $engine }.approval_timeout is now). Do not retry it; tell the user what you wanted to run and why, and go on without it.
mcp-server-approval-denied = The user denied this tool call. Do not retry it unasked; ask the user how to go on.
mcp-server-approval-denied-run-ended = This session's run has ended, so this permission request was denied. Do not retry it; tell the user what you wanted to run and why, and go on without it.
