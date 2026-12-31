//! The stand-in agent: a program that behaves as Claude Code does towards ctxloom, in both forms.
//!
//! **Pipes** (`-p --input-format stream-json --output-format stream-json ...`): it reads user lines and control requests on stdin and
//! writes the lines of claude's stream on stdout. **A terminal** (no `--input-format`): what a person types is a message, what it says
//! is on the screen, and it listens on the messaging socket named by `--messaging-socket-path`.
//!
//! It is told by files of the test home, never by waiting: `agents/<id>/config.json` at its start, `agents/<id>/orders.jsonl` while it
//! lives (an order is a line, and a bell rings it awake), and it says what it did and saw in `agents/<id>/events.jsonl` (and rings the
//! test's bell). `<id>` is `STAND_IN_ID`, `CTXLOOM_WORKER` or `CTXLOOM_SESSION`, or a name of the test's `names` file found in a path it was
//! given. `AgentHandle` (in `agent_handle`) is the test's side.
//!
//! Orders (`op`): `write`, `end`, `hold`, `command` (a command that lives on until it is let finish; `tool` makes the turn wait for it),
//! `tool`, `hook`, `mcp`, `ask`, `ask_on_screen`, `refuse`, `deaf`, `ignore` (signals; `commands` tells the commands it started),
//! `linger`, `limit`, `compact`, `exit`, `signal`. Config: `held`, `refuse`, `hooks`, `silent`, `ignore`, `deaf`, `waits_out_limit`,
//! `answers`, `exits_at_start`, `crashes_in_turn`, `lingers`.
//!
//! # What was recorded from the real program, and what is assumed
//!
//! **Recorded** = taken from a line or file that the real program wrote, kept in `engine-claude` (`src/fixtures/`, claude 2.1.3xx,
//! 2026-11-10 and later) or read from a real file on 2026-12-26 (claude 2.1.358). **Assumed** = written from the program's
//! documentation or from how ctxloom uses it; to be checked against the real program (the `@probe` scenarios).
//!
//! | Behaviour | Source |
//! |---|---|
//! | The command line of a child: `-p --input-format stream-json --output-format stream-json --verbose --replay-user-messages --session-id` or `--resume`, `--settings`, `--mcp-config`, `--permission-prompt-tool`, `--append-system-prompt-file`, `--model` | recorded (what `engine-claude` builds and the program accepted) |
//! | `system/init` with the session id; the echo of a message (`isReplay`, its `uuid`); text as `text_delta`; the end of a turn as `result` naming `user_message_uuids` | recorded (`child_two_turns.jsonl`) |
//! | A turn that fails with the provider's refusal: `result` with `is_error` and `api_error_status` 429 (usage limit) or 401 | recorded (`stream_rate_limited.jsonl`, `stream_credential_refused.jsonl`) |
//! | An interrupt: `control_request` `interrupt` answered by `control_response`, the user line "[Request interrupted by user]", a `result` `error_during_execution` with `aborted_streaming` (`aborted_tools` when a tool ran) | recorded (`child_interrupt.jsonl`, `interrupt_during_tool.result.json`) |
//! | `/clear`: `conversation_reset` (trigger `clear`), a new `init`, an empty `result` | recorded (`child_clear.jsonl`) |
//! | The program ends when its input ends, after its turn | recorded (the doc of `engine-claude`'s child) |
//! | The messaging socket: an optional `auth` line, then a `user` line with a top-level `priority` of `later`, `next` or `now` | recorded (measured on 2.1.325 and 2.1.349, `just validate-wake-claude`) |
//! | `later` waits for the turn to end; `next` joins the turn after the running tool; `now` ends the turn after the tool | recorded for the socket; assumed for the same field on stdin |
//! | Hook payloads of `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolBatch`, `Stop`, `SessionEnd` | recorded (`fixtures/*.json`) |
//! | The moments at which hooks are called (a start, a prompt, around a tool, a turn's end, an end), the matchers, a hook's `additionalContext` | assumed (from the documentation) |
//! | `PostToolUse`, `PreCompact` payloads and `SessionStart` with `source` `clear` or `compact` | assumed |
//! | The MCP client: `server/discover` probe, `initialize` (protocol 2025-11-25), `initialized`, `tools/call` | recorded by the old acceptance suite's client (claude 2.1.322) |
//! | One MCP server process started for each call | assumed (the real program keeps one for its life) |
//! | A permission asked through the permission prompt tool: `{tool_name, input, tool_use_id}`, answered `{behavior: allow|deny}` | as the old acceptance suite's client asks it ("as claude asks") |
//! | Its conversation file `<config dir>/projects/<working directory as a folder name>/<session>.jsonl`: a `user` line with the message's `uuid` when a turn takes a message, a `queued_command` attachment with `source_uuid` for one sent into a running turn, an `assistant` line with `stop_reason` `end_turn` or `tool_use`, nothing for a message that waits; `mergedSendUuids` is not written | recorded (claude 2.1.358, real files, 2026-12-26) |
//! | A resumed agent finds a turn cut: it goes on with it, without an echo, ended by a `result` that names no message, when `CLAUDE_CODE_RESUME_INTERRUPTED_TURN` is `1`; otherwise it waits for a message | recorded (claude 2.1.358: `resume.py`) |
//! | Its process file `<config dir>/sessions/<pid>.json`: `pid`, `sessionId`, `cwd`, `startedAt`, `procStart` (field 22 of `/proc/<pid>/stat`), `version`, `kind`, `entrypoint`, `messagingSocketPath`, `status`, `updatedAt` | recorded (a real file, 2026-12-26) |
//! | Beside it a second file `<pid>.<64 lower-case hex digits>.key` that holds a secret (here made up, beginning `test-`); left behind when the program is killed | recorded (claude 2.1.358, 2026-12-30; its content is never read) |
//! | Its status words: `idle` seen; `busy` not | `idle` recorded, `busy` assumed; the file is left behind when the program is killed, removed when it ends by itself: assumed |
//! | A message that it refuses: on stdin the line `system/message_refused`, on the socket an `error` line and the end of the connection | assumed (nothing records a refusal) |
//! | A usage limit: a `rate_limit_event` with status `rejected` and `resetsAt`, then waiting for the time, or ending the turn | the event's shape recorded with status `allowed`; `rejected`, the key of the time and the waiting are assumed (documentation only) |
//! | A terminal: a typed line is a message, `/clear` clears, a question on the screen is answered by `y` or `n` | assumed |
//! | The commands a turn starts run in the agent's process group, ignore what the agent ignores, and are killed by an interrupt | assumed |
//! | Exit by code, by signal, silence, a crash in every turn, a hold, a command that lives on, ignoring a stop | the test's control, not a behaviour of the real program |

mod agent;
mod dir;
mod hooks;
mod mcp;
mod question;
pub mod runtime;
mod transcript;
mod wire;

pub use agent::{main, proc_start, Form, COMMAND_MODE};
pub use dir::{AgentDir, Config};
pub use question::ID as QUESTION_ID;
pub use worker_test_support::pipes::{ring, ring_all, Pipe as Bell};
