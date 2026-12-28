//! Whether a role's own permission settings leave claude's prompts off.
//!
//! The settings are claude's words: the permissions document itself, which the launch writes as the `permissions` of claude's
//! settings file (`drive.rs`, `user_settings`). The mode is therefore the document's own `defaultMode` (owner rulings 135, 137),
//! and a `permissions` inside the document is a key that claude does not read there. This is the one reading of that text: the
//! role's reader and the check of a start both come here, so that what a role is judged by is what claude is given.
//! Settings that do not read are not "off": the launch refuses them (`BadPermissions`).

use surface_ports::Json;

/// The modes of `defaultMode` that ask for what is not allowed (`manual` is `default`).
pub const ASKING_MODES: [&str; 4] = ["default", "manual", "acceptEdits", "plan"];

/// The modes that never ask and act: `bypassPermissions` runs all, `auto` lets a classifier approve.
pub const NO_PROMPT_MODES: [&str; 2] = ["bypassPermissions", "auto"];

/// The mode that never asks and denies instead: no prompts-off mode, and not supported by a host start yet.
pub const UNSUPPORTED_MODES: [&str; 1] = ["dontAsk"];

/// What the settings say of the mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    /// No document that reads, or no `defaultMode` in it: claude asks.
    Unset,
    /// A mode in [`ASKING_MODES`].
    Asks,
    /// A mode in [`NO_PROMPT_MODES`].
    NoPrompts,
    /// A mode in [`UNSUPPORTED_MODES`].
    Unsupported(String),
    /// A `defaultMode` that is no mode claude has (or no text).
    Unknown,
}

/// The mode of `settings`, the role's permission document.
pub fn mode(settings: Option<&str>) -> Mode {
    let Some(document) = settings.and_then(|text| Json::parse(text).ok()) else {
        return Mode::Unset;
    };
    match document.get("defaultMode") {
        None | Some(Json::Null) => Mode::Unset,
        Some(value) => match value.as_str() {
            Some(m) if ASKING_MODES.contains(&m) => Mode::Asks,
            Some(m) if NO_PROMPT_MODES.contains(&m) => Mode::NoPrompts,
            Some(m) if UNSUPPORTED_MODES.contains(&m) => Mode::Unsupported(m.to_owned()),
            _ => Mode::Unknown,
        },
    }
}

/// Whether `settings`, the role's permission document, leave the prompts off.
pub fn prompts_off(settings: Option<&str>) -> bool {
    mode(settings) == Mode::NoPrompts
}

#[cfg(test)]
#[path = "prompts.test.rs"]
mod tests;
