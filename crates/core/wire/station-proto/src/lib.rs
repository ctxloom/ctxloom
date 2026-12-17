//! The station domain's wire types: prost messages generated from
//! `proto/ctxloom/station/v1` (step 8 U1). The wire form only; domain code
//! works on domain types converted from these at the boundary.

/// The generated package, nested as its proto package is.
pub mod ctxloom {
    pub mod station {
        pub mod state {
            pub mod v1 {
                include!(concat!(env!("OUT_DIR"), "/ctxloom.station.state.v1.rs"));
            }
        }
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/ctxloom.station.v1.rs"));
        }
    }
}

/// `ctxloom.station.v1`.
pub use ctxloom::station::state;
pub use ctxloom::station::v1;

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
