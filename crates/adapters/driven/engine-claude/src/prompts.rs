//! Whether a role's own permission settings leave claude's prompts off.
//!
//! The settings are claude's words (a role hands them over as text and ctxloom reads none of them); this one reading is the
//! adapter's, since a role whose prompts are off is refused on the host unless a setting allows it. The mode is the document's
//! `permissions.defaultMode` (owner rulings 135, 137); `bypassPermissions` is the mode in which claude asks nothing.
//! Settings that do not read are not "off": the launch refuses them (`BadPermissions`).

use surface_ports::Json;

/// The `permissions.defaultMode` in which claude asks for nothing.
const BYPASS: &str = "bypassPermissions";

/// Whether `settings`, the role's permission document, leave the prompts off.
pub fn prompts_off(settings: Option<&str>) -> bool {
    let Some(document) = settings.and_then(|text| Json::parse(text).ok()) else {
        return false;
    };
    document
        .get("permissions")
        .and_then(|permissions| permissions.get("defaultMode"))
        .and_then(Json::as_str)
        == Some(BYPASS)
}

#[cfg(test)]
#[path = "prompts.test.rs"]
mod tests;
