//! The stand-in agent: a program that behaves as Claude Code does towards ctxloom. Its doc, with the table of what was recorded
//! from the real program and what is assumed, is `agent.md` of this folder's crate: see [`BEHAVIOURS`].

mod agent;
mod bell;
mod dir;
mod hooks;
mod mcp;
mod wire;

pub use agent::{main, proc_start, Form, COMMAND_MODE};
pub use bell::{ring, ring_all_in, Bell};
pub use dir::{AgentDir, Config};
