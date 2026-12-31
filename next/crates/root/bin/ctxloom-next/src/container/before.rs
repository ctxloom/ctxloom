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

use super::own_base;

/// What is missing for a start, each thing in the words that the person is told, and which of it a build makes.
#[derive(Default)]
pub(crate) struct Lacking {
    pub lines: Vec<String>,
    /// The agent's image is among what is missing.
    pub image: bool,
    /// The proxy's program is among what is missing.
    pub proxy: bool,
    /// Something is missing that no build makes (the runtime, the token, the role itself).
    pub other: bool,
}

/// What is missing for a start of `role` in `folder`. Nothing for a role that does not run in a container, or that is not in the
/// library: the start judges those as it always did. `token` is whether the command's own environment has the login.
pub(crate) fn lacks_of(
    role: &str,
    folder: &Path,
    (fs, data, env): (&Arc<dyn Fs>, &Path, &EnvSnapshot),
    containers: &Containers,
    token: bool,
) -> Lacking {
    let libraries = crate::real::libraries_of(fs, env, "");
    let home = libraries.home_for("");
    let row = libraries
        .rows(folder, &home)
        .ok()
        .and_then(|rows| rows.into_iter().find(|row| row.name == role));
    let mut lacking = Lacking::default();
    if !row.is_some_and(|row| row.runtime.starts_with("container")) {
        return lacking;
    }
    // The role itself is judged as the start would judge it, so that what is wrong with it is told with the rest.
    let config =
        crate::real::FileConfig::new(Arc::clone(fs), data.to_path_buf()).with_libraries(libraries);
    match config.admit(role, folder) {
        Err(refusal) => {
            lacking
                .lines
                .push(say(&*crate::look::refusal_failure(refusal)));
            lacking.other = true;
        }
        // The names that the role reads of this command's environment and of the project's `.env`, and cannot be filled: missing like
        // the rest, said by name and never by value.
        Ok(admitted) => {
            let environ: Vec<(String, String)> = env.vars_utf8().into_iter().collect();
            let caller: std::collections::BTreeMap<String, String> =
                environ.iter().cloned().collect();
            let libraries = crate::real::libraries_of(fs, env, "");
            if let Ok(named) = libraries.launch_env(role, folder, admitted.trusted, environ) {
                let unfilled = named.unfilled(&caller);
                lacking.other |= !unfilled.is_empty();
                lacking.lines.extend(unfilled);
            }
        }
    }
    let program = crate::programs::chosen();
    let ready = containers.ready(&Needs {
        program: program.name().to_owned(),
        token: (program.plan_token().to_owned(), token),
    });
    let buildable = usize::from(ready.image_missing) + usize::from(ready.proxy_missing);
    lacking.other |= ready.lacks.len() > buildable;
    lacking.image = ready.image_missing;
    lacking.proxy = ready.proxy_missing;
    lacking
        .lines
        .extend(ready.lacks.iter().map(|lack| say(&**lack)));
    lacking
}

/// The person's answer to a question about a build, at a terminal. No answer is no.
pub(crate) trait Offer {
    fn ask(&mut self, question: &str) -> bool;
}

/// The words of the offer: what the build would fetch, and how. Said from what ctxloom's own pins and instructions hold, so that nothing is
/// promised that the build does not do.
fn offer_text(containers: &Containers, lacking: &Lacking) -> String {
    let mut lines = vec!["To go on, ctxloom-next would build, and so fetch:".to_owned()];
    if lacking.proxy {
        if let Ok(adapter) = containers
            .way
            .proxies
            .pick(containers.way.settings.proxy.as_deref())
        {
            let pin = adapter.release();
            lines.push(format!(
                "  - the proxy {} {}: its released program from {}, kept only if the checksum {} is the file's own (`container build --proxy`)",
                adapter.name(),
                adapter.version(),
                pin.url,
                pin.program.sha256
            ));
        }
    }
    if lacking.image {
        let program = crate::programs::chosen();
        let layer = crate::programs::image_programs()
            .into_iter()
            .find(|p| p.name == program.name())
            .map(|p| p.layer)
            .unwrap_or_default();
        let texts = [own_base().to_owned(), layer];
        let mut fetched: Vec<String> = Vec::new();
        for text in &texts {
            for line in text.lines().map(str::trim) {
                if let Some(from) = line.strip_prefix("FROM ") {
                    if !from.starts_with("${") {
                        fetched.push(format!("the base image {from}"));
                    }
                }
                fetched.extend(
                    line.split(|c: char| c.is_whitespace() || c == '"' || c == '\'')
                        .filter(|word| word.starts_with("https://"))
                        .map(|url| format!("the file {url}")),
                );
            }
        }
        fetched.dedup();
        lines.push(format!(
            "  - the image for {} (`container build --program {}`): {}; the base's own packages are fetched by its package manager as its instructions say",
            program.name(),
            program.name(),
            fetched.join(", ")
        ));
    }
    lines.push("Build it now? [y/N] ".to_owned());
    lines.join("\n")
}

/// Builds what is missing and that a build makes, saying what it does as it goes.
fn build_missing(containers: &Containers, lacking: &Lacking) -> Result<(), Failure> {
    let mut say_line = |line: &str| crate::tell::line(line);
    if lacking.proxy {
        containers.build_proxy_image(None, &mut say_line, &mut |_| {})?;
    }
    if lacking.image {
        let name = crate::programs::chosen().name();
        let request = container_app::BuildRequest {
            programs: crate::programs::image_programs()
                .into_iter()
                .filter(|p| p.name == name)
                .collect(),
            own_base: own_base().to_owned(),
            own_image: false,
            runtime: None,
            ctxloom_version: env!("CARGO_PKG_VERSION").to_owned(),
        };
        containers.build(&request, &mut say_line, &mut |_| {})?;
    }
    Ok(())
}

/// Refuses the request, naming everything that is missing, when a role of a container lacks anything. At a terminal, where only what a
/// build makes is missing, the build is offered first: it is made when the answer is yes, and the request is judged again.
pub(crate) fn settle(
    role: &str,
    folder: &Path,
    ports: (&Arc<dyn Fs>, &Path, &EnvSnapshot),
    containers: &Containers,
    token: bool,
    offer: Option<&mut dyn Offer>,
) -> Result<(), Failure> {
    let mut lacking = lacks_of(role, folder, ports, containers, token);
    if lacking.lines.is_empty() {
        return Ok(());
    }
    if let Some(offer) = offer {
        if !lacking.other
            && (lacking.image || lacking.proxy)
            && offer.ask(&offer_text(containers, &lacking))
        {
            build_missing(containers, &lacking)?;
            lacking = lacks_of(role, folder, ports, containers, token);
            if lacking.lines.is_empty() {
                return Ok(());
            }
        }
    }
    Err(boxed(NextError::StartNotReady {
        role: role.to_owned(),
        lacks: lacking.lines.join("\n  "),
    }))
}

/// As [`settle`], over this machine's runtimes.
pub(crate) fn before_start(
    role: &str,
    ports: (&Arc<dyn Fs>, &Places, &EnvSnapshot),
    folder: &Path,
    offer: Option<&mut dyn Offer>,
) -> Result<(), Failure> {
    let (fs, places, env) = ports;
    let programs = crate::programs::chosen();
    let token = env
        .var(programs.plan_token())
        .is_some_and(|value| !value.is_empty());
    let containers = super::containers_of(ports, folder.to_path_buf())?;
    settle(
        role,
        folder,
        (fs, places.root(), env),
        &containers,
        token,
        offer,
    )
}

/// The question put on the standard error, and the answer read from the standard input.
pub(crate) struct AtTheTerminal;

impl Offer for AtTheTerminal {
    fn ask(&mut self, question: &str) -> bool {
        use std::io::{BufRead as _, Write as _};
        let mut err = std::io::stderr().lock();
        let _ = write!(err, "{question}");
        let _ = err.flush();
        let mut answer = String::new();
        match std::io::stdin().lock().read_line(&mut answer) {
            Ok(n) if n > 0 => matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes"),
            _ => false,
        }
    }
}

#[cfg(test)]
#[path = "before.test.rs"]
mod tests;
