//! Changing the library: `create`, `edit`, `remove` and `copy` of a fragment, a profile and a role, made by the command beside the
//! files and nothing else.
//!
//! The files are the truth, and today's program writes the same ones, so a change is what that program would make and is read back by
//! it: the use cases of `library-application` plan it against recording ports, and what they planned is shaped ([`shape`]) into the
//! atomic operations of `content-fs` and made ([`apply`]) under `state/locks/write.lock`, the lock of today's program. A file that
//! changed since the command read it is never written over. What a kill cuts short is made good from the intent ([`intent`]).

mod apply;
mod commands;
mod copy;
mod door;
mod error;
mod history;
mod intent;
mod models;
mod shape;
mod tell;
mod work;

pub use commands::{
    execute, Ask, BundleChange, Command, FragmentChange, ProfileChange, RoleChange, ServerChange,
    SkillChange,
};
pub use door::ByDoor;

#[cfg(test)]
pub use error::diagnostic_samples;
