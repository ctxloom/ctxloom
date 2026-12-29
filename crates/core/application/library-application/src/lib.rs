//! The library's read side as an application (S1): every query over the
//! project's bundles and configuration, behind the content and config ports.
//! A command is a method of [`Library`] that answers a view (data, in the
//! shape the command prints) and the notices it raised on the way; the driving
//! adapter renders both.
//!
//! - [`Library::open`] reads the configuration (layers, overrides, the
//!   engine registry) and the bundles; a bundle that cannot be read is
//!   skipped with a notice and the listing goes on.
//! - A read is a read: nothing is written or created. The write side (S2,
//!   [`write`]) plans a change, checks that what it leaves reads, and only
//!   then hands it to the ports; a refused write has written nothing, and a
//!   preview or an edit with nothing to change has written nothing either.

mod agents;
mod bundles;
mod companions;
mod config;
mod config_show;
mod distill;
mod engine_noun;
mod error;
/// In-memory ports, for this crate's tests and a driving adapter's.
#[cfg(any(test, feature = "test-support"))]
pub mod fakes;
mod items;
mod json;
mod losses;
mod materials;
mod package;
mod profiles;
mod project;
mod run;
mod search;
mod shown;
mod trust;
mod unresolved;
mod views;
pub mod write;

pub use companions::CompanionInit;
pub use config::{
    load as load_config, Config, Function, OnRun, RegisteredCompanion, OUTPUT_DIR_DEFAULT,
};
pub use config_show::{config_yaml, ConfigShown};
pub use distill::{DistillAsk, ItemDistilled, ModelAsk};
pub use engine_noun::{
    AgentSettings, AuthSetting, EngineAgent, EngineRow, EnvKey, EnvSetting, PermissionsSetting,
    RuntimeSetting, SourcedValue,
};
#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{AppError, Notice, EN_US};
pub use items::Kind as ItemKind;
pub use library::companion::{program as companion_program, State as CompanionState};
pub use library::config::engines::{
    accepted_variables, AuthSource, Drive, Sourced, APPROVAL_TIMEOUT_DEFAULT,
};
#[allow(unused_imports)]
pub use library::config::schema::{HomeOnly, HOME_ONLY};
pub use library::distill::DistilledState;
pub use library::write::mcp::McpPatch;
pub use library::write::profile::ProfileEdit;

/// ctxloom's own loadout (`GetLoadout`, step 10a U2): the daemon answers
/// its data, the edge writes it as the loadout document.
pub mod loadout {
    pub use library::write::loadout::{document, own, OwnLoadout, OwnServer};
}

/// The premise index's words and how an assembly is sectioned, for the
/// edge that renders the index after a context it was held back from (E2).
pub mod premise {
    pub use library::compose::SECTION_SEPARATOR;
    pub use library::premise::{render_on, Entry, Surface};
}
pub use losses::{AgentLosses, HookLosses, NotCarried};
pub use materials::{Materials, Rendered};
pub use package::{
    EnginePackage, PackageRequest, PackagedCommand, PackagedFile, PackagedHook, PackagedMcp,
    PackagedSkill,
};
pub use project::{
    Library, Outcome, RunSettings, TrustAsk, Words, LISTING_HINT, NO_PROJECT_HINT, PROFILE_HINT,
};
pub use run::{AssembleRequest, Previewed};
pub use search::SearchRequest;
pub use trust::{HeldBack, CTXLOOM_BUNDLE_PATH};
pub use unresolved::AgentUnresolved;
pub use views::*;
pub use write::config_set::ConfigSet;
pub use write::requests::*;
pub use write::views::*;
pub use write::{WriteError, WritePorts};

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;

#[cfg(test)]
#[path = "behaviour.test.rs"]
mod behaviour;

#[cfg(test)]
#[path = "remotes.test.rs"]
mod remotes;

#[cfg(test)]
#[path = "companions.test.rs"]
mod companion_tests;
