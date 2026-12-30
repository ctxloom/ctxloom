//! What ctxloom-next decides about containers without touching one: which runtime makes them ([`choose`]), what of a dev container
//! an image is made from ([`devcontainer::read`]). Pure: nothing here reads a file or runs a program.

pub mod devcontainer;
mod error;
mod runtime;
pub mod wall;
pub mod way_out;

pub use error::{diagnostic_samples, RulesError, EN_US};
pub use runtime::{choose, Runtime, RuntimeFacts};
