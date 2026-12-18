//! The daemon seals the ONE call of a child launch: the handler the user's
//! gate hands each `LaunchChild` to before it reaches the owner aggregate.
//!
//! The caller sent the launch whole, its environment in the clear. What a
//! child may be given of that environment is its engine's allowlist, its
//! engine block's `env`, its credential source's variables and the permits
//! (`run_ports::launcher_environment`, by the child's engine), read from the
//! child's project's dry run; where its launcher finds its user's settings is
//! the launch's [`crate::SETTINGS_PLACES`]. Each value of it is sealed to the
//! project's key set (the existing [`run_ports::Sealing`], unchanged), bound to
//! its variable, and the engine is resolved (none asked: its agent's
//! configured one, else the config's default engine). Judging the child (its
//! credential, its untrusted settings, a plan that does not read) is the
//! Start's, after its mint: it ends the child `launch-failed`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sessions::{AgentLaunch, ChildEnvEntry, LaunchChild};

/// Seals the launch a client sent, in the project's key set.
pub struct ApiLaunchSealing {
    home: PathBuf,
    temp: PathBuf,
    /// The engines a child is hosted on: their names and credentials.
    engines: Vec<daemon_application::HostedEngine>,
    /// Seals a value to its project's key and variable.
    sealing: Arc<dyn run_ports::Sealing>,
    /// What the user trusts: a child's own project-only settings apply to its
    /// plan only then (step 8 U2).
    trusts: trust_index::TrustIndexes,
}

/// The daemon's launch sealing over `home` and `temp`, the `engines` children
/// are hosted on, the project key set `sealing` and the `trusts` the user gave.
pub fn launch_sealing(
    (home, temp): (&Path, &Path),
    engines: &[daemon_application::HostedEngine],
    sealing: Arc<dyn run_ports::Sealing>,
    trusts: trust_index::TrustIndexes,
) -> Arc<dyn runs_application::LaunchSealing> {
    Arc::new(ApiLaunchSealing {
        home: home.to_path_buf(),
        temp: temp.to_path_buf(),
        engines: engines.to_vec(),
        sealing,
        trusts,
    })
}

/// What a child's plan says it may be given.
struct Content {
    engine: String,
    env: BTreeMap<String, String>,
    launcher: BTreeMap<String, String>,
}

impl ApiLaunchSealing {
    /// The child's project's dry run, in the environment the launch sent: the
    /// engine it is planned on and what it may be given. Where the project's
    /// configuration cannot be planned (an agent it does not define, a file
    /// that does not read) the child is given NOTHING of the environment and
    /// the engine asked (else the one a child is hosted on): the launch is
    /// admitted and the Start judges it, ending the child `launch-failed` with
    /// the plan's own code, as every child's pre-launch checks end it.
    fn content(&self, asked: &LaunchChild, launch: &AgentLaunch) -> Content {
        // Keyed as the platform compares names (uppercase on Windows), as a
        // run's environment is (`os::Flavor::env_key`).
        let flavor = os::host().flavor();
        let caller: BTreeMap<String, String> = launch
            .env
            .iter()
            .filter(|entry| !entry.plain.is_empty())
            .map(|entry| (flavor.env_key(&entry.name), entry.plain.clone()))
            .collect();
        let trusted = self.trusts.index().trusts(&asked.child_project_id);
        let Ok(previewed) = crate::child_plan_typed(
            &self.home,
            &self.temp,
            &launch.engine,
            &launch.agent,
            &asked.child_root,
            &caller,
            trusted,
        ) else {
            return Content {
                engine: match launch.engine.is_empty() {
                    true => session_policies::CHILD_ENGINE.to_string(),
                    false => launch.engine.clone(),
                },
                env: BTreeMap::new(),
                launcher: crate::settings_places(&caller),
            };
        };
        // None asked: the engine the plan resolved for the agent (its own,
        // else the config's default engine).
        let engine = match launch.engine.is_empty() {
            true => previewed.plan.engine.clone(),
            false => launch.engine.clone(),
        };
        let drivable: Vec<String> = self
            .engines
            .iter()
            .map(|engine| engine.name().to_string())
            .collect();
        let hosted = self.engines.iter().find(|hosted| hosted.name() == engine);
        let base = hosted.map_or(run_ports::Credentials::NONE, |hosted| {
            hosted.engine.credentials()
        });
        let child = run_application::hosted_child(
            &previewed,
            &engine,
            &drivable,
            base,
            hosted.map(|hosted| &*hosted.engine),
            &caller,
        );
        let env = hosted.map_or_else(Default::default, |hosted| {
            run_ports::launcher_environment(&*hosted.engine, &child.settings, &caller)
        });
        Content {
            engine,
            env,
            launcher: crate::settings_places(&caller),
        }
    }
}

impl runs_application::LaunchSealing for ApiLaunchSealing {
    /// Made on the blocking side: the gate stamps on the coordinator's async
    /// path, where a read model's lock (the trust index, and the session
    /// index the key set is found through) is never taken off the blocking
    /// side (a worker that waits on one parks, and the daemon answers nothing
    /// once all are). On a multi-thread runtime the worker hands its queue on
    /// while it works (`block_in_place`); a current-thread one has no other
    /// worker to park.
    fn sealed(&self, asked: &LaunchChild) -> Option<AgentLaunch> {
        let work = || held_projection::blocking_side::run(|| self.seal(asked));
        match tokio::runtime::Handle::try_current() {
            Ok(runtime)
                if runtime.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread =>
            {
                tokio::task::block_in_place(work)
            }
            _ => work(),
        }
    }
}

impl ApiLaunchSealing {
    /// `asked`'s launch, its environment filtered and sealed.
    fn seal(&self, asked: &LaunchChild) -> Option<AgentLaunch> {
        let launch = asked.launch.as_ref()?;
        let content = self.content(asked, launch);
        let env = content
            .env
            .iter()
            .map(|(name, value)| {
                self.sealing
                    .seal(
                        &asked.child_project_id,
                        &daemon_application::child_env_field(name),
                        value.as_bytes(),
                    )
                    .ok()
                    .map(|sealed| ChildEnvEntry {
                        name: name.clone(),
                        sealed,
                        plain: String::new(),
                    })
            })
            .collect::<Option<Vec<_>>>()?;
        let settings_places = content
            .launcher
            .into_iter()
            .map(|(name, plain)| ChildEnvEntry {
                name,
                sealed: Vec::new(),
                plain,
            })
            .collect();
        Some(AgentLaunch {
            engine: content.engine,
            env,
            settings_places,
            // What an owned child is granted: the daemon's evidence, never the
            // client's.
            grant: Some(sessions::owned_child_grant()),
            ..launch.clone()
        })
    }
}
