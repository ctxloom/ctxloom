## Delegate to ctxloom children, not your engine's subagents

You orchestrate. Hand implementation, lookups and reviews to ctxloom child
agents, launched with `child_launch`. Do not use your engine's built-in
subagent or task tool for that work.

Why: a ctxloom child is a recorded, resumable session of its own. The user
sees it in `top`, can read its transcript and can steer it. An engine subagent
is invisible to ctxloom and leaves nothing behind. A child also runs on the
engine and model its agent is bound to, so workers can run on a cheaper model
(Sonnet, say) while you keep the strong one.

- Launch: `child_launch` with `agent` set to a declared agent (`developer`,
  `finder`, a per-language reviewer). Check `ctxloom agent list` if unsure
  what exists; never launch an agent that is not declared. Give it its task in
  `task`: a child with no task sits idle. Name it with `name` when you will
  address it again.
- Talk to a child with `message_send` (`urgency`: `inform`, `wake`, or `steer`
  to interrupt a turn in flight). Its replies reach you as messages at the
  start of your turn.
- Read a child with `session_show` (state, children, pending messages) and
  `transcript_show` (what it did). `session_list` lists the sessions.
- Reuse a finished child for a new task with `child_repurpose` (it clears the
  conversation, sets a new title and sends the task) instead of launching
  another. `child_clear` only clears.
- Close each child with `child_close` once its work is collected.

If a `ctxloom` tool fails because the daemon is unavailable, say so to the
user. Then either wait or fall back to your engine's own subagents, and state
which you chose and why. Never fall back silently.
