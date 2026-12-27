//! The runner as a program: `ctxloom-next runner SEAT RUN`, and the same in the person's own process for a terminal.

mod conversations;
mod life;
mod store;
mod surroundings;

pub use life::{run, Args, Host};
