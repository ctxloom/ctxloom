//! The sessions domain's wire types: prost messages generated from
//! `proto/ctxloom/sessions/v1`. They are the wire form only; domain code
//! works on domain types converted from these at the boundary.

/// The generated package, nested as its proto package is.
pub mod ctxloom {
    pub mod sessions {
        // The name claims' state is generated one module up from its package's path
        // (`names::state`, re-exported there): the generated code nests no deeper than the lint
        // allows, and it names no other package's type.
        pub mod names_state {
            pub mod v1 {
                include!(concat!(
                    env!("OUT_DIR"),
                    "/ctxloom.sessions.names.state.v1.rs"
                ));
            }
        }
        pub mod names {
            pub use super::names_state as state;
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/ctxloom.sessions.names.v1.rs"));
            }
        }
        pub mod state {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/ctxloom.sessions.state.v1.rs"));
            }
        }
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/ctxloom.sessions.v1.rs"));
            // The shared value types this package's messages carry.
            pub use super::super::r#type::v1::{Delivery, SessionRef};
        }
    }
    /// The shared value types of `ctxloom.type.v1`
    /// (`proto/ctxloom/type/v1`), generated here for this crate's own use.
    pub mod r#type {
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/ctxloom.r#type.v1.rs"));
        }
    }
}

pub use ctxloom::sessions::names;
pub use ctxloom::sessions::state;
/// `ctxloom.sessions.v1`.
pub use ctxloom::sessions::v1;

// The refusals' declared statuses, generated from the protos.
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));

#[cfg(test)]
#[path = "../../daemon-proto/src/type_pin_support.rs"]
mod type_pin_support;

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
