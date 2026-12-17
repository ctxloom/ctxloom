//! The tree-viewers domain's prost types, generated into `OUT_DIR` with
//! angzarr's settings. Generated code is never committed.

/// The generated package, nested as its proto package is.
pub mod ctxloom {
    pub mod tree_viewers {
        pub mod state {
            pub mod v1 {
                include!(concat!(
                    env!("OUT_DIR"),
                    "/ctxloom.tree_viewers.state.v1.rs"
                ));
            }
        }
        pub mod v1 {
            include!(concat!(env!("OUT_DIR"), "/ctxloom.tree_viewers.v1.rs"));
        }
    }
}

/// `ctxloom.tree_viewers.v1`.
pub use ctxloom::tree_viewers::state;
pub use ctxloom::tree_viewers::v1;

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
