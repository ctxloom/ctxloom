//! The approvals domain's wire types: prost messages generated from
//! `proto/ctxloom/approvals/v1` (step 8 U4). The wire form only; domain code
//! works on domain types converted from these at the boundary.

/// The generated package, nested as its proto package is.
pub mod ctxloom {
    pub mod approvals {
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/ctxloom.approvals.v1.rs"));
            /// The session reference of the shared value types, which this
            /// package's messages carry.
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

/// `ctxloom.approvals.v1`.
pub use ctxloom::approvals::v1;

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
