//! What the runner does about companions at the start of its run: asks each registered one once, all at the same time, joins what they
//! brought to the guidance and the items that the daemon put into the order, and says what could not be had. The daemon asks none: it
//! does not know the answers, and a run's record holds them as the run was given them.
//!
//! The answer is held for the run, in memory, and is what the hooks of the run and its launch read from: a companion is not asked again
//! when a hook looks for changed guidance, and nothing of its answer is kept after the run.

use std::path::Path;
use std::sync::Arc;

use runner_wire::wire::Order;

use crate::companions::{self, Asked};
use crate::error::{boxed, Failure, NextError};
use crate::library::RunGives;
use crate::real::FileConfig;
use crate::runner::Host;

/// What a run's runner holds of its companions and of what her settings leave out of the role.
#[derive(Clone, Default)]
pub(crate) struct Held {
    pub asked: Arc<Asked>,
    /// What her own settings leave out of the role: references of fragments and servers.
    pub leave_out: Vec<String>,
}

/// The guidance of the order with the text of the blocks that the daemon put there (`plain`) replaced by `with` (the same with the
/// companions' blocks among them). None where the order's guidance does not end with `plain`: the library changed between the daemon's
/// reading and this one, and the order is left as it is.
pub(crate) fn splice(guidance: &str, plain: &str, with: &str) -> Option<String> {
    let head = guidance.strip_suffix(plain)?;
    // A child's guidance begins with what it is told of its place, which the blocks follow after a blank line.
    let sep = match head.is_empty() || with.is_empty() || head.ends_with("\n\n") {
        true => "",
        false => "\n\n",
    };
    Some(format!("{head}{sep}{with}"))
}

/// What her own settings leave out of the role of `order`: none where they cannot be read or the guidance is not a library's.
pub(crate) fn leave_out_of(host: &Host<'_>, order: &Order) -> Vec<String> {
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

/// What a lost guard of a companion says, when `failure` is that: the person is told in the inbox, as for any lost guard, and not only on
/// this process's own output.
pub(crate) fn guard_lost(failure: &Failure) -> Option<String> {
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

/// Where the companions of a run are asked from: the files and the places of this process. Plain data, so that the daemon's start-maker and
/// a runner ask the same way.
#[derive(Clone)]
pub(crate) struct Where {
    pub fs: Arc<dyn file_system::Fs>,
    /// The `PATH` that finds a companion's program, and the whole of its environment.
    pub path: String,
    pub user_home: Option<std::path::PathBuf>,
    pub temp: std::path::PathBuf,
    /// The data directory, where her settings are.
    pub root: std::path::PathBuf,
}

impl Where {
    pub(crate) fn of(
        fs: &Arc<dyn file_system::Fs>,
        env: &process_env::EnvSnapshot,
        root: &Path,
    ) -> Where {
        Where {
            fs: Arc::clone(fs),
            path: env.utf8("PATH").unwrap_or_default().to_owned(),
            user_home: env.var("HOME").map(std::path::PathBuf::from),
            temp: env.temp_dir().to_path_buf(),
            root: root.to_owned(),
        }
    }

    pub(crate) fn libraries(&self, handed: &str) -> crate::library::Libraries {
        let (home, user_home, temp) =
            crate::real::library_places_of(self.user_home.clone(), &self.temp, handed);
        crate::library::Libraries::new(Arc::clone(&self.fs), home, user_home, temp)
    }
}

/// What a start asks of its companions: the role, the folder whose library it is read from, and what the daemon judged of it.
pub(crate) struct Wants<'a> {
    pub role: &'a str,
    pub folder: &'a str,
    pub trusted: bool,
    pub library_home: &'a str,
}

/// What came of asking the companions of one run.
pub(crate) struct Gathered {
    pub held: Held,
    /// What could not be had, one line each: said on the person's screen, as the run's items say it.
    pub notes: Vec<String>,
    /// What the role is given with what they brought; none where no companion brought anything and none is said.
    pub given: Option<RunGives>,
}

/// Asks the companions of a run of `wants.role`, all at the same time, and works out what the role is given with what they brought. An
/// `Err` is a start that does not go on, and why (a lost guard is known by [`guard_lost`] in the words).
///
/// It blocks: the companions are programs that are waited for, each within her own time.
pub(crate) fn gather(at: &Where, wants: &Wants<'_>) -> Result<Gathered, String> {
    // Guidance that does not come from a library has no companions: they are the library's.
    if wants.library_home.is_empty() {
        return Ok(Gathered {
            held: Held::default(),
            notes: Vec::new(),
            given: None,
        });
    }
    let config = FileConfig::new(Arc::clone(&at.fs), at.root.clone());
    let settings = config.settings_read().map_err(|_| {
        guard_unknown_text("her settings cannot be read now, so it is not known which companions' hooks the run is to have")
    })?;
    let role = wants.role.to_owned();
    let leave_out = settings.leave_out_for(&role).to_vec();
    let folder = wants.folder.to_owned();
    let libraries = at.libraries(wants.library_home);
    let (registered, said) = libraries.registered_companions(
        Path::new(&folder),
        &libraries.home_for(""),
        wants.trusted,
        settings.companions_left_out_for(&role),
    );
    let held = |asked: Asked| Held {
        asked: Arc::new(asked),
        leave_out: leave_out.clone(),
    };
    if registered.is_empty() && said.is_empty() {
        return Ok(Gathered {
            held: held(Asked::default()),
            notes: Vec::new(),
            given: None,
        });
    }
    let mut asked = companions::ask(
        &companions::probe(settings.companions_within, Arc::clone(&at.fs)),
        &registered,
        &at.path,
        &folder,
    );
    asked.said.extend(said);
    let notes = asked.notes();
    if asked.bundles.is_empty() && asked.said.is_empty() {
        return Ok(Gathered {
            held: held(asked),
            notes,
            given: None,
        });
    }
    let given = libraries
        .run_gives(
            &role,
            Path::new(&folder),
            wants.trusted,
            (&asked, &leave_out, &settings.allow_lost_guards_for),
        )?
        .ok_or_else(|| {
            guard_unknown_text(&format!(
                "the library of {} cannot be read now, so what the companions bring, their hooks that can forbid something among it, cannot be given",
                worker_cli::plain::line(&folder)
            ))
        })?;
    Ok(Gathered {
        held: held(asked),
        notes,
        given: Some(given),
    })
}

/// The words of a start that does not go on because of its companions, for the one place that makes them.
fn guard_unknown_text(why: &str) -> String {
    format!("{}: {why}", worker_ports::GUARD_LOST)
}

/// Asks the companions of the run that `order` begins, and amends the order with what they brought. What could not be had is said on
/// the terminal (the standard error of this process, which a terminal's runner shares with the person) and is among the items of the
/// order, and so in the run's record. An `Err` is a start that does not go on, and why.
///
/// What the companions brought is in the order from here on: in the record that the run begins with, in the text that the agent is
/// launched with, and in what its hooks compare the library with.
pub(crate) async fn start(host: &Host<'_>, order: &mut Order) -> Result<Held, Failure> {
    let Some(loadout) = order.loadout.as_mut() else {
        return Ok(Held::default());
    };
    let folder = match loadout.library_folder.is_empty() {
        true => loadout.folder.clone(),
        false => loadout.library_folder.clone(),
    };
    let said_folder = folder.clone();
    let at = Where::of(&host.fs, host.env, host.places.root());
    let (role, trusted, library_home) = (
        loadout.role.clone(),
        loadout.trusted,
        loadout.library_home.clone(),
    );
    let gathered = tokio::task::spawn_blocking(move || {
        gather(
            &at,
            &Wants {
                role: &role,
                folder: &folder,
                trusted,
                library_home: &library_home,
            },
        )
    })
    .await
    .map_err(|e| refused(&format!("the companions could not be asked: {e}")))?
    .map_err(|why| refused(&why))?;
    for note in &gathered.notes {
        eprintln!("{}", worker_cli::plain::line(note));
    }
    let Some(given) = gathered.given else {
        return Ok(gathered.held);
    };
    let Some(guidance) = splice(&loadout.guidance, &given.plain, &given.guidance) else {
        eprintln!(
            "the library of {} changed while the run began, so the guidance of the companions is not given at its start",
            worker_cli::plain::line(&said_folder)
        );
        return Ok(gathered.held);
    };
    loadout.guidance = guidance;
    loadout.fragments = given.fragments;
    loadout.items = given.items.iter().map(recorded).collect();
    Ok(gathered.held)
}

#[cfg(test)]
#[path = "asked.test.rs"]
mod tests;
