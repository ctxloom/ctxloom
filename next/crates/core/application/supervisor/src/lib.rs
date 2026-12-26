//! Keeps programs running: each that ends unasked is started again after a wait that grows to a longest, and never given
//! up. What to do is decided in [`Watch`] on moments that come in; the loop in [`Supervisor`] only follows those decisions,
//! on a clock and over programs that are ports.
//!
//! A stop on purpose is not a crash: once a stop is asked ([`StopAsked`]), nothing is started again, also a program
//! that ended on the same instant.

mod keep;
mod watch;

pub use keep::{Event, Program, Report, Running, Settings, StopAsked, Stopper, Supervisor};
pub use watch::{Due, Watch};
