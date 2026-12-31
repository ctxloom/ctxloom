//! `container build` (ISO-IMAGE-001).

use std::path::Path;
use std::time::Duration;

use container_ports::{
    BoxNetwork, BoxRun, BuildContext, ContainerRuntime, Containerfile, ImageBuild, Runtime,
    LABEL_IMAGE, LABEL_OWNER, LABEL_PROGRAM, LABEL_VERSION,
};
use container_rules::devcontainer::{self, Base, DevContainer};
use sha2::{Digest, Sha256};

use crate::error::{boxed, AppError, Failure};
use crate::{leftovers, Containers};

/// The tag of every base image, before its handle.
const OWN_BASE_PREFIX: &str = "ctxloom-next-base:";
/// The tag of the base that is made of ctxloom's own text and nothing of a project's: the one that the check's boxes are made from.
pub const OWN_BASE_TAG: &str = "ctxloom-next-base:own";

/// How long the program may take to say its version.
const PROBE_WITHIN: Duration = Duration::from_secs(120);

/// The name under which the id of the image built for a program is recorded.
pub(crate) fn agent_key(program: &str) -> String {
    format!("agent-{program}")
}

/// An agent's program as the image is made for it: what the program's adapter says, and nothing else knows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageProgram {
    /// The program's name, as a role names it.
    pub name: String,
    /// The instructions that lay the program on a base (`ARG BASE_IMAGE`, `FROM ${BASE_IMAGE}`).
    pub layer: String,
    /// The command that tries the program's version, in the image; its first line of output is said.
    pub version_command: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildRequest {
    pub programs: Vec<ImageProgram>,
    /// The instructions of the image that ctxloom brings.
    pub own_base: String,
    /// Build ctxloom's own image, whatever the project's dev container says.
    pub own_image: bool,
    /// The runtime to build for; the one that the rules choose when none is asked for.
    pub runtime: Option<Runtime>,
    /// The version of this program, which an image says it was built by.
    pub ctxloom_version: String,
}

/// What the base of the images is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BaseSource {
    /// The image that ctxloom brings: no dev container, or the person asked for it.
    Own,
    /// The image that ctxloom brings, because the project is not trusted and its dev container (the path) would run its commands.
    OwnHeldBack { devcontainer: String },
    /// The project's Dockerfile, by its path in the project.
    Dockerfile { path: String },
    /// An image that the project's dev container names.
    Image { name: String },
}

/// One image that was built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltImage {
    pub program: String,
    pub tag: String,
    /// What a start uses.
    pub id: String,
    pub size: u64,
    /// The program's own words of its version, tried in a closed box.
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildReport {
    pub runtime: Runtime,
    pub base: BaseSource,
    /// What the dev container asked for that is not taken, each in a few words.
    pub left_out: Vec<String>,
    pub images: Vec<BuiltImage>,
    /// What an earlier command left, and was removed.
    pub cleared: usize,
    /// What another data directory made, left alone.
    pub left_alone: Vec<String>,
    /// What stayed because its record could not be kept first.
    pub kept_back: Vec<String>,
}

impl Containers {
    /// Builds the images of `request`, telling `say` what it is doing as it does it, and `log` what the runtime says while it builds.
    pub fn build(
        &self,
        request: &BuildRequest,
        say: &mut dyn FnMut(&str),
        log: &mut dyn FnMut(&str),
    ) -> Result<BuildReport, Failure> {
        let runtime = self.pick(request.runtime)?;
        let claim = self.owners.claim().map_err(boxed)?;
        let cleared = leftovers::clear(&*runtime, &*self.owners, &mut |t| {
            self.show_before_removal(&*runtime, t, log);
            Ok(())
        })
        .map_err(boxed)?;
        let (left_alone, kept_back, cleared) =
            (cleared.left_alone, cleared.kept_back, cleared.removed);
        let (source, dev) = self.base_source(request)?;
        let folder = self.project.folder();
        let handle = handle_of(&source, &folder);
        let version = &request.ctxloom_version;
        let base_reference = match &source {
            // The image that a dev container names is no base to build: each program's layer is built on it.
            BaseSource::Image { name } => name.clone(),
            _ => {
                let build = base_build(request, dev.as_ref(), &folder, &handle, version);
                say("Building the base image ...");
                runtime.build(&build, log).map_err(boxed)?;
                build.tag
            }
        };
        // The check's boxes, and a start's probe, are made from ctxloom's own base and from no project's: it is there whatever the
        // images are built on.
        if handle != "own" {
            say("Building ctxloom's own base image ...");
            let own = base_build(request, None, &folder, "own", version);
            runtime.build(&own, log).map_err(boxed)?;
        }
        let mut images = Vec::new();
        for program in &request.programs {
            say(&format!(
                "Building for {} from {} ...",
                program.name,
                source.said()
            ));
            let layer = ImageBuild {
                tag: format!("ctxloom-next-{}:{handle}", program.name),
                containerfile: Containerfile::Text(program.layer.clone()),
                context: BuildContext::Nothing,
                target: None,
                args: vec![("BASE_IMAGE".to_owned(), base_reference.clone())],
                labels: vec![
                    (LABEL_IMAGE.to_owned(), "agent".to_owned()),
                    (LABEL_PROGRAM.to_owned(), program.name.clone()),
                    (LABEL_VERSION.to_owned(), version.clone()),
                ],
            };
            let facts = runtime.build(&layer, log).map_err(boxed)?;
            let tried = try_version(&*runtime, program, &layer.tag, &facts.id, &claim.id)?;
            // What a start runs is this id and no other: an image that only carries the labels is anybody's.
            self.way
                .images
                .record(runtime.runtime(), &agent_key(&program.name), &facts.id)
                .map_err(boxed)?;
            images.push(BuiltImage {
                program: program.name.clone(),
                tag: layer.tag,
                id: facts.id,
                size: facts.size,
                version: tried,
            });
        }
        Ok(BuildReport {
            runtime: runtime.runtime(),
            left_out: dev
                .map(|d| d.left_out.iter().map(devcontainer::LeftOut::said).collect())
                .unwrap_or_default(),
            base: source,
            images,
            cleared,
            left_alone,
            kept_back,
        })
    }

    /// What the images are made from: the project's dev container when there is one and the person trusts the project and has not asked
    /// for ctxloom's own, else ctxloom's own. A dev container of a project that is not trusted is held back, and named: building it
    /// would run what the project's files say.
    fn base_source(
        &self,
        request: &BuildRequest,
    ) -> Result<(BaseSource, Option<DevContainer>), Failure> {
        if request.own_image {
            return Ok((BaseSource::Own, None));
        }
        let Some(file) = self.project.devcontainer().map_err(boxed)? else {
            return Ok((BaseSource::Own, None));
        };
        if !self.project.trusted() {
            return Ok((
                BaseSource::OwnHeldBack {
                    devcontainer: file.path,
                },
                None,
            ));
        }
        let dev = devcontainer::read(&file.text, &file.dir).map_err(boxed)?;
        let source = match &dev.base {
            Base::Dockerfile { file, .. } => BaseSource::Dockerfile { path: file.clone() },
            Base::Image(name) => BaseSource::Image { name: name.clone() },
        };
        Ok((source, Some(dev)))
    }
}

impl BaseSource {
    /// As the build says where an image comes from.
    fn said(&self) -> String {
        match self {
            BaseSource::Own | BaseSource::OwnHeldBack { .. } => "ctxloom's own image".to_owned(),
            BaseSource::Dockerfile { path } => path.clone(),
            BaseSource::Image { name } => format!("the image {name}"),
        }
    }
}

/// What tells the images of one base from those of another: ctxloom's own, or the project's (by where it lies), or an image's name.
/// A handle for a person to read, not what a start goes by: that is the image's id.
fn handle_of(source: &BaseSource, folder: &Path) -> String {
    let short = |text: &str| {
        let digest = Sha256::digest(text.as_bytes());
        digest.iter().take(6).fold(String::new(), |mut hex, byte| {
            hex.push_str(&format!("{byte:02x}"));
            hex
        })
    };
    match source {
        BaseSource::Own | BaseSource::OwnHeldBack { .. } => "own".to_owned(),
        BaseSource::Dockerfile { .. } => format!("p{}", short(&folder.display().to_string())),
        BaseSource::Image { name } => format!("i{}", short(name)),
    }
}

/// The build of the base image: the project's Dockerfile when the dev container says one, else ctxloom's own.
fn base_build(
    request: &BuildRequest,
    dev: Option<&DevContainer>,
    folder: &Path,
    handle: &str,
    version: &str,
) -> ImageBuild {
    let labels = vec![
        (LABEL_IMAGE.to_owned(), "base".to_owned()),
        (LABEL_VERSION.to_owned(), version.to_owned()),
    ];
    let tag = format!("{OWN_BASE_PREFIX}{handle}");
    match dev.map(|d| &d.base) {
        Some(Base::Dockerfile {
            file,
            context,
            target,
            args,
        }) => ImageBuild {
            tag,
            containerfile: Containerfile::Path(folder.join(file)),
            context: BuildContext::Folder(folder.join(context)),
            target: target.clone(),
            args: args.clone(),
            labels,
        },
        _ => ImageBuild {
            tag,
            containerfile: Containerfile::Text(request.own_base.clone()),
            context: BuildContext::Nothing,
            target: None,
            args: Vec::new(),
            labels,
        },
    }
}

/// Tries the program's version in a closed box made from the image, and says it. A program that does not run takes its image back.
fn try_version(
    runtime: &dyn ContainerRuntime,
    program: &ImageProgram,
    tag: &str,
    id: &str,
    owner: &str,
) -> Result<String, Failure> {
    let outcome = runtime
        .run_box(&BoxRun {
            name: format!("ctxloom-next-{owner}-{}", program.name),
            image: id.to_owned(),
            network: BoxNetwork::Nothing,
            host_name: false,
            command: program.version_command.clone(),
            labels: vec![(LABEL_OWNER.to_owned(), owner.to_owned())],
            wait: PROBE_WITHIN,
        })
        .map_err(boxed)?;
    let last_line = |text: &str| {
        text.lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty())
            .map(str::to_owned)
    };
    if outcome.exit == Some(0) {
        if let Some(line) = outcome
            .stdout
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
        {
            return Ok(line.to_owned());
        }
    }
    let why = last_line(&outcome.stderr)
        .or_else(|| last_line(&outcome.stdout))
        .unwrap_or_else(|| match outcome.exit {
            Some(0) => "it said nothing".to_owned(),
            Some(code) => format!("it ended with the code {code}"),
            None => "it did not answer in time".to_owned(),
        });
    runtime.remove_image(tag).map_err(boxed)?;
    Err(boxed(AppError::ProgramDoesNotRun {
        program: program.name.clone(),
        image: tag.to_owned(),
        why,
    }))
}

#[cfg(test)]
#[path = "build.test.rs"]
mod tests;
