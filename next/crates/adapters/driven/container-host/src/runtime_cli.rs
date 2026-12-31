//! One runtime, driven by its command line.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use container_ports::{
    AgentBox, AgentPipes, BoxOutcome, BoxRun, BuildContext, ContainerRuntime, Containerfile,
    ImageBuild, ImageFacts, Kind, Labelled, NetworkFacts, NetworkMake, RunningBox, Runtime,
    RuntimeError, ServiceBox,
};
use file_system::{Fs, Perms};
use os::Mode;

use crate::args;
use crate::exec::Program;
use crate::parse;

/// How long a question to the runtime may take: what is asked of it besides a build and a box.
const ASK_WITHIN: Duration = Duration::from_secs(60);
/// How long a build may take.
const BUILD_WITHIN: Duration = Duration::from_secs(3600);
/// How long the removal of a box may take.
const REMOVE_WITHIN: Duration = Duration::from_secs(60);

/// How often a log is looked at for what a box is waited for to say.
const POLL: Duration = Duration::from_millis(100);

/// The file that a build of text is given.
const CONTAINERFILE: &str = "Containerfile";

/// Names a folder of the scratch place for one build.
static BUILDS: AtomicU64 = AtomicU64::new(0);

/// A box that is running: the runtime's own client, attached to it, and the means to remove the box when it has ended.
struct CliBox {
    name: String,
    program: Program,
    piped: run_within::Piped,
}

impl RunningBox for CliBox {
    fn name(&self) -> &str {
        &self.name
    }

    fn wait(&self) -> Result<Option<i32>, RuntimeError> {
        let ended = self.piped.wait().map_err(|e| RuntimeError::Unexpected {
            runtime: self.program.runtime.name().to_owned(),
            what: format!("waiting for the box {}: {e}", self.name),
        });
        // The box is removed whatever came of the wait: it ended, or it was ended from outside.
        let removed = self.program.ok(
            &args::remove_container(self.program.runtime, &self.name),
            REMOVE_WITHIN,
            "remove a box",
        );
        let ended = ended?;
        removed?;
        Ok(ended.code())
    }
}

/// The person's own user and group, which the box's user is.
fn user_of_the_person() -> (u32, u32) {
    // SAFETY: both calls take nothing and cannot fail.
    unsafe { (libc::getuid(), libc::getgid()) }
}

pub struct CliRuntime {
    program: Program,
    fs: Arc<dyn Fs>,
    /// Where the folders of builds of text are made, and removed again.
    scratch: PathBuf,
}

impl CliRuntime {
    pub fn new(program: Program, fs: Arc<dyn Fs>, scratch: PathBuf) -> CliRuntime {
        CliRuntime {
            program,
            fs,
            scratch,
        }
    }

    fn unexpected(&self, what: String) -> RuntimeError {
        RuntimeError::Unexpected {
            runtime: self.program.runtime.name().to_owned(),
            what,
        }
    }

    /// A folder for the instructions in `text` to be built from: the folder as the file system names it, and the folder and the file
    /// in it as the runtime is to name them.
    fn made_folder(
        &self,
        tag: &str,
        text: &str,
    ) -> Result<(PathBuf, PathBuf, PathBuf), RuntimeError> {
        let name: String = tag
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let n = BUILDS.fetch_add(1, Ordering::Relaxed);
        let dir = self
            .scratch
            .join(format!("{name}-{}-{n}", std::process::id()));
        let files = |path: &Path, e: std::io::Error| RuntimeError::Files {
            path: path.display().to_string(),
            ext_err_txt: e.to_string(),
        };
        self.fs
            .create_dir_all(&dir, Mode::DIR)
            .map_err(|e| files(&dir, e))?;
        let file = dir.join(CONTAINERFILE);
        self.fs
            .write_atomic(&file, text.as_bytes(), Perms::Exact(Mode::from_bits(0o644)))
            .map_err(|e| files(&file, e))?;
        let real = |p: &Path| self.fs.real_path(p).map_err(|e| files(p, e));
        Ok((dir.clone(), real(&dir)?, real(&file)?))
    }

    fn inspected(&self, args: Vec<String>, asked: &str) -> Result<Vec<parse::Thing>, RuntimeError> {
        let ran = self.program.ok(&args, ASK_WITHIN, asked)?;
        ran.stdout
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| parse::thing(line).map_err(|e| self.unexpected(e)))
            .collect()
    }

    fn ids(&self, args: Vec<String>, asked: &str) -> Result<Vec<String>, RuntimeError> {
        let ran = self.program.ok(&args, ASK_WITHIN, asked)?;
        let mut ids: Vec<String> = ran
            .stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        ids.sort();
        ids.dedup();
        Ok(ids)
    }

    fn labelled_of(
        &self,
        kind: Kind,
        ids: &[String],
        label: &str,
    ) -> Result<Vec<Labelled>, RuntimeError> {
        let mut found = Vec::new();
        for id in ids {
            let (args, asked) = match kind {
                Kind::Container => (args::inspect_container(id), "look at a container"),
                Kind::Network => (args::inspect_network(id), "look at a network"),
            };
            for thing in self.inspected(args, asked)? {
                // Only what carries the label counts, whatever the filter said.
                if let Some(owner) = thing.labels.get(label) {
                    found.push(Labelled {
                        kind,
                        id: thing.id,
                        name: thing.name,
                        owner: owner.clone(),
                    });
                }
            }
        }
        Ok(found)
    }
}

impl ContainerRuntime for CliRuntime {
    fn runtime(&self) -> Runtime {
        self.program.runtime
    }

    #[cfg(any(test, feature = "test-support"))]
    fn host_name(&self) -> &'static str {
        args::host_name(self.program.runtime)
    }

    fn build(
        &self,
        build: &ImageBuild,
        log: &mut dyn FnMut(&str),
    ) -> Result<ImageFacts, RuntimeError> {
        // Instructions that are text are made into a folder of their own, which is the build's context; so is the context of a Dockerfile
        // that has none. The folder was made for this build alone and goes with it, whatever came of it.
        let (file, context, scratch) = match (&build.containerfile, &build.context) {
            (Containerfile::Text(text), _) => {
                let (made, dir, file) = self.made_folder(&build.tag, text)?;
                (file, dir, Some(made))
            }
            (Containerfile::Path(file), BuildContext::Folder(folder)) => {
                (file.clone(), folder.clone(), None)
            }
            (Containerfile::Path(file), BuildContext::Nothing) => {
                let (made, dir, _) = self.made_folder(&build.tag, "")?;
                (file.clone(), dir, Some(made))
            }
        };
        let built = self.program.run(
            &args::build(self.program.runtime, build, &file, &context),
            BUILD_WITHIN,
            "build the image",
        );
        if let Some(dir) = scratch {
            let _ = self.fs.remove_dir_all(&dir);
        }
        let ran = built?;
        for line in ran.stdout.lines().chain(ran.stderr.lines()) {
            log(line);
        }
        if ran.code != Some(0) {
            return Err(self.program.refused("build the image", &ran));
        }
        self.image(&build.tag)?.ok_or_else(|| {
            self.unexpected(format!(
                "the image {} is not there after its build",
                build.tag
            ))
        })
    }

    fn image(&self, reference: &str) -> Result<Option<ImageFacts>, RuntimeError> {
        let ran = self.program.run(
            &args::inspect_images(&[reference.to_owned()]),
            ASK_WITHIN,
            "look at an image",
        )?;
        if ran.code != Some(0) {
            return Ok(None);
        }
        let mut facts = parse::images(&ran.stdout).map_err(|e| self.unexpected(e))?;
        Ok(facts.pop())
    }

    fn images_labelled(&self, label: &str) -> Result<Vec<ImageFacts>, RuntimeError> {
        let ids = self.ids(args::images_labelled(label), "list images")?;
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ran = self.program.ok(
            &args::inspect_images(&ids),
            ASK_WITHIN,
            "look at the images",
        )?;
        let facts = parse::images(&ran.stdout).map_err(|e| self.unexpected(e))?;
        Ok(facts
            .into_iter()
            .filter(|image| image.labels.contains_key(label))
            .collect())
    }

    fn remove_image(&self, reference: &str) -> Result<(), RuntimeError> {
        self.program
            .ok(
                &args::remove_image(reference),
                REMOVE_WITHIN,
                "remove an image",
            )
            .map(|_| ())
    }

    fn run_box(&self, run: &BoxRun) -> Result<BoxOutcome, RuntimeError> {
        // Made, looked at before it can do anything, then started: what a runtime's own configuration puts into every box (docker's
        // `proxies`) is as much in an agent's box as in the proxy's, and an agent's must not send its traffic where ctxloom did not say.
        let made = self.program.ok(
            &args::create_box(self.program.runtime, run),
            ASK_WITHIN,
            "make a box",
        );
        let ran = made
            .and_then(|_| self.env_refused(&run.name))
            .and_then(|refused| {
                if refused.is_empty() {
                    self.program.run(
                        &args::start_attached(&run.name),
                        run.wait,
                        "run a box",
                    )
                } else {
                    Err(self.unexpected(format!(
                        "the box {} was made with variables that ctxloom does not allow in it ({}), and is not started",
                        run.name,
                        refused.join(", ")
                    )))
                }
            });
        // A box is removed whatever came of it: it ended, was not made, or was ended for taking too long.
        let removed = self.program.ok(
            &args::remove_container(self.program.runtime, &run.name),
            REMOVE_WITHIN,
            "remove a box",
        );
        let ran = ran?;
        removed?;
        Ok(BoxOutcome {
            exit: ran.code,
            stdout: ran.stdout,
            stderr: ran.stderr,
        })
    }

    fn start_agent(
        &self,
        agent: &AgentBox,
    ) -> Result<(Arc<dyn RunningBox>, AgentPipes), RuntimeError> {
        let runtime = self.program.runtime;
        // A name that a runtime's option could misread is refused by name before anything is made.
        for mount in &agent.mounts {
            for path in [&mount.outside, &mount.inside] {
                if !args::mount_path_is_plain(path) {
                    return Err(RuntimeError::MountNotAllowed {
                        path: path.display().to_string(),
                    });
                }
            }
        }
        if !args::mount_path_is_plain(&agent.work_dir) {
            return Err(RuntimeError::MountNotAllowed {
                path: agent.work_dir.display().to_string(),
            });
        }
        // Made with the values in the runtime's own environment, never in its command line.
        self.program.ok_with(
            &args::create_agent(runtime, agent, user_of_the_person()),
            ASK_WITHIN,
            "make a box",
            &agent.env,
        )?;
        let remove = || {
            self.program.ok(
                &args::remove_container(runtime, &agent.name),
                REMOVE_WITHIN,
                "remove a box",
            )
        };
        // Looked at before it can do anything: what the image or the runtime's configuration put into it is as much its environment as
        // what ctxloom gave. A variable that is not allowed ends it before it is started.
        let given: Vec<String> = agent
            .env
            .iter()
            .map(|(name, _)| name.clone())
            .chain(agent.image_env.iter().cloned())
            .collect();
        let refused = self
            .program
            .ok(&args::inspect_env(&agent.name), ASK_WITHIN, "look at a box")
            .and_then(|ran| parse::env_names(&ran.stdout).map_err(|e| self.unexpected(e)))
            .map(|names| parse::env_refused_for_agent(&names, &given));
        match refused {
            Ok(refused) if refused.is_empty() => {}
            Ok(refused) => {
                let _ = remove();
                return Err(self.unexpected(format!(
                    "the box {} was made with variables that ctxloom does not allow in it ({}), and is not started",
                    agent.name,
                    refused.join(", ")
                )));
            }
            Err(e) => {
                let _ = remove();
                return Err(e);
            }
        }
        let started = self.program.piped(&args::start_agent(&agent.name));
        let (piped, pipes) = match started {
            Ok(started) => started,
            Err(e) => {
                let _ = remove();
                return Err(e);
            }
        };
        Ok((
            Arc::new(CliBox {
                name: agent.name.clone(),
                program: self.program.clone(),
                piped,
            }),
            AgentPipes {
                stdin: Box::new(pipes.stdin),
                stdout: Box::new(pipes.stdout),
                stderr: Box::new(pipes.stderr),
            },
        ))
    }

    fn make_network(&self, make: &NetworkMake) -> Result<NetworkFacts, RuntimeError> {
        self.program.ok(
            &args::network_create(self.program.runtime, make),
            ASK_WITHIN,
            "make a network",
        )?;
        // What was made is looked at, not taken for what was asked: a runtime that does not know an option may pass it over in silence.
        let ran = self.program.ok(
            &args::network_inspect_all(&make.name),
            ASK_WITHIN,
            "look at a network",
        )?;
        let looked = parse::network_is(self.program.runtime, make.kind, &ran.stdout)
            .and_then(|()| parse::network(&ran.stdout))
            // Looked at and found to be what was asked: only now is it said to be of that kind.
            .map(|facts| NetworkFacts {
                name: make.name.clone(),
                kind: Some(make.kind),
                ..facts
            });
        looked.map_err(|why| {
            let _ = self.program.run(
                &args::remove_network(&make.name),
                REMOVE_WITHIN,
                "remove a network",
            );
            self.unexpected(format!(
                "the network {} is not as it was asked: {why}",
                make.name
            ))
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    fn default_network(&self) -> Result<NetworkFacts, RuntimeError> {
        self.network_facts(args::default_network(self.program.runtime))
    }

    fn start_service(&self, service: &ServiceBox) -> Result<(), RuntimeError> {
        for command in args::service_commands(self.program.runtime, service) {
            if command.first().map(String::as_str) == Some("start") {
                // Between its making and its start, before it can do anything: what its environment is, as the runtime says it.
                let refused = self.env_refused(&service.name)?;
                if !refused.is_empty() {
                    let _ = self.program.run(
                        &args::remove_container(self.program.runtime, &service.name),
                        REMOVE_WITHIN,
                        "remove a box",
                    );
                    return Err(self.unexpected(format!(
                        "the box {} was made with variables that ctxloom does not allow in it ({}), and is not started",
                        service.name,
                        refused.join(", ")
                    )));
                }
            }
            self.program
                .ok(&command, ASK_WITHIN, "start a box that stays")?;
        }
        Ok(())
    }

    fn wait_logged(&self, name: &str, mark: &str, within: Duration) -> Result<bool, RuntimeError> {
        let end = Instant::now() + within;
        loop {
            if self.logs(name)?.contains(mark) {
                return Ok(true);
            }
            if Instant::now() >= end {
                return Ok(false);
            }
            std::thread::sleep(POLL);
        }
    }

    fn logs(&self, name: &str) -> Result<String, RuntimeError> {
        let ran = self
            .program
            .ok(&args::logs(name), ASK_WITHIN, "read what a box said")?;
        // What was cut is what was said last: a log that is read as a whole and is not whole is no record, and is not taken for one.
        if ran.truncated {
            return Err(self.unexpected(format!(
                "the log of {name} is longer than a read keeps, and its end was cut"
            )));
        }
        // A box's two streams are told apart by the runtime: what was said last is not known to be last, and the log is read as a whole.
        Ok(format!("{}{}", ran.stdout, ran.stderr))
    }

    fn kill(&self, name: &str) -> Result<(), RuntimeError> {
        self.program
            .ok(&args::kill(name), ASK_WITHIN, "end a box")
            .map(|_| ())
    }

    fn subnets_in_use(&self) -> Result<Vec<String>, RuntimeError> {
        let ids = self.ids(args::networks_all(), "list networks")?;
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut inspect = vec!["network".to_owned(), "inspect".to_owned()];
        inspect.extend(ids);
        let ran = self
            .program
            .ok(&inspect, ASK_WITHIN, "look at the networks")?;
        parse::subnets(&ran.stdout).map_err(|e| self.unexpected(e))
    }

    fn labelled(&self, label: &str) -> Result<Vec<Labelled>, RuntimeError> {
        let containers = self.ids(args::containers_labelled(label), "list containers")?;
        let networks = self.ids(args::networks_labelled(label), "list networks")?;
        let mut found = self.labelled_of(Kind::Container, &containers, label)?;
        found.extend(self.labelled_of(Kind::Network, &networks, label)?);
        Ok(found)
    }

    fn remove(&self, thing: &Labelled) -> Result<(), RuntimeError> {
        let args = match thing.kind {
            Kind::Container => args::remove_container(self.program.runtime, &thing.id),
            Kind::Network => args::remove_network(&thing.id),
        };
        self.program
            .ok(&args, REMOVE_WITHIN, "remove what a command left")
            .map(|_| ())
    }
}

impl CliRuntime {
    /// The variables of a box that ctxloom does not allow in it.
    fn env_refused(&self, name: &str) -> Result<Vec<String>, RuntimeError> {
        let ran = self
            .program
            .ok(&args::inspect_env(name), ASK_WITHIN, "look at a box")?;
        let names = parse::env_names(&ran.stdout).map_err(|e| self.unexpected(e))?;
        Ok(parse::env_refused(&names))
    }

    fn network_facts(&self, name: &str) -> Result<NetworkFacts, RuntimeError> {
        let ran = self.program.ok(
            &args::network_inspect_all(name),
            ASK_WITHIN,
            "look at a network",
        )?;
        parse::network(&ran.stdout).map_err(|e| self.unexpected(e))
    }
}
