//! The port of an agent program. The composition root chooses an adapter by the program's name (the word a role's `engine` carries); the
//! runner and the rest of the program know this port and the types of the ports it hands out, never the adapter's crate. An adapter is all
//! that ctxloom knows of one program: this crate names none.

mod fake;
mod program;

pub use fake::FakeProgram;
pub use program::{Adapter, AgentProgram, Heard, Lent, Program, ProgramImage, ProtectedFile};
