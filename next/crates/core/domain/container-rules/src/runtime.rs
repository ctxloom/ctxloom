//! Which container runtime makes the containers (ISO-WALL-004): podman before docker, both without administrator's rights. A runtime
//! with those rights is refused and never taken in place of another; a refusal names its reason.

use crate::error::RulesError;

/// A container runtime that ctxloom-next knows how to drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Runtime {
    Podman,
    Docker,
}

impl Runtime {
    /// The order of preference: podman holds the wall as docker does, and is rootless by its construction.
    pub const PREFERENCE: [Runtime; 2] = [Runtime::Podman, Runtime::Docker];

    /// The program's name.
    pub fn name(self) -> &'static str {
        match self {
            Runtime::Podman => "podman",
            Runtime::Docker => "docker",
        }
    }
}

/// What is known of one runtime that is installed on the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeFacts {
    pub runtime: Runtime,
    /// It answered a question about itself.
    pub answers: bool,
    /// It runs without administrator's rights: the user's own, rootless.
    pub rootless: bool,
}

/// The runtime that makes the containers, of those that are installed (`found`; one that is not installed is not in it).
///
/// The first of [`Runtime::PREFERENCE`] that answers and is rootless. None of them: a refusal that says why, a runtime with
/// administrator's rights before one that does not answer, since that is what the person has to change.
pub fn choose(found: &[RuntimeFacts]) -> Result<Runtime, RulesError> {
    let mut candidates: Vec<&RuntimeFacts> = Runtime::PREFERENCE
        .iter()
        .filter_map(|runtime| found.iter().find(|facts| facts.runtime == *runtime))
        .collect();
    if candidates.is_empty() {
        return Err(RulesError::NoRuntime);
    }
    if let Some(taken) = candidates
        .iter()
        .find(|facts| facts.answers && facts.rootless)
    {
        return Ok(taken.runtime);
    }
    candidates.retain(|facts| facts.answers);
    match candidates.first() {
        Some(rootful) => Err(RulesError::RuntimeWithRights {
            runtime: rootful.runtime.name().to_owned(),
        }),
        None => Err(RulesError::NoRuntimeAnswers {
            runtimes: found
                .iter()
                .map(|facts| facts.runtime.name())
                .collect::<Vec<_>>()
                .join(", "),
        }),
    }
}

#[cfg(test)]
#[path = "runtime.test.rs"]
mod tests;
