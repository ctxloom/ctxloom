//! One runtime, driven by its command line.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use container_ports::{
    AgentBox, AgentPipes, BoxOutcome, BoxRun, BuildContext, ContainerRuntime, Containerfile, Cut,
    ImageBuild, ImageFacts, Kind, Labelled, NetworkFacts, NetworkMake, RunningBox, Runtime,
    RuntimeError, ServiceBox, StreamBox, StreamOutcome,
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
    /// How the box ended, once it has been waited for and removed: the same answer ever after.
    ended: std::sync::Mutex<Option<Option<i32>>>,
    /// Whether the runtime ended a program of it for want of memory, as it said before the box was removed.
    out_of_memory: std::sync::atomic::AtomicBool,
}

impl CliBox {
    /// The box has ended: removed, whatever came of the wait, and its code kept.
    fn finish(
        &self,
        waited: Result<Option<i32>, RuntimeError>,
    ) -> Result<Option<i32>, RuntimeError> {
        // Asked before the box is removed: what the runtime knows of it goes with it.
        let oom = self.program.run(
            &args::oom_killed(&self.name),
            ASK_WITHIN,
            "ask whether a box ran out of memory",
        );
        if oom.is_ok_and(|ran| ran.code == Some(0) && ran.stdout.trim() == "true") {
            self.out_of_memory
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let removed = self.program.ok(
            &args::remove_container(self.program.runtime, &self.name),
            REMOVE_WITHIN,
            "remove a box",
        );
        let code = waited?;
        removed?;
        *self
            .ended
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(code);
        Ok(code)
    }

    fn wait_failed(&self, e: impl std::fmt::Display) -> RuntimeError {
        RuntimeError::Unexpected {
            runtime: self.program.runtime.name().to_owned(),
            what: format!("waiting for the box {}: {e}", self.name),
        }
    }

    fn already(&self) -> Option<Option<i32>> {
        *self
            .ended
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl RunningBox for CliBox {
    fn name(&self) -> &str {
        &self.name
    }

    fn pid(&self) -> u32 {
        self.piped.id()
    }

    fn wait(&self) -> Result<Option<i32>, RuntimeError> {
        // The box is removed whatever came of the wait: it ended, or it was ended from outside.
        if let Some(code) = self.already() {
            return Ok(code);
        }
        let waited = self
            .piped
            .wait()
            .map(|status| status.code())
            .map_err(|e| self.wait_failed(e));
        self.finish(waited)
    }

    fn out_of_memory(&self) -> bool {
        self.out_of_memory.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn try_wait(&self) -> Result<Option<Option<i32>>, RuntimeError> {
        if let Some(code) = self.already() {
            return Ok(Some(code));
        }
        match self.piped.try_wait() {
            Ok(None) => Ok(None),
            Ok(Some(status)) => self.finish(Ok(status.code())).map(Some),
            Err(e) => Err(self.wait_failed(e)),
        }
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
    /// Whether the runtime can hold a limit on memory, asked of it once: the question is a slow one (podman gathers all it knows of the
    /// machine to answer it), and every box that is made would otherwise ask it again.
    can_limit_memory: std::sync::OnceLock<bool>,
}

impl CliRuntime {
    pub fn new(program: Program, fs: Arc<dyn Fs>, scratch: PathBuf) -> CliRuntime {
        CliRuntime {
            program,
            fs,
            scratch,
            can_limit_memory: std::sync::OnceLock::new(),
        }
    }

    /// The file of Docker's list of system calls, which every container that this makes is given by its path.
    fn seccomp(&self) -> Result<PathBuf, RuntimeError> {
        crate::seccomp::put(&*self.fs, &self.scratch).map_err(|e| RuntimeError::Files {
            path: self.scratch.display().to_string(),
            ext_err_txt: e.to_string(),
        })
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
            let things = match self.inspected(args, asked) {
                Ok(things) => things,
                // Gone between the list and the look (a box that ended and was removed): there is nothing of it to find.
                Err(RuntimeError::Refused { last, .. }) if said_to_be_gone(kind, &last) => continue,
                Err(e) => return Err(e),
            };
            for thing in things {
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

/// Whether a runtime's refusal says, in the runtime's own words, that what was asked about is not there: podman's and docker's "no such
/// container", and the ways a network is said not to be there. Any other refusal (a socket that cannot be reached, a file that is
/// missing) says nothing of the thing, and is not taken for its absence.
fn said_to_be_gone(kind: Kind, last: &str) -> bool {
    let last = last.to_lowercase();
    match kind {
        Kind::Container => last.contains("no such container"),
        Kind::Network => {
            last.contains("no such network")
                || (last.contains("network") && last.contains("not found"))
        }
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

    fn can_limit_memory(&self) -> bool {
        *self
            .can_limit_memory
            .get_or_init(|| match self.program.runtime {
                Runtime::Docker => true,
                // A rootless podman holds a limit on memory only where its user has the memory controller; what it cannot say is taken to hold.
                Runtime::Podman => self
                    .program
                    .ok(
                        &args::cgroup_controllers(),
                        ASK_WITHIN,
                        "ask for the controllers",
                    )
                    .map_or(true, |ran| {
                        ran.stdout
                            .split(|c: char| !c.is_alphanumeric())
                            .any(|w| w == "memory")
                    }),
            })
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
        // The steps of a build are given the list too where the runtime lets them have one: podman does; docker's builder has no such switch.
        let mut words = args::build(self.program.runtime, build, &file, &context);
        if self.program.runtime == Runtime::Podman {
            words = args::secured(words, &self.seccomp()?);
        }
        let built = self.program.run(&words, BUILD_WITHIN, "build the image");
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
        // The runtime is told, as it makes the box, to pass nothing of the person's environment in (`args::create_box`).
        let made = self.seccomp().and_then(|seccomp| {
            self.program.ok(
                &args::secured(
                    args::create_box(self.program.runtime, run, self.can_limit_memory()),
                    &seccomp,
                ),
                ASK_WITHIN,
                "make a box",
            )
        });
        let ran = made.and_then(|_| {
            self.program
                .run(&args::start_attached(&run.name), run.wait, "run a box")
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
        // The values are not given to the runtime at all: they go to the box's first process on its input once it runs.
        let env_input = args::env_file(&agent.env)?;
        self.program.ok(
            &args::secured(
                args::create_agent(runtime, agent, user_of_the_person()),
                &self.seccomp()?,
            ),
            ASK_WITHIN,
            "make a box",
        )?;
        let remove = || {
            self.program.ok(
                &args::remove_container(runtime, &agent.name),
                REMOVE_WITHIN,
                "remove a box",
            )
        };
        let started = self.program.piped(&args::start_agent(&agent.name));
        let (piped, mut pipes) = match started {
            Ok(started) => started,
            Err(e) => {
                let _ = remove();
                return Err(e);
            }
        };
        if let Err(e) = pipes
            .stdin
            .write_all(&env_input)
            .and_then(|()| pipes.stdin.flush())
        {
            // A box that cannot be given its environment does not run.
            let _ = ContainerRuntime::kill(self, &agent.name);
            let _ = remove();
            return Err(self.unexpected(format!("the box could not be given its environment: {e}")));
        }
        Ok((
            Arc::new(CliBox {
                name: agent.name.clone(),
                program: self.program.clone(),
                piped,
                ended: std::sync::Mutex::new(None),
                out_of_memory: std::sync::atomic::AtomicBool::new(false),
            }),
            AgentPipes {
                stdin: Box::new(pipes.stdin),
                stdout: Box::new(pipes.stdout),
                stderr: Box::new(pipes.stderr),
            },
        ))
    }

    fn run_stream(
        &self,
        run: &StreamBox,
        sink: &mut dyn std::io::Write,
    ) -> Result<StreamOutcome, RuntimeError> {
        for path in &run.read_only {
            if !args::mount_path_is_plain(path) {
                return Err(RuntimeError::MountNotAllowed {
                    path: path.display().to_string(),
                });
            }
        }
        let runtime = self.program.runtime;
        self.program.ok(
            &args::secured(
                args::create_stream(runtime, run, user_of_the_person(), self.can_limit_memory()),
                &self.seccomp()?,
            ),
            ASK_WITHIN,
            "make a box",
        )?;
        let streamed = self.stream_of(run, sink);
        // A box is removed whatever came of it: it ended, was ended by its name, or could not be started.
        let removed = self.program.ok(
            &args::remove_container(runtime, &run.name),
            REMOVE_WITHIN,
            "remove a box",
        );
        let outcome = streamed?;
        removed?;
        Ok(outcome)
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
        let seccomp = self.seccomp()?;
        for (n, command) in
            args::service_commands(self.program.runtime, service, self.can_limit_memory())
                .into_iter()
                .enumerate()
        {
            // The first is the creation; the rest join it to its networks and start it.
            let command = if n == 0 {
                args::secured(command, &seccomp)
            } else {
                command
            };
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

    fn is_running(&self, name: &str) -> Result<bool, RuntimeError> {
        // A box that is not there is not running: the runtime's own "no such container" is the answer. A runtime that cannot say is no
        // answer, and is told.
        let ran = self
            .program
            .run(&args::running(name), ASK_WITHIN, "look at a box")?;
        if ran.code == Some(0) {
            return Ok(ran.stdout.trim() == "true");
        }
        if said_to_be_gone(Kind::Container, &ran.stderr) {
            return Ok(false);
        }
        Err(self.program.refused("look at a box", &ran))
    }

    fn wait_ended(&self, name: &str, within: Duration) -> Result<bool, RuntimeError> {
        match self
            .program
            .run(&args::wait_ended(name), within, "wait for a box to end")
        {
            // It ended, or the runtime says there is no such box: either way it does not run. Any other failure of the wait is no end.
            Ok(ran) if ran.code == Some(0) || said_to_be_gone(Kind::Container, &ran.stderr) => {
                Ok(true)
            }
            Ok(ran) => Err(self.program.refused("wait for a box to end", &ran)),
            Err(RuntimeError::TimedOut { .. }) => Ok(false),
            Err(other) => Err(other),
        }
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

/// How much of what a stream box says on its error output is kept.
const STDERR_KEPT: usize = 16 * 1024;

impl CliRuntime {
    /// Starts the box attached, gives it its input and reads its output into `sink`: past the size or the time it is ended by its name.
    fn stream_of(
        &self,
        run: &StreamBox,
        sink: &mut dyn std::io::Write,
    ) -> Result<StreamOutcome, RuntimeError> {
        use std::io::Read as _;
        use std::sync::atomic::AtomicBool;
        use std::sync::mpsc;

        let (piped, mut pipes) = self.program.piped(&args::start_agent(&run.name))?;
        let said = |what: String| self.unexpected(format!("the box {}: {what}", run.name));
        // The input is given and closed: a box that reads to its end finds it.
        let given = pipes
            .stdin
            .write_all(&run.input)
            .and_then(|()| pipes.stdin.flush());
        drop(pipes.stdin);
        let too_long = AtomicBool::new(false);
        let timed_out = AtomicBool::new(false);
        let (done, waiting) = mpsc::channel::<()>();
        let mut bytes = 0u64;
        let mut written: Result<(), std::io::Error> = Ok(());
        let (stderr, ended) = std::thread::scope(|scope| {
            // The time: when it is over the box is ended by its name, and what it said up to then stays.
            let timed = &timed_out;
            let watch = scope.spawn(move || {
                if waiting
                    .recv_timeout(run.within)
                    .is_err_and(|e| e == mpsc::RecvTimeoutError::Timeout)
                {
                    timed.store(true, Ordering::SeqCst);
                    let _ = ContainerRuntime::kill(self, &run.name);
                }
            });
            let error_output = scope.spawn(|| {
                let mut kept = Vec::new();
                let _ = pipes
                    .stderr
                    .by_ref()
                    .take(STDERR_KEPT as u64)
                    .read_to_end(&mut kept);
                // What is not kept is still read, so that the box never waits for somebody to read it.
                let _ = std::io::copy(&mut pipes.stderr, &mut std::io::sink());
                String::from_utf8_lossy(&kept).into_owned()
            });
            let mut chunk = vec![0u8; 64 * 1024];
            loop {
                let n = match pipes.stdout.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                let room = run.max_bytes.saturating_sub(bytes);
                let take = usize::try_from(room).map_or(n, |room| room.min(n));
                if take > 0 && written.is_ok() {
                    written = sink.write_all(&chunk[..take]);
                    bytes += take as u64;
                }
                // Past the limit nothing is kept, and the box is ended; what it still says is read and thrown away.
                if take < n && !too_long.swap(true, Ordering::SeqCst) {
                    let _ = ContainerRuntime::kill(self, &run.name);
                }
            }
            let ended = piped.wait();
            let _ = done.send(());
            let _ = watch.join();
            (error_output.join().unwrap_or_default(), ended)
        });
        given.map_err(|e| said(format!("it was not given its input: {e}")))?;
        written.map_err(|e| said(format!("what it said could not be kept: {e}")))?;
        let status = ended.map_err(|e| said(format!("waiting for it: {e}")))?;
        let cut = if too_long.load(Ordering::SeqCst) {
            Some(Cut::TooLong)
        } else if timed_out.load(Ordering::SeqCst) {
            Some(Cut::TimedOut)
        } else {
            None
        };
        Ok(StreamOutcome {
            exit: status.code(),
            stderr,
            bytes,
            cut,
        })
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
