//! `container build|prune|scaffold|tooling` and `doctor`'s `container` row: the images isolated
//! agents run in, and the questions that can be asked without a runtime. The
//! use cases are generic over the isolation ports; the composition
//! (`ctxloom-compose`'s `containers::on_host`) puts them over this machine's
//! runtimes. This crate, `container-runtime` and the `container` command
//! group are the only places that may name the container engines (podman,
//! docker); the daemon runs [`Containers`] and a frontend renders what it
//! answers.
//!
//! Go: `cli/container_cmd.go`, `operations/tooling.go` and
//! `isolation/diagnose.go` (release/0.7). `build` and `prune` act on a live
//! runtime and its images through the [`Images`] port; both ship in both
//! builds, because images are caches and never recorded history.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};
use ctxloom_ports::UserFiles;
use exit_code::{Exit, ExitClass};
use isolation_axes::Runtime;
use isolation_ports::{
    Backends, Companions, ContainerRuntimes, Devcontainer, Failure, ImageChoice, Images,
    RuntimeFacts,
};
use serde::Serialize;

/// This crate's en-US messages.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// The instructions `container tooling list` emits above the declarations:
/// Go's `resources/prompts/tooling.md`, byte for byte (the owner's words,
/// D24, revision f36e8dfb21).
pub const TOOLING_INSTRUCTIONS: &str = include_str!("../assets/tooling.md");

/// The project's devcontainer directory.
const DEVCONTAINER: &str = ".devcontainer";

/// The embedded default base the scaffold seeds the devcontainer's Dockerfile
/// from: Go's `container/base/Containerfile`, byte for byte.
pub const BASE: &str = include_str!("../assets/base.Containerfile");

/// The layer that installs claude-code on a base.
pub const CLAUDE_CODE_LAYER: &str = include_str!("../assets/claude-code.Containerfile");

/// The layer that installs opencode on a base.
pub const OPENCODE_LAYER: &str = include_str!("../assets/opencode.Containerfile");

/// The `.devcontainer/devcontainer.json` a scaffold writes: build the
/// Dockerfile beside it, nothing else.
pub(crate) const DEVCONTAINER_JSON: &str =
    "{\n  \"build\": {\n    \"dockerfile\": \"Dockerfile\"\n  }\n}\n";

/// The runtimes a container demand names, as an agent writes them.
fn demanded_words() -> String {
    Runtime::CONTAINER_WORDS
        .iter()
        .map(|word| format!("`runtime: {word}`"))
        .collect::<Vec<_>>()
        .join(" / ")
}

/// The container-capability report (`doctor --check container`).
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct CheckReport {
    /// The backend the report is about; `(unresolved)` when none could be
    /// resolved. Shown in the text report's heading, not in json.
    #[serde(skip)]
    pub backend: String,
    pub in_container: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<String>,
    /// The runtime's name, or `none`.
    pub runtime: String,
    pub reachable: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image: String,
    pub image_present: bool,
    /// `ok`, `mismatch: ...` or `unprobed: ...`.
    pub shared_fs: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guidance: Vec<String>,
}

/// What the project says about its agent image: the `isolation.base` setting
/// and the devcontainer it has, if any. Read by the composition, never here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageSettings {
    pub base: Option<String>,
    pub devcontainer: Option<Devcontainer>,
}

/// What `container build` did.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct BuildReport {
    pub image: String,
    pub runtime: String,
    /// False when the image was already there and nothing was built.
    pub built: bool,
}

/// What became of one superseded image, said the moment it is known: a prune
/// tells each as it goes, so a caller sees the first removal while the rest
/// still run, and a failure midway leaves the removals already done told.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PruneStep {
    /// The runtime the image is in.
    pub runtime: String,
    pub image: String,
    pub outcome: PruneOutcome,
}

/// The fate of one image in a prune.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PruneOutcome {
    /// A plan only: a run with `yes` would remove it.
    WouldRemove,
    /// Removed.
    Removed,
    /// The runtime refused its removal; it is still there.
    Kept,
}

/// What `container prune` found, and removed when it was told to.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct PruneReport {
    pub runtime: String,
    /// Whether this was a plan only: nothing was removed.
    pub dry_run: bool,
    /// The superseded agent images: what a run would remove, or removed.
    pub images: Vec<String>,
    /// The images a removal did not take.
    pub failed: Vec<String>,
}

/// What a scaffold wrote.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ScaffoldReport {
    /// The `.devcontainer` directory.
    pub dir: String,
}

/// One companion's declaration.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Declaration {
    pub source: String,
    pub content: String,
}

/// The tooling the registered companions declare, with the instructions for
/// the LLM that folds it in.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct ToolingReport {
    pub instructions: String,
    pub declarations: Vec<Declaration>,
}

/// The container use cases over the machine's runtimes, the engines, the
/// registered companions, the project's files and the agent images.
pub struct Containers<R, B, C, U, I> {
    runtimes: R,
    backends: B,
    companions: C,
    files: U,
    images: I,
    settings: ImageSettings,
}

impl<R: ContainerRuntimes, B: Backends, C: Companions, U: UserFiles, I: Images>
    Containers<R, B, C, U, I>
{
    pub fn new(
        runtimes: R,
        backends: B,
        companions: C,
        files: U,
        images: I,
        settings: ImageSettings,
    ) -> Containers<R, B, C, U, I> {
        Containers {
            runtimes,
            backends,
            companions,
            files,
            images,
            settings,
        }
    }

    /// The image `engine`'s containers run, from the project's settings.
    fn image_of(&self, engine: &str) -> Result<ImageChoice, Failure> {
        self.images.choose(
            engine,
            self.settings.base.as_deref(),
            self.settings.devcontainer.as_ref(),
        )
    }

    /// The backend named, validated against the engines; or the default.
    fn backend(&self, named: Option<&str>) -> Result<Option<String>, ContainerError> {
        let Some(named) = named else {
            return Ok(self.backends.default_backend());
        };
        let mut names = self.backends.names();
        if names.iter().any(|n| n == named) {
            return Ok(Some(named.to_string()));
        }
        names.sort();
        Err(ContainerError::UnknownBackend {
            backend: named.to_string(),
            available: names.join(", "),
        })
    }

    /// The runtimes that answer, narrowed by a `--runtime` that must be one
    /// ctxloom knows.
    fn reachable(&self, runtime: Option<&str>) -> Result<Vec<RuntimeFacts>, ContainerError> {
        if let Some(runtime) = runtime {
            let known = self.runtimes.known();
            if !known.iter().any(|name| name == runtime) {
                return Err(ContainerError::UnknownRuntime {
                    runtime: runtime.to_string(),
                    known: known.join("|"),
                });
            }
        }
        Ok(self
            .runtimes
            .installed()
            .into_iter()
            .filter(|r| r.reachable && runtime.is_none_or(|only| only == r.name))
            .collect())
    }

    /// Diagnose container capability for `backend` (the default when none).
    /// Diagnostic only: no probe outcome fails it; a backend that is none of
    /// the engines does.
    pub fn check(&self, backend: Option<&str>) -> Result<CheckReport, ContainerError> {
        let backend = self.backend(backend)?;
        let markers = self.runtimes.in_container();
        let installed = self.runtimes.installed();
        // The runtime a build and a launch use (the machine's one rootless
        // selection), so the report is about the one that matters; only
        // where none is rootless does it fall back to what answers.
        let rootless = self.runtimes.rootless_runtime();
        let chosen = rootless
            .as_deref()
            .and_then(|name| installed.iter().find(|r| r.name == name))
            .or_else(|| installed.iter().find(|r| r.reachable))
            .or_else(|| installed.first());
        let mut report = CheckReport {
            backend: backend
                .clone()
                .unwrap_or_else(|| "(unresolved)".to_string()),
            in_container: !markers.is_empty(),
            markers,
            runtime: "none".to_string(),
            reachable: false,
            image: String::new(),
            image_present: false,
            shared_fs: "unprobed: no runtime".to_string(),
            guidance: Vec::new(),
        };
        let Some(runtime) = chosen else {
            report.guidance.push(format!(
                "no container runtime is reachable, and container runtimes are not enforced yet: an agent declaring {} currently runs on the host, unsandboxed - declare `runtime: {}` to say so plainly",
                demanded_words(),
                Runtime::HOST_WORD
            ));
            return Ok(report);
        };
        report.runtime = runtime.name.clone();
        report.reachable = runtime.reachable;
        if !runtime.reachable {
            report.shared_fs = format!("unprobed: the {} daemon did not answer", runtime.name);
            report.guidance.push(format!(
                "{} is installed but its daemon did not answer; container runtimes are not enforced yet, so an agent declaring {} currently runs on the host, unsandboxed",
                runtime.name,
                demanded_words()
            ));
            return Ok(report);
        }
        if rootless.is_none() {
            report.guidance.push(format!(
                "no rootless container runtime answers (podman): `ctxloom container build` and a container launch refuse until one does; {} answers but is not one",
                runtime.name
            ));
        }
        if let Some(backend) = backend {
            match self.image_of(&backend) {
                Ok(choice) => {
                    report.image = choice.image.clone();
                    report.image_present = self.images.present(&runtime.name, &choice);
                    if !report.image_present {
                        report.guidance.push(format!(
                            "agent image {} is not present; run `ctxloom container build {backend}` to build it (a run never builds or pulls one)",
                            report.image
                        ));
                    }
                }
                Err(refusal) => report.guidance.push(refusal.to_string()),
            }
        }
        report.shared_fs = if report.image.is_empty() {
            "unprobed: no backend names an image to probe with".to_string()
        } else if report.image_present {
            self.runtimes.shared_fs(&runtime.name, &report.image)
        } else {
            "unprobed: the agent image is not present to probe with".to_string()
        };
        Ok(report)
    }

    /// `container build`: validated before any daemon is touched, then the
    /// agent image of `backend` built under `runtime`, else under the
    /// machine's rootless runtime (the one a contained child is started
    /// under), unless it is already there. The one command
    /// that may pull a base image. `log` is told each line the runtime said
    /// while it built.
    pub fn build(
        &self,
        backend: Option<&str>,
        runtime: Option<&str>,
        log: &mut dyn FnMut(&str),
    ) -> Result<BuildReport, ContainerError> {
        let backend = self.backend(backend)?.ok_or(ContainerError::NoBackend)?;
        let rootless = match runtime {
            Some(_) => None,
            None => Some(
                self.runtimes
                    .rootless_runtime()
                    .ok_or(ContainerError::NoBuildRuntime)?,
            ),
        };
        let reachable = self.reachable(runtime.or(rootless.as_deref()))?;
        let runtime = reachable.first().ok_or(ContainerError::NoBuildRuntime)?;
        let choice = self.image_of(&backend).map_err(ContainerError::Adapter)?;
        let built = !self.images.present(&runtime.name, &choice);
        if built {
            self.images
                .build(&runtime.name, &choice, log)
                .map_err(ContainerError::Adapter)?;
        }
        Ok(BuildReport {
            image: choice.image,
            runtime: runtime.name.clone(),
            built,
        })
    }

    /// `container prune`: the agent images ctxloom built that no engine's
    /// current image is, older than `min_age` when given; removed only with
    /// `yes`. Images and containers are caches, never recorded history, and
    /// this removes images only. A `--runtime` that is none of the runtimes
    /// ctxloom knows is refused, and so is a machine with none (exit 48).
    /// `step` is called with each image's fate as soon as it is known: before
    /// the next image is touched.
    pub fn prune(
        &self,
        runtime: Option<&str>,
        yes: bool,
        min_age: Option<&str>,
        step: &mut dyn FnMut(&PruneStep),
    ) -> Result<PruneReport, ContainerError> {
        let reachable = self.reachable(runtime)?;
        let runtime = reachable.first().ok_or(ContainerError::NoPruneRuntime)?;
        let current: Vec<String> = self
            .backends
            .names()
            .iter()
            .filter_map(|engine| self.image_of(engine).ok())
            .map(|choice| choice.image)
            .collect();
        let listed = self
            .images
            .agent_images(&runtime.name, min_age)
            .map_err(ContainerError::Adapter)?;
        let images: Vec<String> = listed
            .into_iter()
            .filter(|image| !current.contains(image))
            .collect();
        let mut failed = Vec::new();
        for image in &images {
            let outcome = if !yes {
                PruneOutcome::WouldRemove
            } else if self.images.remove(&runtime.name, image).is_ok() {
                PruneOutcome::Removed
            } else {
                failed.push(image.clone());
                PruneOutcome::Kept
            };
            step(&PruneStep {
                runtime: runtime.name.clone(),
                image: image.clone(),
                outcome,
            });
        }
        Ok(PruneReport {
            runtime: runtime.name.clone(),
            dry_run: !yes,
            images,
            failed,
        })
    }

    /// Give the project a devcontainer seeded from the embedded base, and
    /// never touch an existing one.
    pub fn scaffold(&self) -> Result<ScaffoldReport, ContainerError> {
        let adapter = ContainerError::Adapter;
        for existing in [DEVCONTAINER, ".devcontainer.json"] {
            if self.files.exists(existing).map_err(adapter)? {
                return Err(ContainerError::DevcontainerExists {
                    path: existing.to_string(),
                });
            }
        }
        for (rel, text) in [
            ("Dockerfile", BASE),
            ("devcontainer.json", DEVCONTAINER_JSON),
        ] {
            let path = format!("{DEVCONTAINER}/{rel}");
            // Nothing is replaced: a file that appeared meanwhile is the
            // human's.
            if !self
                .files
                .write_file(&path, text.as_bytes(), false)
                .map_err(ContainerError::Adapter)?
            {
                return Err(ContainerError::DevcontainerExists { path });
            }
        }
        Ok(ScaffoldReport {
            dir: DEVCONTAINER.to_string(),
        })
    }

    /// The registered companions' tooling declarations.
    pub fn tooling(&self) -> Result<ToolingReport, ContainerError> {
        let declarations = self
            .companions
            .tooling()
            .map_err(ContainerError::Adapter)?
            .into_iter()
            .map(|t| Declaration {
                source: t.source,
                content: t.content,
            })
            .collect();
        Ok(ToolingReport {
            instructions: TOOLING_INSTRUCTIONS.to_string(),
            declarations,
        })
    }
}

/// Why a `container` command did not complete.
#[derive(Debug)]
pub enum ContainerError {
    /// A backend that is none of the engines.
    UnknownBackend { backend: String, available: String },
    /// A `--runtime` that is none of the runtimes ctxloom knows.
    UnknownRuntime { runtime: String, known: String },
    /// `container prune` on a machine with no container runtime: its own
    /// exit status (48, a decline), distinct from a removal that failed (32).
    NoPruneRuntime,
    /// `container build` on a machine with no container runtime.
    NoBuildRuntime,
    /// A scaffold over a project that already has a devcontainer.
    DevcontainerExists { path: String },
    /// `container build` with no engine to build an image for.
    NoBackend,
    /// An adapter's own failure.
    Adapter(Failure),
}

impl ExitClass for ContainerError {
    /// Refused (48) when the request declines against the line or the
    /// machine's state; failed (32) when an adapter broke.
    fn exit(&self) -> Exit {
        match self {
            ContainerError::Adapter(_) => Exit::FAILED,
            ContainerError::UnknownBackend { .. }
            | ContainerError::UnknownRuntime { .. }
            | ContainerError::NoPruneRuntime
            | ContainerError::NoBuildRuntime
            | ContainerError::DevcontainerExists { .. }
            | ContainerError::NoBackend => Exit::REFUSED,
        }
    }
}

impl fmt::Display for ContainerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for ContainerError {
    fn code(&self) -> &str {
        match self {
            ContainerError::UnknownBackend { .. } => code!("unknown-backend"),
            ContainerError::UnknownRuntime { .. } => code!("unknown-runtime"),
            ContainerError::NoPruneRuntime => code!("no-prune-runtime"),
            ContainerError::NoBuildRuntime => code!("no-build-runtime"),
            ContainerError::DevcontainerExists { .. } => code!("devcontainer-exists"),
            ContainerError::NoBackend => code!("no-backend"),
            ContainerError::Adapter(cause) => cause.code(),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ContainerError::UnknownBackend { backend, available } => vec![
                ("backend", backend.as_str().into()),
                ("available", available.as_str().into()),
            ],
            ContainerError::UnknownRuntime { runtime, known } => vec![
                ("runtime", runtime.as_str().into()),
                ("known", known.as_str().into()),
            ],
            ContainerError::NoPruneRuntime
            | ContainerError::NoBuildRuntime
            | ContainerError::NoBackend => Vec::new(),
            ContainerError::DevcontainerExists { path } => vec![("path", path.as_str().into())],
            ContainerError::Adapter(cause) => cause.args(),
        }
    }
}

impl std::error::Error for ContainerError {}

/// One value of every error this crate defines (not the wrapper, whose code
/// is its cause's), for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(ContainerError::UnknownBackend {
            backend: "bogus".to_string(),
            available: "claude-code, mock".to_string(),
        }),
        Box::new(ContainerError::UnknownRuntime {
            runtime: "rkt".to_string(),
            known: "alpha|beta".to_string(),
        }),
        Box::new(ContainerError::NoPruneRuntime),
        Box::new(ContainerError::NoBuildRuntime),
        Box::new(ContainerError::DevcontainerExists {
            path: ".devcontainer".to_string(),
        }),
        Box::new(ContainerError::NoBackend),
    ]
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
