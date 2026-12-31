//! The gate checks of the designs against the code of this workspace. Five checks, each a function over plain data (so that a fixture
//! can break it) and a test over the real tree; the real tree's exceptions are in `next/gates`, one file for each check, which the
//! tests let only shrink (see `exceptions`).

pub mod components;
pub mod exceptions;
pub mod handlers;
pub mod handles;
pub mod mark;
pub mod markdown;
pub mod messages;
pub mod model;
pub mod parts;
pub mod programs;
pub mod scan;
pub mod tree;
