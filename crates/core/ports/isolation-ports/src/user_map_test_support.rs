//! Compiled only in tests and under `test-support`, through `#[path]`: the
//! test-only way to make a [`UserMap`] (design G8b exempts this file by path).

use super::{Access, HomeView, UserMap};

impl UserMap {
    /// A read-only, masked map of `host` for a test.
    pub fn for_test(host: &str) -> UserMap {
        UserMap {
            host: host.to_string(),
            to: None,
            access: Access::Ro,
            ctxloom_home: HomeView::Masked,
        }
    }

    /// A map of `host` with the given access and view of the ctxloom home.
    pub fn for_test_with(host: &str, access: Access, ctxloom_home: HomeView) -> UserMap {
        UserMap {
            host: host.to_string(),
            to: None,
            access,
            ctxloom_home,
        }
    }
}
