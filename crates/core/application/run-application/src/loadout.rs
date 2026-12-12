//! What a session's run was planned to draw on (step 10c U13): its
//! loadout, recorded on its session once it is planned, so a change to a
//! bundle it names is told the session.

use runs::Loadout;

/// `names` each once, in the order first named.
fn once(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for name in names {
        if !name.is_empty() && !kept.contains(&name) {
            kept.push(name);
        }
    }
    kept
}

/// The bundle a loadout names for `bundle`, a plan's reference to it: a
/// local bundle (`ctxloom+local:<b>`) as its tree holds it, the directory
/// a change's path is under (`content/bundles/v2/<b>/`), which is how a
/// change is judged against the loadout; any other as it is referenced (a
/// companion's or a remote's bundle is in no tree).
fn loadout_bundle(bundle: &str) -> String {
    match library::refs::Parts::parse(bundle) {
        Ok(parts) if parts.class == library::refs::SourceClass::Local => parts.bundle,
        _ => bundle.to_string(),
    }
}

/// The loadout of a plan of `agent` over `profiles` whose fragments are
/// `fragments` (references, `<bundle>#fragments/<name>`), each bundle
/// named as [`loadout_bundle`] names it.
pub fn loadout_of_plan(agent: &str, profiles: &[String], fragments: &[String]) -> Loadout {
    let bundles = fragments.iter().filter_map(|reference| {
        reference
            .split_once('#')
            .map(|(bundle, _)| loadout_bundle(bundle))
    });
    Loadout {
        agent: agent.to_string(),
        profiles: profiles.to_vec(),
        bundles: once(bundles),
        ..Loadout::default()
    }
}

/// The library trees' files as they stood when a run began to be planned,
/// which turns the loadout the plan names (agent, profiles, bundles) into the
/// one the run records: its trees, and each file a bundle of it draws on with
/// the content id read then. Read BEFORE the plan, so a file changed while
/// the context is assembled is past the id the loadout holds, and is owed.
pub type Snapshot = Box<dyn FnOnce(runs::Loadout) -> runs::Loadout + Send>;

/// Where the files a run's loadout names are read: the daemon's record of the
/// library trees. A run with none records the names alone, and no change to a
/// library is told it.
pub trait LoadoutSource: Send + Sync {
    /// The trees of the project named `project_harp` (each checkout's, and
    /// the home's), as they stand now.
    fn snapshot(&self, project_harp: &str) -> Snapshot;
}

#[cfg(test)]
#[path = "loadout.test.rs"]
mod tests;
