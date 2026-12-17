//! The runs domain's wire types: prost messages generated from
//! `proto/ctxloom/runs/v1`. The wire form only; domain code works on domain
//! types converted from these at the boundary.

/// The generated package, nested as its proto package is.
pub mod ctxloom {
    pub mod runs {
        pub mod distill {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/ctxloom.runs.distill.v1.rs"));
            }
        }
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/ctxloom.runs.v1.rs"));
            // The shared value types this package's messages carry. The runs
            // code keeps the names it already uses for them.
            pub use super::super::r#type::v1::Delivery as TurnDelivery;
            pub use super::super::r#type::v1::SessionRef as Requester;
            pub use super::super::r#type::v1::TurnFailureClass;
        }
    }
    /// The option types of `ctxloom.approvals.v1`, which a run's asks carry,
    /// generated here for this crate's own use.
    pub mod approvals {
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/ctxloom.approvals.v1.rs"));
            pub use super::super::r#type::v1::SessionRef;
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

/// `ctxloom.runs.v1`.
pub use ctxloom::runs::distill;
pub use ctxloom::runs::v1;

// The refusals' declared statuses, generated from the protos.
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));

#[cfg(test)]
#[path = "../../daemon-proto/src/type_pin_support.rs"]
mod type_pin_support;

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
