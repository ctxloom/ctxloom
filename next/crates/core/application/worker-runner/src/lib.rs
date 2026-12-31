//! Starts, feeds and stops one agent, answers its calls, ends a leftover agent; knows no angzarr.
//!
//! [`RunnerBody`] is the `AgentBody` that the runner's reactors drive, over the ports of `engine-ports` (the program's
//! adapter, the launcher, the terminal feed) and the host's [`worker_ports::Ending`]. [`Leftovers`] finds, by the program's
//! own files, an agent that a dead runner left behind, and ends it with what it started.

mod body;
mod equipment;
mod ledger;
mod leftover;
mod role_env;
mod settle;
mod ways;

pub use body::{
    program_id, ClearSink, RunnerBody, Trouble, HAND_OVER_AFTER_WRITE, HAND_OVER_BEFORE_WRITE,
    START_BEFORE_LAUNCH,
};
pub use equipment::{ChildEnv, Equipment, Program, PromptsOff, Surrounded, Surroundings};
pub use leftover::{Left, Leftover, Leftovers};
pub use role_env::{said, RoleEnv};
pub use settle::{settle, Settled, TurnAfter};
