//! The session runner's machine (session-runner design, step R1): everything
//! the runner decides about its one engine, with no I/O of its own.
//!
//! A [`Runner`] is handed its [`LaunchContext`] and three ports: the
//! [`Engine`] it starts and talks to, the [`Link`] to the daemon its facts
//! travel on, and the [`Clock`] its timers read. The composition drives it:
//! the daemon's orders arrive as [`Runner::feed`], [`Runner::close`] and
//! [`Runner::stop`]; the engine's observations as [`Runner::observe`]; the
//! link's state as [`Runner::severed`] and [`Runner::restored`]; the passing
//! of time as [`Runner::tick`]. What the runner learns becomes a [`Fact`],
//! written while the link is up and held, in order, while it is not.
//!
//! [`Filter`] is the session's grant applied to its tools: the ctxloom tools
//! it lists and serves, and the engine's native tools its hooks may block.

mod context;
mod error;
mod fact;
mod filter;
mod ports;
mod record;
mod runner;
mod warning;

pub use context::{Face, Grant, LaunchContext, Outage, OutageState, RestartMode, RestartPolicy};
#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{RunnerError, EN_US};
pub use fact::{Applied, Cause, Delivery, Fact, Killed, Message, Queued, Took, Up};
pub use filter::{Filter, NativeTool};
pub use ports::{Clock, Engine, Link};
pub use record::{fact_of, verified, written, Written};
pub use runner::Runner;

#[cfg(test)]
#[path = "fakes.test.rs"]
mod fakes;
