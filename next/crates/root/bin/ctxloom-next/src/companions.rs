//! The companions of a run: the programs that the person registered, asked once for each run by its runner for the bundle that each
//! one brings, all at the same time and each within the time of the person's own setting. Nothing is kept of an answer beyond the run
//! that asked: not at each hook, not in the daemon, no cache.
//!
//! A companion is one more source of bundles, named `bin-companion-NAME`. What it brings enters the library as any bundle does
//! (`gives`), so leaving out, order, recording and showing do not know where it came from. One that is not installed, ends with an error,
//! does not end, is silent or prints no loadout is said and the run goes on without its bundle: never a refusal.
//!
//! Whom a companion is for is the person's own: it stands in her `config.json`, by role (`companions.left-out`), and a project's files
//! cannot say it. A project registers a companion only once it is trusted, and can never turn off one of hers. A program that is only
//! installed, and not registered, is never run.
//!
//! The program is asked with an environment of `PATH`, which finds it, and what `ASKED_WITH` names for it, if the person set it: none of the runner's own variables (the child's
//! login among them) is handed through. What a companion printed is never put into a message, a record or a log: only the word that says
//! how it failed.

use std::time::Duration;

use companion_probe::ProcessProbe;
use ctxloom_ports::{CompanionLoadout, CompanionProbe, ProbeSite};
use library::catalog::Catalog;
use library::loadout::{parse_loadout, ContainerLoadout};
use library::model::Bundle;
use loadout::{Item, Kind, Reason, State};

/// The names of bundles that are kept for the companions: no other bundle may have one.
pub(crate) const KEPT: &str = "bin-companion-";

/// The most that a companion's program may answer. `[inferred]` Its own loadouts are 14 and 23 KB.
const MOST_ANSWERED: usize = 4 * 1024 * 1024;

/// The name of the bundle that the companion registered as `name` brings.
pub(crate) fn bundle_name(name: &str) -> String {
    format!("{KEPT}{name}")
}

/// Whether a bundle of this name is kept for companions.
pub(crate) fn is_kept(bundle: &str) -> bool {
    bundle.starts_with(KEPT)
}

/// Who registered a companion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    /// The person's own files: her library of this machine.
    Person,
    /// A project's files, and the project is trusted.
    Project,
}

/// A companion that a run is to ask: the name it is registered under, and who registered it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Registered {
    pub name: String,
    pub by: By,
}

/// What was asked of the companions of one run.
#[derive(Clone, Debug, Default)]
pub(crate) struct Asked {
    /// Each companion that answered: the name it is registered under, and the bundle it brought.
    pub bundles: Vec<(String, Bundle)>,
    /// What each companion that answered needs inside a container, as it worked it out for this start.
    pub containers: Vec<(String, ContainerLoadout)>,
    /// What is to be said of the companions: one that could not be had, and what a project's files may not say.
    pub said: Vec<Item>,
}

impl Asked {
    /// The catalog with the companions' bundles in it, each as `bin-companion-NAME`.
    pub(crate) fn join(&self, catalog: Catalog) -> Catalog {
        if self.bundles.is_empty() {
            return catalog;
        }
        catalog.with_companions_named(
            self.bundles
                .iter()
                .map(|(name, bundle)| (name.clone(), bundle_name(name), bundle.clone()))
                .collect(),
        )
    }

    /// The item that says that a project's files turn the companion `name` off, which they may not say: it is given all the same.
    pub(crate) fn project_cannot_say(name: &str) -> Item {
        said(name, State::Given, Reason::ProjectCannotSay)
    }

    /// What is said of them, one line each.
    pub(crate) fn notes(&self) -> Vec<String> {
        self.said.iter().map(Item::say).collect()
    }
}

fn said(name: &str, state: State, reason: Reason) -> Item {
    Item {
        kind: Kind::Companion,
        name: name.to_owned(),
        bundle: String::new(),
        source: String::new(),
        id: String::new(),
        state,
        reason,
    }
}

/// The item that says a companion's program answered in the way `answer` was.
fn answered(name: &str, answer: CompanionLoadout) -> Result<(Bundle, ContainerLoadout), Box<Item>> {
    let missing = |reason| Err(Box::new(said(name, State::Missing, reason)));
    match answer {
        CompanionLoadout::Loaded(text) => match parse_loadout(&text) {
            Ok(loadout) => Ok((loadout.run, loadout.container)),
            // The parser's own words quote the text it was given: they are not kept.
            Err(_) => missing(Reason::CompanionUnreadable),
        },
        CompanionLoadout::Absent => missing(Reason::CompanionNotInstalled),
        CompanionLoadout::NoLoadout(_) => missing(Reason::CompanionFailed),
        CompanionLoadout::Silent => missing(Reason::CompanionSilent),
        CompanionLoadout::ProbeFailed(_) => missing(Reason::CompanionDidNotEnd),
    }
}

/// The probe for programs that are asked once for a run: `within` to answer, and the program is ended with all that it started whether it
/// ended itself or not.
pub(crate) fn probe(
    within: Duration,
    fs: std::sync::Arc<dyn file_system::Fs>,
) -> impl CompanionProbe + Sync {
    ProcessProbe::new(within, fs, os::host().flavor()).strict(MOST_ANSWERED)
}

/// The variables of the person's own environment that a companion is asked with, named one by one for the companion: what decides where
/// its data lies, so that the agent works on the list that the person does. No login, and never the whole environment. A companion
/// cannot say this itself yet, so it stands here by its name. `[inferred]`
const ASKED_WITH: [(&str, &[&str]); 1] = [("taskloom", &["TASKLOOM_HOME"])];

/// What the person's environment holds of the variables that some companion is asked with.
pub(crate) fn passed_from(env: &process_env::EnvSnapshot) -> Vec<(String, String)> {
    ASKED_WITH
        .iter()
        .flat_map(|(_, names)| names.iter())
        .filter_map(|name| {
            let value = env.utf8(name).filter(|v| !v.is_empty())?;
            Some(((*name).to_owned(), value.to_owned()))
        })
        .collect()
}

/// Asks every companion of `registered` for its loadout, all at the same time, and answers in their order. `path` is the `PATH` that finds
/// a program, and the whole of its environment; `folder` is the folder it runs in.
pub(crate) fn ask<P: CompanionProbe + Sync>(
    probe: &P,
    registered: &[Registered],
    path: &str,
    folder: &str,
    person: &[(String, String)],
) -> Asked {
    // Each is given `PATH`, and the variables that it is named for and the person has set.
    let sites: Vec<ProbeSite> = registered
        .iter()
        .map(|r| {
            let mut env = vec![("PATH".to_owned(), path.to_owned())];
            let names = ASKED_WITH
                .iter()
                .find(|(companion, _)| *companion == r.name)
                .map_or(&[][..], |(_, names)| names);
            env.extend(
                person
                    .iter()
                    .filter(|(n, _)| names.contains(&n.as_str()))
                    .cloned(),
            );
            ProbeSite {
                env,
                cwd: folder.to_owned(),
            }
        })
        .collect();
    let answers: Vec<CompanionLoadout> = std::thread::scope(|scope| {
        let asking: Vec<_> = registered
            .iter()
            .zip(&sites)
            .map(|(r, site)| {
                let program = library::companion::program(&r.name);
                scope.spawn(move || probe.loadout(&program, site))
            })
            .collect();
        asking
            .into_iter()
            .map(|asking| {
                asking
                    .join()
                    .unwrap_or_else(|_| CompanionLoadout::ProbeFailed("it was not asked".into()))
            })
            .collect()
    });
    let mut asked = Asked::default();
    for (r, answer) in registered.iter().zip(answers) {
        match answered(&r.name, answer) {
            Ok((bundle, container)) => {
                asked.bundles.push((r.name.clone(), bundle));
                asked.containers.push((r.name.clone(), container));
            }
            Err(item) => asked.said.push(*item),
        }
    }
    asked
}

#[cfg(test)]
#[path = "companions.test.rs"]
mod tests;
