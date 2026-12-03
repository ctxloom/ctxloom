//! The isolation section's home-only readers (design r11 4.6): the directory
//! maps of a project and the WSL distribution. Each is a pure parse of the
//! HOME layer's text alone, never of the merged configuration: overrides and
//! a project's layer cannot reach them.

use angzarr_yaml::Value;

/// May a map's container write to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    ReadWrite,
}

/// What a map shows of a ctxloom home it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeView {
    Masked,
    AsIs,
}

/// One directory map as the home layer says it: `host` with `~` expanded
/// against the user's home, the container path if one was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawMap {
    pub host: String,
    pub to: Option<String>,
    pub access: Access,
    pub ctxloom_home: HomeView,
}

/// The maps `home_text` says for `project_id`: none when the project has no
/// entry, an entry with an empty list when it has no maps. An entry without a
/// `host` is no map. `user_home` is what `~` means.
pub fn maps_of(home_text: &str, user_home: &str, project_id: &str) -> Option<Vec<RawMap>> {
    let doc = angzarr_yaml::parse(home_text).ok()?;
    let entry = doc.get("isolation")?.get("projects")?.get(project_id)?;
    let Some(Value::Seq(maps)) = entry.get("maps") else {
        return Some(Vec::new());
    };
    Some(
        maps.iter()
            .filter_map(|map| raw_map(map, user_home))
            .collect(),
    )
}

fn raw_map(map: &Value, user_home: &str) -> Option<RawMap> {
    let text = |key: &str| map.get(key).and_then(Value::as_str);
    Some(RawMap {
        host: expanded(text("host")?, user_home),
        to: text("to").map(str::to_string),
        access: if text("access") == Some("rw") {
            Access::ReadWrite
        } else {
            Access::ReadOnly
        },
        ctxloom_home: if text("ctxloom_home") == Some("as-is") {
            HomeView::AsIs
        } else {
            HomeView::Masked
        },
    })
}

/// `host` with a leading `~` or `~/` taken for the user's home.
fn expanded(host: &str, user_home: &str) -> String {
    let rest = if host == "~" {
        Some("")
    } else {
        host.strip_prefix("~/")
    };
    match rest {
        Some("") => user_home.to_string(),
        Some(below) => format!("{}/{below}", user_home.trim_end_matches('/')),
        None => host.to_string(),
    }
}

/// The WSL distribution the home text names, if it names one.
pub fn wsl_distro_of(home_text: &str) -> Option<String> {
    let doc = angzarr_yaml::parse(home_text).ok()?;
    let name = doc.get("isolation")?.get("wsl_distro")?.as_str()?;
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
#[path = "isolation.test.rs"]
mod tests;
