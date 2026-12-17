//! The projects domain's wire types: prost messages generated from
//! `proto/ctxloom/projects/v1`. They are the wire form only; domain code
//! works on domain types converted from these at the boundary.

/// The generated package, nested as its proto package is.
pub mod ctxloom {
    pub mod projects {
        // The name claim's state is generated one module up from its package's path
        // (`names::state`, re-exported there): the generated code nests no deeper than the lint
        // allows, and it names no other package's type.
        pub mod names_state {
            pub mod v1 {
                include!(concat!(
                    env!("OUT_DIR"),
                    "/ctxloom.projects.names.state.v1.rs"
                ));
            }
        }
        pub mod names {
            pub use super::names_state as state;
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/ctxloom.projects.names.v1.rs"));
            }
        }
        pub mod state {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/ctxloom.projects.state.v1.rs"));
            }
        }
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/ctxloom.projects.v1.rs"));
        }
    }
}

/// `ctxloom.projects.v1`.
pub use ctxloom::projects::names;
pub use ctxloom::projects::state;
pub use ctxloom::projects::v1;

// The refusals' declared statuses, generated from the protos.
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
