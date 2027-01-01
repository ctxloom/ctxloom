//! What the runner does about companions at the start of its run: asks each registered one once, all at the same time, joins what they
//! brought to the guidance and the items that the daemon put into the order, and says what could not be had. The daemon asks none: it
//! does not know the answers, and a run's record holds them as the run was given them.
//!
//! The answer is held for the run, in memory, and is what the hooks of the run and its launch read from: a companion is not asked again
//! when a hook looks for changed guidance, and nothing of its answer is kept after the run.

use std::path::Path;
use std::sync::Arc;

use crate::companions::{self, Asked};
use crate::library::RunGives;
use crate::real::FileConfig;

/// What a run's runner holds of its companions and of what her settings leave out of the role.
#[derive(Clone, Default)]
pub(crate) struct Held {
    pub asked: Arc<Asked>,
    /// What her own settings leave out of the role: references of fragments and servers.
    pub leave_out: Vec<String>,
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
    /// The variables of the person's environment that some companion is asked with (`companions::passed_from`).
    pub passed: Vec<(String, String)>,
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
            passed: companions::passed_from(env),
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
/// `Err` is a start that does not go on, and why.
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
        &at.passed,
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

#[cfg(test)]
#[path = "asked.test.rs"]
mod tests;
