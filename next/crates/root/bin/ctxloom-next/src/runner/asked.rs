//! What the runner does about companions at the start of its run: asks each registered one once, all at the same time, joins what they
//! brought to the guidance and the items that the daemon put into the order, and says what could not be had. The daemon asks none: it
//! does not know the answers, and a run's record holds them as the run was given them.
//!
//! The answer is held for the run, in memory, and is what the hooks of the run and its launch read from: a companion is not asked again
//! when a hook looks for changed guidance, and nothing of its answer is kept after the run.

use std::path::Path;
use std::sync::Arc;

use runner_wire::wire::Order;

use super::life::Host;
use crate::companions::{self, Asked};
use crate::error::{boxed, Failure, NextError};
use crate::real::{libraries_of, FileConfig};

/// What a run's runner holds of its companions and of what her settings leave out of the role.
#[derive(Clone, Default)]
pub(super) struct Held {
    pub asked: Arc<Asked>,
    /// What her own settings leave out of the role: references of fragments and servers.
    pub leave_out: Vec<String>,
}

/// The guidance of the order with the text of the blocks that the daemon put there (`plain`) replaced by `with` (the same with the
/// companions' blocks among them). None where the order's guidance does not end with `plain`: the library changed between the daemon's
/// reading and this one, and the order is left as it is.
pub(super) fn splice(guidance: &str, plain: &str, with: &str) -> Option<String> {
    let head = guidance.strip_suffix(plain)?;
    // A child's guidance begins with what it is told of its place, which the blocks follow after a blank line.
    let sep = match head.is_empty() || with.is_empty() || head.ends_with("\n\n") {
        true => "",
        false => "\n\n",
    };
    Some(format!("{head}{sep}{with}"))
}

/// What her own settings leave out of the role of `order`: none where they cannot be read or the guidance is not a library's.
pub(super) fn leave_out_of(host: &Host<'_>, order: &Order) -> Vec<String> {
    let Some(loadout) = order
        .loadout
        .as_ref()
        .filter(|l| !l.library_home.is_empty())
    else {
        return Vec::new();
    };
    FileConfig::new(Arc::clone(&host.fs), host.places.root().to_owned())
        .settings_read()
        .map(|settings| settings.leave_out_for(&loadout.role).to_vec())
        .unwrap_or_default()
}

/// A start that does not go on because of its companions.
fn refused(why: &str) -> Failure {
    boxed(NextError::RunnerFailed {
        why: format!("the companions of the run: {why}"),
    })
}

/// A start that does not go on because what a companion's guard would be judged by cannot be read at this moment: without that, nothing
/// says that the run has its guards, so it is refused as a lost guard is, and the inbox says it.
fn guard_unknown(why: &str) -> Failure {
    refused(&format!("{}: {why}", worker_ports::GUARD_LOST))
}

/// What a lost guard of a companion says, when `failure` is that: the person is told in the inbox, as for any lost guard, and not only on
/// this process's own output.
pub(super) fn guard_lost(failure: &Failure) -> Option<String> {
    failure
        .args()
        .into_iter()
        .find_map(|(name, value)| match value {
            coded_diagnostic::Arg::Str(text) if name == "why" => text
                .split_once(worker_ports::GUARD_LOST)
                .map(|(_, rest)| rest.trim_start_matches(": ").to_owned()),
            _ => None,
        })
}

fn recorded(item: &loadout::Item) -> words::wire::LoadoutItem {
    words::wire::LoadoutItem {
        kind: item.kind.word().to_owned(),
        name: item.name.clone(),
        bundle: item.bundle.clone(),
        source: item.source.clone(),
        id: item.id.clone(),
        state: item.state.word().to_owned(),
        reason: item.reason.word().to_owned(),
        reason_of: item.reason.arg().to_owned(),
    }
}

/// Asks the companions of the run that `order` begins, and amends the order with what they brought. What could not be had is said on
/// the terminal (the standard error of this process, which a terminal's runner shares with the person) and is among the items of the
/// order, and so in the run's record. An `Err` is a start that does not go on, and why.
///
/// What the companions brought is in the order from here on: in the record that the run begins with, in the text that the agent is
/// launched with, and in what its hooks compare the library with.
pub(super) async fn start(host: &Host<'_>, order: &mut Order) -> Result<Held, Failure> {
    let Some(loadout) = order.loadout.as_mut() else {
        return Ok(Held::default());
    };
    // Guidance that does not come from a library has no companions: they are the library's.
    if loadout.library_home.is_empty() {
        return Ok(Held::default());
    }
    let config = FileConfig::new(Arc::clone(&host.fs), host.places.root().to_owned());
    let settings = config.settings_read().map_err(|_| {
        guard_unknown("her settings cannot be read now, so it is not known which companions' hooks the run is to have")
    })?;
    let role = loadout.role.clone();
    let leave_out = settings.leave_out_for(&role).to_vec();
    let folder = match loadout.library_folder.is_empty() {
        true => loadout.folder.clone(),
        false => loadout.library_folder.clone(),
    };
    let libraries = libraries_of(&host.fs, host.env, &loadout.library_home);
    let (registered, said) = libraries.registered_companions(
        Path::new(&folder),
        &libraries.home_for(""),
        loadout.trusted,
        settings.companions_left_out_for(&role),
    );
    let held = |asked: Asked| Held {
        asked: Arc::new(asked),
        leave_out: leave_out.clone(),
    };
    if registered.is_empty() && said.is_empty() {
        return Ok(held(Asked::default()));
    }
    let path = host.env.utf8("PATH").unwrap_or_default().to_owned();
    let (fs, within, at) = (
        Arc::clone(&host.fs),
        settings.companions_within,
        folder.clone(),
    );
    let mut asked = tokio::task::spawn_blocking(move || {
        companions::ask(&companions::probe(within, fs), &registered, &path, &at)
    })
    .await
    .map_err(|e| refused(&format!("the companions could not be asked: {e}")))?;
    asked.said.extend(said);
    for note in asked.notes() {
        eprintln!("{}", worker_cli::plain::line(&note));
    }
    if asked.bundles.is_empty() && asked.said.is_empty() {
        return Ok(held(asked));
    }
    let given = libraries
        .run_gives(
            &role,
            Path::new(&folder),
            loadout.trusted,
            (&asked, &leave_out, &settings.allow_lost_guards_for),
        )
        .map_err(|why| refused(&why))?;
    let Some(given) = given else {
        return Err(guard_unknown(&format!(
            "the library of {} cannot be read now, so what the companions bring, their hooks that can forbid something among it, cannot be given",
            worker_cli::plain::line(&folder)
        )));
    };
    let Some(guidance) = splice(&loadout.guidance, &given.plain, &given.guidance) else {
        eprintln!(
            "the library of {} changed while the run began, so the guidance of the companions is not given at its start",
            worker_cli::plain::line(&folder)
        );
        return Ok(held(asked));
    };
    loadout.guidance = guidance;
    loadout.fragments = given.fragments;
    loadout.items = given.items.iter().map(recorded).collect();
    Ok(held(asked))
}

#[cfg(test)]
#[path = "asked.test.rs"]
mod tests;
