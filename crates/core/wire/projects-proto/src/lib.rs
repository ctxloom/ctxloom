//! The projects domain's wire types: prost messages generated from
//! `proto/ctxloom/projects/v1`. They are the wire form only; domain code
//! works on domain types converted from these at the boundary.

/// The generated package, nested as its proto package is.
pub mod ctxloom {
    pub mod projects {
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
pub use ctxloom::projects::state;
pub use ctxloom::projects::v1;

// The refusals' declared statuses, generated from the protos.
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
