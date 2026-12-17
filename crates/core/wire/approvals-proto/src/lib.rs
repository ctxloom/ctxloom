//! The approvals domain's wire types: prost messages generated from
//! `proto/ctxloom/approvals/v1` (step 8 U4). The wire form only; domain code
//! works on domain types converted from these at the boundary.

/// The generated package, nested as its proto package is.
pub mod ctxloom {
    pub mod approvals {
        // The name claim's state is generated one module up from its package's path
        // (`names::state`, re-exported there): the generated code nests no deeper than the lint
        // allows, and it names no other package's type.
        pub mod names_state {
            pub mod v1 {
                include!(concat!(
                    env!("OUT_DIR"),
                    "/ctxloom.approvals.names.state.v1.rs"
                ));
            }
        }
        pub mod names {
            pub use super::names_state as state;
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/ctxloom.approvals.names.v1.rs"));
            }
        }
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/ctxloom.approvals.v1.rs"));
        }
    }
}

/// `ctxloom.approvals.v1`.
pub use ctxloom::approvals::names;
pub use ctxloom::approvals::v1;

// The refusals' declared statuses, generated from the protos.
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
