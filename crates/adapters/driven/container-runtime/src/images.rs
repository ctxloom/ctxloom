//! The agent images over the docker and podman command lines: chosen from the
//! base setting and the Containerfiles ctxloom ships, found by name, built
//! locally (the one place a base image is pulled), listed and removed.
//!
//! An agent image is its base plus one engine layer. The base is ctxloom's
//! fallback Containerfile, the project's devcontainer Dockerfile, or an image
//! already on the machine; the engine layer installs the engine on it
//! (`ARG BASE_IMAGE`). An engine whose layer is empty is its base under its
//! own name.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use coded_diagnostic::{code, Arg, Diagnostic};
use file_system::{Fs, Perms};
use isolation_ports::{
    identity, is_image_ref, source_of, tag, Devcontainer, Failure, ImageChoice, Images, Source,
};
use os::Mode;

use crate::exec::{self, EngineCommand};
use crate::runtimes::{HostRuntimes, RUNTIMES};

/// How long one image build may run.
const BUILD_DEADLINE: Duration = Duration::from_secs(3600);

/// How much of an engine's stderr a failed build keeps: the last lines, and
/// at most this many bytes of them, so a failure carries what the engine
/// said last without carrying a whole build log.
const STDERR_TAIL_LINES: usize = 20;
const STDERR_TAIL_BYTES: usize = 2048;

/// The Containerfile every build of a layer is written as.
const CONTAINERFILE: &str = "Containerfile";

/// The repository of the fallback base image.
const BASE_REPOSITORY: &str = "ctxloom-agent-base";

/// The Containerfiles ctxloom ships: the fallback base, and per engine the
/// layer that installs it on a base (empty: the base itself).
#[derive(Clone, Debug)]
pub struct ImageLayers {
    base: String,
    engines: Vec<(String, String)>,
}

impl ImageLayers {
    pub fn new<I, E, L>(base: &str, engines: I) -> ImageLayers
    where
        I: IntoIterator<Item = (E, L)>,
        E: Into<String>,
        L: Into<String>,
    {
        ImageLayers {
            base: base.to_string(),
            engines: engines
                .into_iter()
                .map(|(engine, layer)| (engine.into(), layer.into()))
                .collect(),
        }
    }

    fn engine(&self, engine: &str) -> Option<&str> {
        self.engines
            .iter()
            .find(|(name, _)| name == engine)
            .map(|(_, layer)| layer.as_str())
    }
}

/// The images of this machine's runtimes.
pub struct HostImages {
    runtimes: HostRuntimes,
    fs: Arc<dyn Fs>,
    layers: ImageLayers,
    /// Where a build's context directories are made.
    scratch: PathBuf,
}

impl HostImages {
    pub fn new(
        runtimes: HostRuntimes,
        fs: Arc<dyn Fs>,
        layers: ImageLayers,
        scratch: PathBuf,
    ) -> HostImages {
        HostImages {
            runtimes,
            fs,
            layers,
            scratch,
        }
    }

    fn bin(&self, runtime: &str) -> Result<PathBuf, ImageFailure> {
        RUNTIMES
            .contains(&runtime)
            .then(|| self.runtimes.find(runtime))
            .flatten()
            .ok_or_else(|| ImageFailure::NoRuntime {
                runtime: runtime.to_string(),
            })
    }

    fn run(&self, runtime: &str, command: &EngineCommand) -> Result<exec::Ran, ImageFailure> {
        let bin = self.bin(runtime)?;
        exec::run_reporting(
            &bin,
            command,
            &self.runtimes.env,
            BUILD_DEADLINE,
            self.runtimes.drain_grace,
        )
        .map_err(|unrun| match unrun {
            exec::Unrun::Spawn(ext_err_txt) => ImageFailure::EngineNotRun {
                runtime: runtime.to_string(),
                ext_err_txt,
            },
            exec::Unrun::TimedOut => ImageFailure::EngineTimedOut {
                runtime: runtime.to_string(),
            },
        })
    }

    /// The text a source's base is made of: what its identity covers.
    fn base_part(&self, source: &Source) -> Result<Vec<u8>, ImageFailure> {
        match source {
            Source::Fallback => Ok(self.layers.base.clone().into_bytes()),
            Source::Local(reference) => Ok(reference.clone().into_bytes()),
            Source::Devcontainer(found) if found.containerfile.is_empty() => {
                Err(ImageFailure::DevcontainerNoDockerfile {
                    path: found.path.clone(),
                })
            }
            Source::Devcontainer(found) => self
                .fs
                .read(std::path::Path::new(&found.containerfile))
                .map_err(|_| ImageFailure::DockerfileUnreadable {
                    path: found.containerfile.clone(),
                }),
        }
    }

    /// Write `containerfile` into a context directory named for `name` and
    /// return its real path and the file's.
    fn context_for(
        &self,
        name: &str,
        containerfile: &str,
    ) -> Result<(PathBuf, PathBuf), ImageFailure> {
        let dir = self.scratch.join(name.replace(':', "-"));
        let failed = |_| ImageFailure::ContextUnwritable {
            path: dir.display().to_string(),
        };
        self.fs.create_dir_all(&dir, Mode::DIR).map_err(failed)?;
        let file = dir.join(CONTAINERFILE);
        self.fs
            .write_atomic(
                &file,
                containerfile.as_bytes(),
                Perms::Exact(Mode::from_bits(0o644)),
            )
            .map_err(failed)?;
        let real = |path: &PathBuf| self.fs.real_path(path).map_err(failed);
        Ok((real(&dir)?, real(&file)?))
    }

    /// Run a build command, telling `log` each line the engine said (stdout,
    /// then stderr: the engine's output is read once it has finished, so the
    /// two are not interleaved and nothing is said before then).
    fn built(
        &self,
        runtime: &str,
        image: &str,
        command: &EngineCommand,
        log: &mut dyn FnMut(&str),
    ) -> Result<(), ImageFailure> {
        let ran = self.run(runtime, command)?;
        for line in ran.stdout.lines().chain(ran.stderr.lines()) {
            log(line);
        }
        if ran.success {
            return Ok(());
        }
        Err(ImageFailure::BuildFailed {
            runtime: runtime.to_string(),
            image: image.to_string(),
            stderr_tail: tail_of(&ran.stderr),
        })
    }

    /// Make sure the base `source` names exists under `runtime`, building it
    /// when it is ctxloom's or the devcontainer's; its image name.
    fn base_image(
        &self,
        runtime: &str,
        source: &Source,
        log: &mut dyn FnMut(&str),
    ) -> Result<String, ImageFailure> {
        match source {
            Source::Local(reference) => {
                let found = self.run(runtime, &EngineCommand::ImageInspect(reference))?;
                found
                    .success
                    .then(|| reference.clone())
                    .ok_or_else(|| ImageFailure::BaseMissing {
                        image: reference.clone(),
                    })
            }
            Source::Fallback => {
                let name = format!(
                    "{BASE_REPOSITORY}:{}",
                    identity(&[self.layers.base.as_bytes()])
                );
                let (context, file) = self.context_for(&name, &self.layers.base)?;
                let command = EngineCommand::Build {
                    tag: &name,
                    base_arg: None,
                    file: &file,
                    context: &context,
                };
                self.built(runtime, &name, &command, log).map(|()| name)
            }
            Source::Devcontainer(found) => {
                let dockerfile = self.base_part(source)?;
                let name = format!("{BASE_REPOSITORY}-dev:{}", identity(&[&dockerfile]));
                let command = EngineCommand::Build {
                    tag: &name,
                    base_arg: None,
                    file: std::path::Path::new(&found.containerfile),
                    context: std::path::Path::new(&found.context),
                };
                self.built(runtime, &name, &command, log).map(|()| name)
            }
        }
    }
}

impl Images for HostImages {
    fn choose(
        &self,
        engine: &str,
        base: Option<&str>,
        devcontainer: Option<&Devcontainer>,
    ) -> Result<ImageChoice, Failure> {
        let layer = self.layers.engine(engine).ok_or_else(|| {
            Box::new(ImageFailure::NoEngine {
                engine: engine.to_string(),
            }) as Failure
        })?;
        let source = source_of(base, devcontainer).map_err(|e| Box::new(e) as Failure)?;
        let base_part = self
            .base_part(&source)
            .map_err(|e| Box::new(e) as Failure)?;
        Ok(ImageChoice {
            engine: engine.to_string(),
            image: tag(engine, &identity(&[&base_part, layer.as_bytes()])),
            source,
        })
    }

    fn present(&self, runtime: &str, choice: &ImageChoice) -> bool {
        self.runtimes.image_present_by_name(runtime, &choice.image)
    }

    fn build(
        &self,
        runtime: &str,
        choice: &ImageChoice,
        log: &mut dyn FnMut(&str),
    ) -> Result<(), Failure> {
        let mut built = || -> Result<(), ImageFailure> {
            let layer =
                self.layers
                    .engine(&choice.engine)
                    .ok_or_else(|| ImageFailure::NoEngine {
                        engine: choice.engine.clone(),
                    })?;
            self.bin(runtime)?;
            let base = self.base_image(runtime, &choice.source, log)?;
            if layer.is_empty() {
                let command = EngineCommand::Tag {
                    from: &base,
                    to: &choice.image,
                };
                return self.built(runtime, &choice.image, &command, log);
            }
            let (context, file) = self.context_for(&choice.image, layer)?;
            let command = EngineCommand::Build {
                tag: &choice.image,
                base_arg: Some(&base),
                file: &file,
                context: &context,
            };
            self.built(runtime, &choice.image, &command, log)
        };
        built().map_err(|e| Box::new(e) as Failure)
    }

    fn agent_images(
        &self,
        runtime: &str,
        older_than: Option<&str>,
    ) -> Result<Vec<String>, Failure> {
        let listed = || -> Result<Vec<String>, ImageFailure> {
            if older_than.is_some_and(|age| !is_duration(age)) {
                return Err(ImageFailure::ListFailed {
                    runtime: runtime.to_string(),
                });
            }
            let ran = self.run(runtime, &EngineCommand::AgentImages { until: older_than })?;
            if !ran.success {
                return Err(ImageFailure::ListFailed {
                    runtime: runtime.to_string(),
                });
            }
            Ok(ran
                .stdout
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(ToString::to_string)
                .collect())
        };
        listed().map_err(|e| Box::new(e) as Failure)
    }

    fn remove(&self, runtime: &str, image: &str) -> Result<(), Failure> {
        let removed = || -> Result<(), ImageFailure> {
            if !is_image_ref(image) {
                return Err(ImageFailure::NameInvalid {
                    image: image.to_string(),
                });
            }
            match self.run(runtime, &EngineCommand::ImageRemove(image))? {
                ran if ran.success => Ok(()),
                _ => Err(ImageFailure::RemoveFailed {
                    runtime: runtime.to_string(),
                    image: image.to_string(),
                }),
            }
        };
        removed().map_err(|e| Box::new(e) as Failure)
    }
}

/// The last lines of `stderr`, at most [`STDERR_TAIL_LINES`] of them and
/// [`STDERR_TAIL_BYTES`] bytes (cut at a character boundary, from the front).
fn tail_of(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.lines().collect();
    let kept = lines[lines.len().saturating_sub(STDERR_TAIL_LINES)..].join("\n");
    if kept.len() <= STDERR_TAIL_BYTES {
        return kept;
    }
    let mut start = kept.len() - STDERR_TAIL_BYTES;
    while !kept.is_char_boundary(start) {
        start += 1;
    }
    kept[start..].to_string()
}

/// A duration the runtimes read: digits and one unit of `h m s`, repeated
/// (`72h`, `1h30m`).
fn is_duration(text: &str) -> bool {
    let mut digits = false;
    for c in text.chars() {
        match c {
            '0'..='9' => digits = true,
            'h' | 'm' | 's' if digits => digits = false,
            _ => return false,
        }
    }
    !text.is_empty() && !digits
}

/// Why an image could not be chosen, built, listed or removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImageFailure {
    NoEngine {
        engine: String,
    },
    NoRuntime {
        runtime: String,
    },
    BaseMissing {
        image: String,
    },
    BuildFailed {
        runtime: String,
        image: String,
        /// The last lines the engine said on stderr, bounded.
        stderr_tail: String,
    },
    /// The runtime is installed but its command could not be started.
    EngineNotRun {
        runtime: String,
        ext_err_txt: String,
    },
    /// The runtime's command ran past its deadline and was killed.
    EngineTimedOut {
        runtime: String,
    },
    NameInvalid {
        image: String,
    },
    DockerfileUnreadable {
        path: String,
    },
    /// A devcontainer that names an image, not a Dockerfile, so there is
    /// nothing to build a base from.
    DevcontainerNoDockerfile {
        path: String,
    },
    ContextUnwritable {
        path: String,
    },
    ListFailed {
        runtime: String,
    },
    RemoveFailed {
        runtime: String,
        image: String,
    },
}

impl fmt::Display for ImageFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ImageFailure {}

impl Diagnostic for ImageFailure {
    fn code(&self) -> &str {
        match self {
            ImageFailure::NoEngine { .. } => code!("image-no-engine"),
            ImageFailure::NoRuntime { .. } => code!("image-no-runtime"),
            ImageFailure::BaseMissing { .. } => code!("image-base-missing"),
            ImageFailure::BuildFailed { .. } => code!("image-build-failed"),
            ImageFailure::EngineNotRun { .. } => code!("image-engine-not-run"),
            ImageFailure::EngineTimedOut { .. } => code!("image-engine-timed-out"),
            ImageFailure::NameInvalid { .. } => code!("image-name-invalid"),
            ImageFailure::DockerfileUnreadable { .. } => code!("image-dockerfile-unreadable"),
            ImageFailure::DevcontainerNoDockerfile { .. } => {
                code!("image-devcontainer-no-dockerfile")
            }
            ImageFailure::ContextUnwritable { .. } => code!("image-context-unwritable"),
            ImageFailure::ListFailed { .. } => code!("image-list-failed"),
            ImageFailure::RemoveFailed { .. } => code!("image-remove-failed"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ImageFailure::NoEngine { engine } => vec![("engine", engine.as_str().into())],
            ImageFailure::NoRuntime { runtime }
            | ImageFailure::ListFailed { runtime }
            | ImageFailure::EngineTimedOut { runtime } => {
                vec![("runtime", runtime.as_str().into())]
            }
            ImageFailure::EngineNotRun {
                runtime,
                ext_err_txt,
            } => vec![
                ("runtime", runtime.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            ImageFailure::BuildFailed {
                runtime,
                image,
                stderr_tail,
            } => vec![
                ("runtime", runtime.as_str().into()),
                ("image", image.as_str().into()),
                ("stderr_tail", stderr_tail.as_str().into()),
            ],
            ImageFailure::BaseMissing { image } | ImageFailure::NameInvalid { image } => {
                vec![("image", image.as_str().into())]
            }
            ImageFailure::RemoveFailed { runtime, image } => vec![
                ("runtime", runtime.as_str().into()),
                ("image", image.as_str().into()),
            ],
            ImageFailure::DockerfileUnreadable { path }
            | ImageFailure::DevcontainerNoDockerfile { path }
            | ImageFailure::ContextUnwritable { path } => {
                vec![("path", path.as_str().into())]
            }
        }
    }
}

/// One value of every failure, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let runtime = || "docker".to_string();
    let image = || "ctxloom-agent-claude-code:0123456789ab".to_string();
    vec![
        Box::new(ImageFailure::NoEngine {
            engine: "x".to_string(),
        }),
        Box::new(ImageFailure::NoRuntime { runtime: runtime() }),
        Box::new(ImageFailure::BaseMissing { image: image() }),
        Box::new(ImageFailure::BuildFailed {
            runtime: runtime(),
            image: image(),
            stderr_tail: "Error: short-name resolution enforced".to_string(),
        }),
        Box::new(ImageFailure::EngineNotRun {
            runtime: runtime(),
            ext_err_txt: "permission denied".to_string(),
        }),
        Box::new(ImageFailure::EngineTimedOut { runtime: runtime() }),
        Box::new(ImageFailure::NameInvalid {
            image: "--force".to_string(),
        }),
        Box::new(ImageFailure::DockerfileUnreadable {
            path: "/p/Dockerfile".to_string(),
        }),
        Box::new(ImageFailure::DevcontainerNoDockerfile {
            path: "/p/.devcontainer.json".to_string(),
        }),
        Box::new(ImageFailure::ContextUnwritable {
            path: "/s/ctx".to_string(),
        }),
        Box::new(ImageFailure::ListFailed { runtime: runtime() }),
        Box::new(ImageFailure::RemoveFailed {
            runtime: runtime(),
            image: image(),
        }),
    ]
}

#[cfg(test)]
#[path = "images.test.rs"]
mod tests;
