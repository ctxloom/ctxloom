//! The sessions domain's wire types: prost messages generated from
//! `proto/ctxloom/sessions/v1`. They are the wire form only; domain code
//! works on domain types converted from these at the boundary.

/// The generated package, nested as its proto package is.
pub mod ctxloom {
    pub mod sessions {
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

/// `ctxloom.sessions.v1`.
pub use ctxloom::sessions::v1;

/// The encoded `google.protobuf.FileDescriptorSet` of this crate's protos and
/// everything they import, as `wire` compiled them: what a store export reads
/// the package's stored messages through, by name.
pub const FILE_DESCRIPTOR_SET: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/angzarr.descriptors"));

#[cfg(test)]
#[path = "../../daemon-proto/src/type_pin_support.rs"]
mod type_pin_support;

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
