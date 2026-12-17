//! The user-settings domain: the user's own
//! engine settings files (claude's `settings.json`, opencode's config and
//! `model.json`) are one stream of their own, `users/me/settings`. A scan
//! is a FACT (`RecordSettingsObserved`, keyed by kind, content id and the
//! stream head the scan read), and
//! the aggregate records a `SettingsObserved` only when a file's content
//! differs from what the stream holds, so a launch reads the fold and says
//! the sequence it read. A fact is never refused: this domain has no
//! command and no refusal.

#[allow(dead_code)]
mod domain {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.settings.v1.domain.rs"));
}
/// The aggregate's state, in the package of its own (`ctxloom.settings.state.v1`): its layer.
#[allow(dead_code, clippy::too_many_lines, clippy::large_enum_variant)]
pub mod state_layer {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.settings.state.v1.domain.rs"
    ));
}
include!(concat!(env!("OUT_DIR"), "/refusals.rs"));
/// The status a refusal message of a type URL declares: the wire crate's table, the one source.
pub use user_settings_proto::refusal_status_of;
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
/// The generated registration reads each component's first implementation at
/// `crate::default_<component>::Default<Component>`.
mod default_user_settings {
    pub use crate::SettingsAggregate as DefaultUserSettings;
}
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));
mod aggregate;
mod name;
mod state;

pub use aggregate::SettingsAggregate;
pub use domain::*;
pub use name::{settings_root, SETTINGS_NAME};
pub use state::{ObservedFile, UserSettings, SETTINGS_DOMAIN};
