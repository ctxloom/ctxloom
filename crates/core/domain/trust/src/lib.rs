//! The trust domain (step 8 U1, ruling 142): the user's verdict on a
//! project's own settings, one stream per project, named
//! `projects/{harp}/trust` (D2, S58) and rooted on the UUIDv5 of that name.
//! A grant names the etag its preview showed and the etag of the settings
//! now (both the client's: nothing stamps yet, D13), and is refused stale
//! when they differ; a trust lasts until it is revoked (S23). Granting what
//! is trusted, or revoking what is not, records nothing.

#[allow(dead_code)]
mod domain {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.trust.v1.domain.rs"));
}
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
/// Each component's generated descriptor: the proto is its only declaration.
mod descriptors {
    include!(concat!(env!("OUT_DIR"), "/angzarr-descriptors.rs"));
}
/// The generated registration reads each component's first implementation at
/// `crate::default_<component>::Default<Component>`.
mod default_trust {
    pub use crate::TrustAggregate as DefaultTrust;
}
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));
mod aggregate;
mod name;
mod refusal;
mod rejection;
mod state;

pub use aggregate::TrustAggregate;
pub use domain::*;
pub use name::{trust_name, trust_root, TrustName};
pub use refusal::NotOurs;
#[cfg(any(test, feature = "test-support"))]
pub use rejection::diagnostic_samples;
pub use rejection::{TrustRejection, EN_US};
pub use state::{Trusted, TRUST_DOMAIN};

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
