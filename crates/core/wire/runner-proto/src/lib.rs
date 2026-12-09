//! The runner protocol's wire types (`ctxloom.runner.v1`): the messages of
//! the per-session control stream (`Attach`) and the per-turn stream
//! (`Turn`) a session's runner dials the daemon on. Generated into
//! `OUT_DIR` with angzarr's settings; generated code is never committed.
//! The wire form only: the runner and the daemon convert at their edges.

/// The generated package, nested as its proto package is.
pub mod ctxloom {
    pub mod runner {
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/ctxloom.runner.v1.rs"));
        }
    }
}

/// `ctxloom.runner.v1`.
pub use ctxloom::runner::v1;

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
