//! The trust domain (step 8 U1, ruling 142): the user's verdict on a
//! project's own settings, one stream per project, named
//! `projects/{harp}/trust` (D2, S58) and rooted on the UUIDv5 of that name.
//! A grant names the etag its preview showed and the etag of the settings
//! now (both the client's: nothing stamps yet, D13), and is refused stale
//! when they differ; a trust lasts until it is revoked (S23). Granting what
//! is trusted, or revoking what is not, records nothing.

#[allow(dead_code)]
pub mod domain {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.trust.v1.domain.rs"));
}
/// The aggregate's state, in the package of its own (`ctxloom.trust.state.v1`): its layer.
#[allow(dead_code, clippy::too_many_lines, clippy::large_enum_variant)]
pub mod state_layer {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.trust.state.v1.domain.rs"
    ));
}
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));
/// The status a refusal message of a type URL declares: the wire crate's table, the one source.
pub use trust_proto::refusal_status_of;
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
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
