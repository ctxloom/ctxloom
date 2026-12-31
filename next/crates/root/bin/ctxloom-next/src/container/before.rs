//! The check before a one-off request in a container: everything that the start needs and is missing, said at once, before the daemon
//! is asked for anything. It makes nothing and builds nothing.

use std::path::Path;
use std::sync::Arc;

use container_app::{Containers, Needs};
use file_system::Fs;
use process_env::EnvSnapshot;
use worker_host::Places;
use worker_ports::outside::Config as _;

use crate::error::{boxed, Failure, NextError};
use crate::messages::say;

/// What is missing for a start of `role` in `folder`, each in the words that the person is told. Nothing for a role that does not run
/// in a container, or that is not in the library: the start judges those as it always did. `token` is whether the command's own
/// environment has the login.
pub(crate) fn lacks_of(
    role: &str,
    folder: &Path,
    (fs, data, env): (&Arc<dyn Fs>, &Path, &EnvSnapshot),
    containers: &Containers,
    token: bool,
) -> Vec<String> {
    let libraries = crate::real::libraries_of(fs, env, "");
    let home = libraries.home_for("");
    let row = libraries
        .rows(folder, &home)
        .ok()
        .and_then(|rows| rows.into_iter().find(|row| row.name == role));
    if !row.is_some_and(|row| row.runtime.starts_with("container")) {
        return Vec::new();
    }
    let mut lacks = Vec::new();
    // The role itself is judged as the start would judge it, so that what is wrong with it is told with the rest.
    let config =
        crate::real::FileConfig::new(Arc::clone(fs), data.to_path_buf()).with_libraries(libraries);
    if let Err(refusal) = config.admit(role, folder) {
        lacks.push(say(&*crate::look::refusal_failure(refusal)));
    }
    let program = crate::programs::chosen();
    let ready = containers.ready(&Needs {
        program: program.name().to_owned(),
        token: (program.plan_token().to_owned(), token),
    });
    lacks.extend(ready.lacks.iter().map(|lack| say(&**lack)));
    lacks
}

/// Refuses the request, naming everything that is missing, when a role of a container lacks anything.
pub(crate) fn before_start(
    role: &str,
    ports: (&Arc<dyn Fs>, &Places, &EnvSnapshot),
    folder: &Path,
) -> Result<(), Failure> {
    let (fs, places, env) = ports;
    let programs = crate::programs::chosen();
    let token = env
        .var(programs.plan_token())
        .is_some_and(|value| !value.is_empty());
    let containers = super::containers_of(ports, folder.to_path_buf())?;
    let lacks = lacks_of(role, folder, (fs, places.root(), env), &containers, token);
    if lacks.is_empty() {
        return Ok(());
    }
    Err(boxed(NextError::StartNotReady {
        role: role.to_owned(),
        lacks: lacks.join("\n  "),
    }))
}

#[cfg(test)]
#[path = "before.test.rs"]
mod tests;
