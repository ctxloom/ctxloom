//! The driver: starts `ctxloom-next` under a temporary HOME and data directory, as a person or an agent would, and always cleans
//! up. What a check reads is what they can see: a command's output, what an agent was given, the processes that run.

pub mod layout;
mod terminal;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use test_dir::TestDir;
use worker_test_support::{SharedClock, TestMoments};

pub use terminal::Terminal;

use crate::reasons::{no_daemon, Failure, Why};
use layout::{RoleSpec, PROGRAM};

/// Longer than the 30 s that a command waits for a daemon to serve (`start::LIMIT`): a command that finds no daemon ends with the
/// program's own answer at 30 s, which a backstop of the same length cut off as "did not end", hiding what the program said.
const DEADLINE: Duration = Duration::from_secs(45);

/// A backstop for a command that never returns; nothing is waited for by it.
pub fn deadline() -> Duration {
    DEADLINE
}

/// What a command of the program said and how it ended.
#[derive(Clone, Debug, Default)]
pub struct Ran {
    pub line: String,
    pub code: Option<i32>,
    pub signal: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Ran {
    pub fn succeeded(&self) -> bool {
        self.code == Some(0)
    }

    pub fn said(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

/// A command that was started and goes on: "I start ...".
pub struct Started {
    pub line: String,
    child: Child,
    out: PathBuf,
    err: PathBuf,
}

/// How the process `pid` ended, if it has, without waiting for it and without reaping it (its owner still waits): the exit code
/// or the signal, read from its `/proc` entry, where an ended process that nobody has waited for is a zombie that holds its wait
/// status. `None` while it runs, and for one that its owner has already waited for.
pub fn ended_as(pid: u32) -> Option<(Option<i32>, Option<i32>)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // After the name, which may hold spaces and brackets: state is the first field, and the wait status the 50th (field 52).
    let fields: Vec<&str> = stat[stat.rfind(')')? + 1..].split_whitespace().collect();
    if fields.first() != Some(&"Z") {
        return None;
    }
    let status: i32 = fields.get(49)?.parse().ok()?;
    Some(if status & 0x7f == 0 {
        (Some((status >> 8) & 0xff), None)
    } else {
        (None, Some(status & 0x7f))
    })
}

/// Whether the process `pid` still runs: it is there and no zombie.
pub fn is_running(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rfind(')')
            .and_then(|i| stat[i + 1..].split_whitespace().next().map(|s| s != "Z"))
            .unwrap_or(false)
    })
}

impl Started {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// What it has printed so far.
    pub fn seen(&self) -> String {
        std::fs::read_to_string(&self.out).unwrap_or_default()
    }

    /// What it was, if it has ended; it is not reaped, so it can be waited for after.
    pub fn peek(&self) -> Option<Ran> {
        let (code, signal) = ended_as(self.child.id())?;
        Some(Ran {
            line: self.line.clone(),
            code,
            signal,
            stdout: std::fs::read_to_string(&self.out).unwrap_or_default(),
            stderr: std::fs::read_to_string(&self.err).unwrap_or_default(),
        })
    }

    /// `None` while it runs.
    pub fn ended(&mut self) -> Option<Ran> {
        let status = self.child.try_wait().ok().flatten()?;
        Some(self.ran(status))
    }

    /// Blocks until it has ended.
    pub fn wait(&mut self) -> Ran {
        let status = self.child.wait().expect("the command can be waited for");
        self.ran(status)
    }

    fn ran(&self, status: std::process::ExitStatus) -> Ran {
        use std::os::unix::process::ExitStatusExt;
        Ran {
            line: self.line.clone(),
            code: status.code(),
            signal: status.signal(),
            stdout: std::fs::read_to_string(&self.out).unwrap_or_default(),
            stderr: std::fs::read_to_string(&self.err).unwrap_or_default(),
        }
    }
}

/// A process of the test home, as `ps` shows it.
#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    pub argv: Vec<String>,
}

impl Proc {
    pub fn words(&self) -> String {
        self.argv.join(" ")
    }
}

/// One test's home: its directories, the program, the clock, and every process it started.
pub struct Driver {
    dir: TestDir,
    pub home: PathBuf,
    pub data: PathBuf,
    pub project: PathBuf,
    /// Where the person's commands run when it is not the project's own folder (a subfolder of it): none for the project's.
    pub works_in: Option<PathBuf>,
    pub test: PathBuf,
    pub bin: PathBuf,
    program: Option<PathBuf>,
    stand_in: PathBuf,
    pub clock: SharedClock,
    pub moments: TestMoments,
    pub names: Vec<String>,
    pub settings: BTreeMap<String, String>,
    pub roles: Vec<RoleSpec>,
    /// Roles that the project's library has, and no file of the data directory: nothing is written for them there, or it would count first.
    pub library_roles: Vec<String>,
    /// The companions that a scenario registers or installs: their programs are in `bin`, and Alice's registration is in her library.
    pub companions: Vec<crate::library_fixture::Companion>,
    /// The project's library, as a scenario about guidance sets it: written under the project before a program runs.
    pub library: crate::library_fixture::Fixture,
    /// The program that a role names as `claude` is the real one: the stand-in of the model that ctxloom asks for itself is not put first on
    /// the path (for a probe that spends real turns).
    pub real_agent: bool,
    commands: u32,
    started_pids: Vec<u32>,
    project_ready: bool,
    /// The environment of the programs carries the login that the machine's own environment holds, by the name a child is allowed
    /// (for the one probe that runs a real agent). Never read back, logged or written.
    pub pass_login: bool,
    /// More variables of the programs' environment, as a scenario sets them (an editor).
    pub extra_env: Vec<(String, String)>,
    /// The person's own library is not written again before each command: a scenario that changes it by command keeps what it made.
    pub leave_home_library: bool,
}

/// The built program that sits beside this one (`target/debug/<name>`, from `target/debug/deps/<test>` too).
fn sibling(name: &str, variable: &str) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(variable) {
        return Some(PathBuf::from(path));
    }
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?.to_owned();
    if dir.file_name().is_some_and(|n| n == "deps") {
        dir.pop();
    }
    let path = dir.join(name);
    path.exists().then_some(path)
}

/// The stand-in agent, or the end of the test: without it the `claude` of the person's own path would be started in its place, the real
/// program. It lies beside the tests once `next-acceptance` was built; a test of `ctxloom-next` alone does not build it.
fn stand_in_of(found: Option<PathBuf>) -> PathBuf {
    match found {
        Some(path) if path.is_file() => path,
        found => panic!(
            "the stand-in agent is not built ({found:?}), and a real one must not be started for it: run `just next-build` once in this worktree"
        ),
    }
}

/// The nats-server that `just nats-server` fetched, the newest of those under the repository's `target/nats-server`.
fn nats_server() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/nats-server");
    let mut found: Vec<PathBuf> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path().join("nats-server"))
        .filter(|p| p.is_file())
        .collect();
    found.sort();
    found.pop()
}

impl Driver {
    pub fn new() -> Driver {
        sweep_dead_homes();
        let dir = TestDir::new("next-acceptance");
        let root = dir.path().to_path_buf();
        let (home, data, project, test, bin) = (
            root.join("home"),
            root.join("data"),
            root.join("project"),
            root.join("test"),
            root.join("bin"),
        );
        for d in [&home, &data, &project, &test, &bin] {
            std::fs::create_dir_all(d).expect("a folder of the test home");
        }
        let stand_in = stand_in_of(sibling("stand-in-agent", "STAND_IN_AGENT"));
        let clock = SharedClock::open(&test).expect("the test clock");
        let moments = TestMoments::open(&test).expect("the test moments");
        Driver {
            program: sibling(PROGRAM, "CTXLOOM_NEXT_BIN"),
            stand_in,
            dir,
            home,
            data,
            project,
            works_in: None,
            test,
            bin,
            clock,
            moments,
            names: Vec::new(),
            settings: BTreeMap::new(),
            roles: Vec::new(),
            library_roles: Vec::new(),
            companions: Vec::new(),
            library: crate::library_fixture::Fixture::default(),
            real_agent: false,
            commands: 0,
            started_pids: Vec::new(),
            project_ready: false,
            pass_login: false,
            extra_env: Vec::new(),
            leave_home_library: false,
        }
    }

    /// Waits until `count` processes are held at `moment`, for at most [`DEADLINE`]: a moment that no process of the program reaches
    /// (its name is not one the program has) is said, and does not hold the run for ever.
    pub fn wait_held(&self, moment: &str, count: usize) -> Result<(), Failure> {
        let moments = self.moments.clone();
        let name = moment.to_owned();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(moments.wait_held(&name, count));
        });
        match rx.recv_timeout(deadline()) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(crate::reasons::wrong(e.to_string())),
            Err(_) => Err(crate::reasons::wrong(format!(
                "no process of the program was held at the moment {moment:?} within {}s",
                deadline().as_secs()
            ))),
        }
    }

    /// Puts another program in place of the one under test: for the tests of the checks, which give a command a right and a wrong
    /// answer to read.
    pub fn set_program(&mut self, program: PathBuf) {
        self.program = Some(program);
    }

    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    /// The program a role names as its agent: a script that runs the stand-in with this test home, since the environment of an
    /// agent is whatever its launcher lets through. One for each role, so a run shows which role's program it was.
    pub fn agent_program_for(&self, role: &str) -> PathBuf {
        self.bin.join(format!("claude-{role}"))
    }

    /// The roles of `agents:` whose program a test has set to another than the role's own stand-in (`agent_program_for`): the program is
    /// `claude` for every such role, found on the path of the test home, so a program that a test gives is passed on by what lies there as
    /// `claude`, by the model the role names. Two roles with one model and two programs cannot be told apart: that fails loudly.
    fn own_programs(&self) -> Vec<(&RoleSpec, &Path)> {
        let own: Vec<(&RoleSpec, &Path)> = self
            .roles
            .iter()
            .filter_map(|r| {
                r.program
                    .as_deref()
                    .filter(|p| *p != self.agent_program_for(&r.name))
                    .map(|p| (r, p))
            })
            .collect();
        for (i, (a, pa)) in own.iter().enumerate() {
            for (b, pb) in &own[i + 1..] {
                assert!(
                    a.model != b.model || pa == pb,
                    "the roles {} and {} name the model {} and different programs: the driver cannot tell them apart; give them different models",
                    a.name, b.name, a.model
                );
            }
        }
        for (role, _) in &own {
            assert!(
                self.roles.iter().filter(|r| r.model == role.model && r.name != role.name && r.program.as_deref() == Some(&self.agent_program_for(&r.name))).count() == 0,
                "the role {} has a program of its own and its model is also another role's: the driver cannot tell them apart",
                role.name
            );
        }
        own
    }

    /// `claude` on the daemon's path: the stand-in of the model that ctxloom asks for itself (a title) and of every role of `agents:`; for a
    /// role that a test gave a program of its own, that program, picked by the `--model` the role names.
    fn write_model_wrapper(&self) {
        let stand_in = &self.stand_in;
        let mut picks = String::new();
        // A real agent is the one program that the test names for its roles by their model (`library.model`): the real `claude`, found on
        // the path beyond this folder. Every other agent (an orchestrator that a test needs) is still the stand-in.
        if self.real_agent {
            let Some(model) = self.library.model.as_deref() else {
                return;
            };
            let path = std::env::var("PATH").unwrap_or_default();
            let Some(real) = path
                .split(':')
                .filter(|d| !d.is_empty() && Path::new(d) != self.bin)
                .map(|d| Path::new(d).join("claude"))
                .find(|p| p.exists())
            else {
                return;
            };
            picks.push_str(&format!(
                "      '{}') exec '{}' \"$@\" ;;\n",
                model.replace('\'', ""),
                real.display()
            ));
        }
        for (role, program) in self.own_programs() {
            // A program that is not there is the failure of that program's own start, not of this script: see `env_for`.
            picks.push_str(&format!(
                "      '{}') exec '{}' \"$@\" ;;\n",
                role.model.replace('\'', ""),
                program.display()
            ));
        }
        let pick = match picks.is_empty() {
            true => String::new(),
            false => format!(
                "prev=\nfor arg in \"$@\"; do\n  if [ \"$prev\" = --model ]; then\n    case \"$arg\" in\n{picks}    esac\n  fi\n  prev=$arg\ndone\n"
            ),
        };
        let script = format!(
            "#!/bin/sh\nCTXLOOM_NEXT_TEST_HOME='{}'\nexport CTXLOOM_NEXT_TEST_HOME\n{pick}exec '{}' \"$@\"\n",
            self.test.display(),
            stand_in.display()
        );
        let path = self.bin.join("claude");
        // Written when it changes only, and then whole under another name and renamed over it: a script that is written in place while a
        // process of another scenario forks holds the file open for writing in that child for a moment, and its exec is refused as `Text
        // file busy` (seen once, in WORKER-LOST); a renamed file is never open for writing.
        if std::fs::read_to_string(&path).is_ok_and(|now| now == script) {
            return;
        }
        let part = self.bin.join("claude.part");
        std::fs::write(&part, script).expect("the model's program");
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))
            .expect("executable");
        std::fs::rename(&part, &path).expect("the model's program in place");
    }

    /// The environment of a command of `args`. A command that starts the agent of a role whose own program is not there (a test said so:
    /// no program, or a file that is not yet) is given a path on which no `claude` lies, so that the start of the agent fails as the start of
    /// an agent whose program is missing does, and not as a script that starts and ends. Whoever the command is for is found by the role it
    /// names (`run ROLE`); a command that resumes (`worker resume NAME`) is given the path as it is: the program is there by then.
    fn env_for(&self, args: &[String]) -> Vec<(String, String)> {
        let mut env = self.env();
        let missing = match (args.first().map(String::as_str), args.get(1)) {
            (Some("run"), Some(role)) => {
                self.roles
                    .iter()
                    .find(|r| &r.name == role)
                    .is_some_and(|r| {
                        r.program
                            .as_deref()
                            .is_none_or(|p| p != self.agent_program_for(&r.name) && !p.exists())
                    })
            }
            _ => false,
        };
        if missing {
            let path = std::env::var("PATH").unwrap_or_default();
            let kept: Vec<&str> = path
                .split(':')
                .filter(|d| !d.is_empty() && !Path::new(d).join("claude").exists())
                .collect();
            for (k, v) in &mut env {
                if k == "PATH" {
                    *v = kept.join(":");
                }
            }
        }
        env
    }

    fn write_wrapper(&self, role: &str) {
        let stand_in = &self.stand_in;
        let script = format!(
            "#!/bin/sh\nCTXLOOM_NEXT_TEST_HOME='{}'\nSTAND_IN_PROGRAM='{role}'\nexport CTXLOOM_NEXT_TEST_HOME STAND_IN_PROGRAM\nexec '{}' \"$@\"\n",
            self.test.display(),
            stand_in.display()
        );
        let path = self.agent_program_for(role);
        // Written once, for the reason given at the model's program.
        if std::fs::read_to_string(&path).is_ok_and(|now| now == script) {
            return;
        }
        std::fs::write(&path, script).expect("the agent's program");
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("executable");
    }

    /// `[inferred]` An initialized project: a folder with a `.ctxloom` folder, under version control with one commit.
    pub fn ensure_project(&mut self) {
        if self.project_ready {
            return;
        }
        self.project_ready = true;
        self.init_project();
    }

    fn init_project(&mut self) {
        std::fs::create_dir_all(self.project.join(".ctxloom")).expect("the project's folder");
        std::fs::write(self.project.join("README.md"), "a project\n").expect("a file");
        let git = |args: &[&str]| {
            let _ = Command::new("git")
                .args([
                    "-c",
                    "user.name=alice",
                    "-c",
                    "user.email=alice@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .current_dir(&self.project)
                .env("HOME", &self.home)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "first"]);
    }

    /// Runs git in `dir` as a person would, in the home of the test, and says what it printed.
    pub fn git(&self, dir: &Path, args: &[&str]) -> Result<String, Failure> {
        let output = Command::new("git")
            .args([
                "-c",
                "user.name=alice",
                "-c",
                "user.email=alice@example.invalid",
            ])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .env("HOME", &self.home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .map_err(|e| crate::reasons::wrong(format!("git: {e}")))?;
        if !output.status.success() {
            return Err(crate::reasons::wrong(format!(
                "git {} in {}: {}",
                args.join(" "),
                dir.display(),
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    /// The project has no version control: its `.git` is taken away.
    pub fn without_version_control(&mut self) {
        self.ensure_project();
        let _ = std::fs::remove_dir_all(self.project.join(".git"));
    }

    /// The project has a change that is not committed: a tracked file is changed.
    pub fn with_uncommitted_change(&mut self) {
        self.ensure_project();
        let _ = std::fs::write(
            self.project.join("README.md"),
            "a project\nchanged, not committed\n",
        );
    }

    /// Writes the roles, the settings and the names the scenario has set, where the program reads them. Done before every run.
    pub fn write_files(&self) {
        self.write_model_wrapper();
        for role in &self.roles {
            self.write_wrapper(&role.name);
        }
        if !self.leave_home_library {
            crate::library_fixture::write_roles(
                &self.home,
                &self.project,
                &self.roles,
                &self.library_roles,
                &self.companions,
            );
        }
        crate::library_fixture::write_companions(&self.bin, &self.companions);
        let mut settings: serde_json::Map<String, serde_json::Value> = self
            .settings
            .iter()
            .map(|(k, v)| (k.clone(), layout::setting_json(k, v)))
            .collect();
        // Her yes to a project is the program's to write (`project trust`), and a test's own settings do not take it away.
        let held = std::fs::read_to_string(layout::settings_file(&self.data))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|file| file.get(worker_config::TRUST_PROJECTS).cloned());
        if let Some(held) = held {
            settings.insert(worker_config::TRUST_PROJECTS.to_owned(), held);
        }
        write_whole(
            &layout::settings_file(&self.data),
            &serde_json::Value::Object(settings).to_string(),
        );
        self.write_names();
    }

    /// The names the program is to give the workers it makes, where it reads them: written as soon as one is said, since a worker
    /// that an agent's tool opens is made without a command of the person's, which would write them.
    pub fn write_names(&self) {
        std::fs::write(self.test.join("names"), self.names.join("\n")).expect("names");
    }

    /// The environment of every program of the test: its own home, data directory and test home, and nothing of the machine's.
    pub fn env(&self) -> Vec<(String, String)> {
        let path = std::env::var("PATH").unwrap_or_default();
        let mut env = vec![
            ("HOME".into(), self.home.display().to_string()),
            ("CTXLOOM_DATA_DIR".into(), self.data.display().to_string()),
            (
                worker_test_support::TEST_HOME_VARIABLE.into(),
                self.test.display().to_string(),
            ),
            // The stand-in of the model that ctxloom asks for itself comes first, as `claude`; and a login by name, which no one sees.
            ("PATH".into(), format!("{}:{path}", self.bin.display())),
            ("CLAUDE_CODE_OAUTH_TOKEN".into(), "test-login".into()),
            ("TERM".into(), "xterm".into()),
            // The person's times are in the machine's zone, which the program reads once; a test home's is UTC.
            ("TZ".into(), "UTC".into()),
            ("LANG".into(), "C.UTF-8".into()),
            ("NO_COLOR".into(), "1".into()),
        ];
        env.extend(self.extra_env.iter().cloned());
        if self.pass_login {
            let login = std::env::var("CLAUDE_CODE_OAUTH_TOKEN")
                .or_else(|_| std::env::var("CTXLOOM_CHILD_CLAUDE_CODE_OAUTH_TOKEN"));
            if let Ok(login) = login {
                env.push(("CLAUDE_CODE_OAUTH_TOKEN".into(), login));
            }
        }
        if let Some(nats) = nats_server() {
            env.push((
                worker_test_support::NATS_SERVER_VARIABLE.into(),
                nats.display().to_string(),
            ));
        }
        env
    }

    pub fn program_path(&self) -> Result<&Path, Failure> {
        self.program.as_deref().ok_or_else(|| {
            no_daemon(format!("{PROGRAM} is not built: no such program beside this one, and CTXLOOM_NEXT_BIN is not set"))
        })
    }

    fn command_for(&self, program: &Path, args: &[String]) -> Command {
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .envs(self.env_for(args))
            .current_dir(self.works_in.as_ref().unwrap_or(&self.project));
        command
    }

    /// Runs the program with `args` to its end, as a person runs a command. A command that outlives the backstop is killed, said.
    pub fn run(&mut self, args: &[String]) -> Result<Ran, Failure> {
        let program = self.program_path()?.to_owned();
        self.ensure_project();
        self.write_files();
        let line = format!("{PROGRAM} {}", args.join(" "));
        let mut child = self
            .command_for(&program, args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| no_daemon(format!("cannot start {PROGRAM}: {e}")))?;
        let pid = child.id();
        let (mut out, mut err) = (
            child.stdout.take().expect("piped"),
            child.stderr.take().expect("piped"),
        );
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let (mut stdout, mut stderr) = (String::new(), String::new());
            let reader = std::thread::spawn(move || {
                let _ = err.read_to_string(&mut stderr);
                stderr
            });
            let _ = out.read_to_string(&mut stdout);
            let stderr = reader.join().unwrap_or_default();
            let status = child.wait();
            let _ = tx.send((status, stdout, stderr));
        });
        match rx.recv_timeout(deadline()) {
            Ok((status, stdout, stderr)) => {
                use std::os::unix::process::ExitStatusExt;
                let status = status.map_err(|e| no_daemon(format!("{line}: {e}")))?;
                Ok(Ran {
                    line,
                    code: status.code(),
                    signal: status.signal(),
                    stdout,
                    stderr,
                })
            }
            Err(_) => {
                // SAFETY: a plain signal to the process this call started.
                unsafe { libc::kill(i32::try_from(pid).unwrap_or(0), libc::SIGKILL) };
                Err(crate::reasons::wrong(format!(
                    "`{line}` did not end within {:?}",
                    deadline()
                )))
            }
        }
    }

    /// Starts the program with `args` and lets it go on: "I start ...".
    pub fn start(&mut self, args: &[String]) -> Result<Started, Failure> {
        let program = self.program_path()?.to_owned();
        self.ensure_project();
        self.write_files();
        self.commands += 1;
        let (out, err) = (
            self.test.join(format!("command-{}.out", self.commands)),
            self.test.join(format!("command-{}.err", self.commands)),
        );
        let child = self
            .command_for(&program, args)
            .stdin(Stdio::null())
            .stdout(File::create(&out).map_err(|e| no_daemon(e.to_string()))?)
            .stderr(File::create(&err).map_err(|e| no_daemon(e.to_string()))?)
            .spawn()
            .map_err(|e| no_daemon(format!("cannot start {PROGRAM}: {e}")))?;
        self.started_pids.push(child.id());
        self.watch_exit(child.id());
        Ok(Started {
            line: format!("{PROGRAM} {}", args.join(" ")),
            child,
            out,
            err,
        })
    }

    /// Runs the program on a terminal of its own: Alice's window.
    pub fn terminal(&mut self, args: &[String]) -> Result<Terminal, Failure> {
        let program = self.program_path()?.to_owned();
        self.ensure_project();
        self.write_files();
        let bells = self.test.join("watchers");
        let mut terminal = Terminal::spawn(
            &program,
            args,
            &self.env_for(args),
            self.works_in.as_ref().unwrap_or(&self.project),
            &bells,
        )
        .map_err(|e| no_daemon(format!("cannot start {PROGRAM} on a terminal: {e}")))?;
        terminal.line = format!("{PROGRAM} {}", args.join(" "));
        self.started_pids.push(terminal.child.id());
        self.watch_exit(terminal.child.id());
        Ok(terminal)
    }

    // --- processes -----------------------------------------------------------------------------------------------

    /// Rings the waiters of the test home when process `pid` has ended, without reaping it (the owner still waits for it).
    fn watch_exit(&self, pid: u32) {
        let bells = self.test.join("watchers");
        std::thread::spawn(move || {
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            // SAFETY: waits for a child of this process to end and leaves it waitable (`WNOWAIT`); `info` is ours.
            unsafe { libc::waitid(libc::P_PID, pid, &mut info, libc::WEXITED | libc::WNOWAIT) };
            let _ = crate::stand_in::ring_all(&bells);
        });
    }

    /// Every live process of the test home: what has its test-home variable, its home, or a working folder inside the test's.
    pub fn live(&self) -> Vec<Proc> {
        processes_in(self.root())
    }

    /// Whether `proc` is the program under test: the file it runs is that program, not another of the same name.
    fn is_program(&self, proc: &Proc) -> bool {
        let exe = std::fs::read_link(format!("/proc/{}/exe", proc.pid)).ok();
        match (&self.program, exe) {
            (Some(program), Some(exe)) => std::fs::canonicalize(program).is_ok_and(|p| p == exe),
            _ => proc.argv.first().is_some_and(|a| a.ends_with(PROGRAM)),
        }
    }

    /// The processes of this program that run as `subcommand` (`runner`): a person sees them in `ps`.
    pub fn runs(&self, subcommand: &str) -> Vec<Proc> {
        self.live()
            .into_iter()
            .filter(|p| self.is_program(p) && p.argv.iter().skip(1).any(|a| a == subcommand))
            .collect()
    }

    /// `[inferred]` The daemons: the processes `ctxloom-next daemon serve` of the program under test in this home. Neither a
    /// `daemon status` nor a `daemon stop` nor another program is one.
    pub fn daemons(&self) -> Vec<Proc> {
        self.live()
            .into_iter()
            .filter(|p| self.is_program(p) && serves(&p.argv))
            .collect()
    }

    /// A daemon serves when `ctxloom-next daemon serve` of this program runs in the home.
    pub fn daemon_serves(&self) -> bool {
        !self.daemons().is_empty()
    }

    /// Nothing can happen in a test home where nothing runs: a wait for what a program does fails at once, saying so.
    pub fn assert_something_runs(&self, waiting_for: &str) -> Result<(), Failure> {
        if self.live().is_empty() {
            return Err(no_daemon(format!("nothing of {PROGRAM} runs in the test home, so there is nothing to wait for: {waiting_for}")));
        }
        Ok(())
    }

    /// Blocks until process `pid` is gone (or never was), by its process file descriptor: no polling. `false` when it is still
    /// there after `within`, a backstop.
    pub fn wait_gone(&self, pid: u32, within: Duration) -> bool {
        // SAFETY: `pidfd_open` takes a number and flags and returns a descriptor or -1; nothing is shared.
        let fd = unsafe {
            libc::syscall(
                libc::SYS_pidfd_open,
                libc::pid_t::try_from(pid).unwrap_or(0),
                0,
            )
        };
        if fd < 0 {
            return !self.is_alive(pid);
        }
        let mut poll = libc::pollfd {
            fd: i32::try_from(fd).unwrap_or(-1),
            events: libc::POLLIN,
            revents: 0,
        };
        let millis = i32::try_from(within.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: one valid `pollfd`, which lives through the call; the descriptor is closed after.
        let ready = unsafe { libc::poll(&mut poll, 1, millis) };
        // SAFETY: the descriptor was opened above and is not used again.
        unsafe { libc::close(poll.fd) };
        // A process that ended but has not been waited for is a zombie: gone for our purposes.
        ready > 0 || !self.is_alive(pid)
    }

    pub fn is_alive(&self, pid: u32) -> bool {
        std::path::Path::new(&format!("/proc/{pid}")).exists() && !is_zombie(pid)
    }

    /// Ends everything of the test home, by number: those the driver started and those found by their environment or folder (an
    /// agent and its commands carry the test home in theirs, whatever else their launcher left out).
    pub fn kill_everything(&mut self) {
        for _ in 0..20 {
            let mut pids: Vec<u32> = self.live().into_iter().map(|p| p.pid).collect();
            pids.extend(self.started_pids.iter().copied());
            pids.retain(|p| self.is_alive(*p));
            if pids.is_empty() {
                return;
            }
            for pid in pids {
                // SAFETY: a signal to a process of this test home, found by its environment, its folder or its own word.
                unsafe { libc::kill(i32::try_from(pid).unwrap_or(0), libc::SIGKILL) };
            }
        }
    }
}

/// Every live process of the test home at `root`: what has its test-home variable, its home, or a working folder inside `root`.
fn processes_in(root: &Path) -> Vec<Proc> {
    let (marker, home) = (
        format!(
            "{}={}",
            worker_test_support::TEST_HOME_VARIABLE,
            root.join("test").display()
        ),
        format!("HOME={}", root.join("home").display()),
    );
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return found;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        if pid == std::process::id() {
            continue;
        }
        let environ = std::fs::read(entry.path().join("environ")).unwrap_or_default();
        let mine = environ
            .split(|b| *b == 0)
            .any(|v| v == marker.as_bytes() || v == home.as_bytes())
            || std::fs::read_link(entry.path().join("cwd")).is_ok_and(|cwd| cwd.starts_with(root));
        if !mine || is_zombie(pid) {
            continue;
        }
        let cmdline = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let argv = cmdline
            .split(|b| *b == 0)
            .filter(|w| !w.is_empty())
            .map(|w| String::from_utf8_lossy(w).into_owned())
            .collect();
        found.push(Proc { pid, argv });
    }
    found
}

/// When the process `pid` began, if it lives (not a zombie): from its `/proc` entry and the machine's boot time.
fn began_at(pid: u32) -> Option<std::time::SystemTime> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let fields: Vec<&str> = stat[stat.rfind(')')? + 1..].split_whitespace().collect();
    if fields.first() == Some(&"Z") {
        return None;
    }
    // Field 22, in clock ticks since boot; the state is field 3, so it is the 20th after the name.
    let ticks: u64 = fields.get(19)?.parse().ok()?;
    let boot: u64 = std::fs::read_to_string("/proc/stat")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()?;
    // SAFETY: `sysconf` takes a name and returns a number.
    let per_second = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) })
        .ok()?
        .max(1);
    Some(
        std::time::UNIX_EPOCH
            + Duration::from_secs(boot)
            + Duration::from_millis(ticks * 1000 / per_second),
    )
}

/// The homes of tests that are gone are ended and removed: a test killed at its time limit cannot clean up after itself. A home is
/// `<temp>/next-acceptance-<number of the test process>-<n>`. Its test lives when that process lives and began before the home was last
/// touched; a number that was given out again is a process that began after, and keeps no home. Never the home of a living test,
/// for others run beside it.
fn sweep_dead_homes() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let owner = name
            .strip_prefix("next-acceptance-")
            .and_then(|rest| rest.split_once('-'))
            .and_then(|(pid, n)| Some((pid.parse::<u32>().ok()?, n.parse::<u32>().ok()?)))
            .map(|(pid, _)| pid);
        let Some(owner) = owner else { continue };
        let touched = entry.metadata().and_then(|m| m.modified()).ok();
        let lives = began_at(owner)
            .zip(touched)
            .is_none_or(|(began, touched)| began <= touched);
        if lives && began_at(owner).is_some() {
            continue;
        }
        let root = entry.path();
        for _ in 0..20 {
            let found = processes_in(&root);
            if found.is_empty() {
                break;
            }
            for proc in found {
                // SAFETY: a signal to a process of a home whose test is gone, found by its environment or its folder.
                unsafe { libc::kill(i32::try_from(proc.pid).unwrap_or(0), libc::SIGKILL) };
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}

impl Default for Driver {
    fn default() -> Self {
        Driver::new()
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        // [inferred] `NEXT_ACCEPTANCE_KEEP=FOLDER` keeps a copy of each home's data directory (the logs of the real processes) and its
        // test home, before the processes are ended and the home goes: the way to read why a scenario failed.
        if let Some(keep) = std::env::var_os("NEXT_ACCEPTANCE_KEEP").filter(|k| !k.is_empty()) {
            let to = Path::new(&keep).join(self.root().file_name().unwrap_or_default());
            let _ = std::fs::create_dir_all(&to);
            for part in [&self.data, &self.test] {
                let _ = Command::new("cp").arg("-r").arg(part).arg(&to).status();
            }
        }
        self.kill_everything();
    }
}

/// Whether a command line is that of the daemon itself: `daemon serve`, not `daemon status` or `daemon stop`.
fn serves(argv: &[String]) -> bool {
    argv.windows(2)
        .any(|pair| pair[0] == "daemon" && pair[1] == "serve")
}

fn is_zombie(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| {
        s.rsplit_once(')')
            .is_some_and(|(_, r)| r.trim_start().starts_with('Z'))
    })
}

/// Whether a failure of the driver says that nothing of the program exists.
pub fn is_no_daemon(failure: &Failure) -> bool {
    failure.why == Why::NoDaemon
}

#[cfg(test)]
#[path = "mod.test.rs"]
mod tests;

/// A file written whole or not at all: the program reads the roles, settings and guidance while a step changes them, and a file that
/// is half written is read as a fault of the file (found by running a scenario 24 times beside load).
fn write_whole(file: &std::path::Path, text: &str) {
    let part = file.with_extension("part");
    std::fs::write(&part, text).expect("a file of the test home");
    std::fs::rename(&part, file).expect("a file of the test home");
}
