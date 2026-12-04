//! Which image a container runs. The `isolation.base` setting is one of
//! `ctxloom`, `devcontainer` or a local image ref; the precedence is the
//! explicit setting, else the project's devcontainer, else ctxloom's own
//! fallback image. An image is never pulled at launch, so a ref names an
//! image already on the machine.
//!
//! This module is the pure half: the words, the precedence, the identity of
//! what went into an image and the [`Images`] port a driven adapter
//! implements.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};
use sha2::{Digest, Sha256};

use crate::Failure;

/// The setting word that names ctxloom's own fallback image.
const WORD_CTXLOOM: &str = "ctxloom";

/// The setting word that names the project's devcontainer.
const WORD_DEVCONTAINER: &str = "devcontainer";

/// The project's devcontainer, as far as choosing needs to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Devcontainer {
    /// The `devcontainer.json` that was found.
    pub path: String,
    /// Whether it is a compose devcontainer, which is refused.
    pub compose: bool,
    /// The Containerfile (Dockerfile) its `build` names, as an absolute path (empty when
    /// `compose`).
    pub containerfile: String,
    /// The directory that Dockerfile builds in, as an absolute path.
    pub context: String,
}

/// Where the base of an agent image comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// ctxloom's own base image.
    Fallback,
    /// The project's devcontainer, by its `devcontainer.json`.
    Devcontainer(Devcontainer),
    /// A local image the user named.
    Local(String),
}

/// What an agent image is built from and what it is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageChoice {
    pub engine: String,
    pub source: Source,
    /// The image's name: [`tag`] over the [`identity`] of what went into it.
    pub image: String,
}

/// Why no image could be chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageError {
    /// A base setting that is no image ref.
    BaseInvalid { value: String },
    /// A docker-compose devcontainer cannot be a base.
    ComposeDevcontainer { path: String },
    /// `isolation.base: devcontainer` in a project with no devcontainer.
    DevcontainerMissing,
}

/// The source of the base, by precedence: an explicit `base` setting first,
/// else the project's devcontainer, else the fallback. A docker-compose
/// devcontainer is refused only where it would be the base.
pub fn source_of(
    base: Option<&str>,
    devcontainer: Option<&Devcontainer>,
) -> Result<Source, ImageError> {
    match base {
        Some(WORD_CTXLOOM) => Ok(Source::Fallback),
        Some(WORD_DEVCONTAINER) => {
            adopt(devcontainer).and_then(|found| found.ok_or(ImageError::DevcontainerMissing))
        }
        Some(reference) if is_image_ref(reference) => Ok(Source::Local(reference.to_string())),
        Some(value) => Err(ImageError::BaseInvalid {
            value: value.to_string(),
        }),
        None => adopt(devcontainer).map(|found| found.unwrap_or(Source::Fallback)),
    }
}

fn adopt(devcontainer: Option<&Devcontainer>) -> Result<Option<Source>, ImageError> {
    match devcontainer {
        Some(found) if found.compose => Err(ImageError::ComposeDevcontainer {
            path: found.path.clone(),
        }),
        Some(found) => Ok(Some(Source::Devcontainer(found.clone()))),
        None => Ok(None),
    }
}

/// Whether `value` is a local image ref: letters, digits and `. _ - / : @`, not leading with `-`.
pub fn is_image_ref(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('-')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':' | '@'))
}

/// What went into an image: the first twelve lowercase hex digits of the
/// sha256 over `parts`, each led by its length (a big-endian u64), so no two
/// part lists run together into one. Editing any part changes the identity.
pub fn identity(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part);
    }
    hash.finalize()
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// An agent image's name: `ctxloom-agent-<engine>:<identity>`.
pub fn tag(engine: &str, identity: &str) -> String {
    format!("ctxloom-agent-{engine}:{identity}")
}

/// The agent images of this machine: chosen, found, built. An implementation
/// holds the container runtimes and the shipped Containerfiles.
pub trait Images {
    /// The image `engine`'s containers run: its base from [`source_of`] and
    /// its name from the identity of the Containerfiles that make it.
    fn choose(
        &self,
        engine: &str,
        base: Option<&str>,
        devcontainer: Option<&Devcontainer>,
    ) -> Result<ImageChoice, Failure>;

    /// Whether `choice`'s image exists locally under `runtime`.
    fn present(&self, runtime: &str, choice: &ImageChoice) -> bool;

    /// Build `choice`'s image under `runtime`; the only place a base image is
    /// pulled. `log` is told each line the runtime said, on either stream, as
    /// each of its commands finishes.
    fn build(
        &self,
        runtime: &str,
        choice: &ImageChoice,
        log: &mut dyn FnMut(&str),
    ) -> Result<(), Failure>;

    /// The images ctxloom built under `runtime` (`ctxloom-agent-*`), narrowed
    /// to those older than `older_than` (a duration such as `72h`, which the
    /// runtime reads) when given.
    fn agent_images(&self, runtime: &str, older_than: Option<&str>)
        -> Result<Vec<String>, Failure>;

    /// Remove the image named `image` under `runtime`.
    fn remove(&self, runtime: &str, image: &str) -> Result<(), Failure>;
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ImageError {}

impl Diagnostic for ImageError {
    fn code(&self) -> &str {
        match self {
            ImageError::BaseInvalid { .. } => code!("image-base-invalid"),
            ImageError::ComposeDevcontainer { .. } => code!("compose-devcontainer"),
            ImageError::DevcontainerMissing => code!("devcontainer-missing"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ImageError::BaseInvalid { value } => vec![("value", value.as_str().into())],
            ImageError::ComposeDevcontainer { path } => vec![("path", path.as_str().into())],
            ImageError::DevcontainerMissing => Vec::new(),
        }
    }
}

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(ImageError::BaseInvalid {
            value: "a b".to_string(),
        }),
        Box::new(ImageError::ComposeDevcontainer {
            path: ".devcontainer/devcontainer.json".to_string(),
        }),
        Box::new(ImageError::DevcontainerMissing),
    ]
}

#[cfg(test)]
#[path = "images.test.rs"]
mod tests;
