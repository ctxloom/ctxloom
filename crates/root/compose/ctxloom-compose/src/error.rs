//! Why the wiring could not do what it was asked.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic, Report};

/// This crate's en-US messages.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// Open for extension: a new variant is not a breaking change.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum LibError {
    /// The home variable is not set (or is empty).
    NoHome { variable: String },
    /// A test build whose harness declared itself was pointed at the real
    /// account's ctxloom home.
    RealHomeInTest { home: String },
    /// A command whose project root is in a temporary location was pointed at
    /// the account's real ctxloom home, without the override
    /// ([`crate::temp_root::OVERRIDE_VARIABLE`]).
    TempRootOnRealStore { root: String, home: String },
    /// A test build whose test's lifeline is cut: the test that started this
    /// command has ended, and what it made is gone or going.
    TestEnded { lifeline: String },
    /// A bare `--root`: the flag names a directory (`--root=<dir>`).
    BareRoot { flag: String },
    /// A session id that is not a UUID.
    BadSession { session: String, detail: String },
    /// No runtime could be started to open the store.
    NoRuntime { detail: String },
    /// An answer that could not be written out.
    Output { detail: String },
    /// The project could not be named (S54).
    Project(Report),
    /// The user's one daemon serves another ctxloom home than this
    /// command's: one daemon per OS user, never a second.
    DaemonOtherHome { home: String, daemon_home: String },
    /// The user's one daemon advertises a discovery file of a format this
    /// client does not read (`found`, newer than `current`): that daemon is
    /// newer than this client, so none is started beside it.
    DaemonNewer { found: u32, current: u32 },
    /// A dry run's names in a ctxloom project nothing has named yet: a dry
    /// run never mints a project id (owner ruling 2026-11-14), so it is
    /// refused and writes nothing. (A command that must name its project
    /// mints the id at its root instead.)
    ProjectUnnamed { root: String },
    /// A run in a project root (named by `--root` or `CTXLOOM_ROOT`) that has
    /// no `.ctxloom` directory: only `init` makes the project, and a run
    /// writes none of it first.
    ProjectNotMade { root: String },
    /// No project root: no `.ctxloom` of its own, no git root, and no
    /// `--root` or `CTXLOOM_ROOT` (the user's home is never taken for one).
    ProjectRootNeeded { cwd: String },
    /// `daemon serve` found another daemon holding the account's
    /// single-instance lock: that one serves, and this one does not.
    DaemonInstanceHeld { lock: String },
    /// A client gave up waiting for the daemon after `seconds`, the phase it
    /// last saw it in (`not-started`, `warming` or `stalled`, as
    /// [`crate::daemon::Phase::key`] says it): a failure, for a retry may
    /// find it.
    DaemonWaitExpired { phase: String, seconds: u64 },
    /// A client run inside a session (`variable`, `CTXLOOM_SESSION`, is set)
    /// found no daemon serving: such a client only connects, and starts none.
    ChildDaemonUnreachable { variable: String },
    /// A client run inside a session (`variable`, `CTXLOOM_SESSION`, is set)
    /// was asked to start a daemon (`daemon ensure`, `start`, `resolve`):
    /// such a client never starts one.
    ChildDaemonStartRefused { variable: String },
    /// A contained child would start with no ctxloom it can run: the guest
    /// binary at `path` is absent, or is not a static executable (a dynamic
    /// one needs the host's libc, which the image does not carry). Refused
    /// at the launch, never found out mid-turn when the engine cannot start
    /// its MCP server.
    ContainerGuestUnusable { path: String },
    /// A contained child's endpoint for the daemon (`endpoint`) names the
    /// host's loopback, which inside a container is the container's own: the
    /// child's MCP server and hooks would never reach the daemon.
    ContainerDaemonUnreachable { endpoint: String },
    /// The daemon's supervisor gave up on this build (`why`, at `at`, a
    /// time as a person reads it) and left a record: no client starts a
    /// daemon of this build again until `ctxloom daemon start` clears it.
    DaemonGaveUp { why: String, at: String },
    /// The variable that sets how long a client waits for the daemon
    /// ([`crate::daemon::WAIT_VARIABLE`]) holds `value`, which is not a whole
    /// number of seconds above zero.
    DaemonWaitInvalid { variable: String, value: String },
    /// A library tree's checkout harp (`.ctxloom/state/checkout`, L2) could
    /// not be read, minted or written.
    Checkout { path: String, detail: String },
    /// A library tree could not be walked or a file of it read (step 10c
    /// U13 rework, the scanner).
    Scan { path: String, detail: String },
    /// More than one `.devcontainer/<folder>/devcontainer.json`, and no
    /// `.devcontainer/devcontainer.json` or `.devcontainer.json` to say which
    /// one is the project's: refused, never guessed. `paths` is every one found.
    DevcontainerAmbiguous { paths: String },
    /// A `devcontainer.json` that could not be read or is not JSON (comments
    /// aside).
    DevcontainerUnreadable { path: String, detail: String },
    /// The home config, which the daemon reads before it starts, does not
    /// read: the daemon does not start (a failure, 32, never the decline a
    /// spawner waits on). `path` is the config file; `cause` why.
    DaemonConfigUnreadable { path: String, cause: Report },
    /// `ctxloom library migrate` could not move the home's library at `step`;
    /// what it had made is a staging directory it removes on its next run, and
    /// the originals are untouched.
    LibraryMigrate {
        step: String,
        detail: String,
        /// Whether the library was in place when it failed: some originals may have been moved.
        placed: bool,
    },
    /// A hook's payload on standard input is longer than the bound
    /// ([`crate::hook_input::MAX_HOOK_INPUT_BYTES`]); it is refused.
    HookInputTooLarge { limit: u64 },
}

impl cli_support::ExitClass for LibError {
    /// A read in a project nothing has named, and a daemon that found
    /// another holding the lock, are declines (48); every other wiring error
    /// failed (32).
    fn exit(&self) -> cli_support::Exit {
        match self {
            LibError::ProjectUnnamed { .. }
            | LibError::ProjectNotMade { .. }
            | LibError::ProjectRootNeeded { .. }
            | LibError::DaemonInstanceHeld { .. }
            | LibError::ChildDaemonUnreachable { .. }
            | LibError::ChildDaemonStartRefused { .. }
            | LibError::DevcontainerAmbiguous { .. }
            | LibError::HookInputTooLarge { .. } => cli_support::Exit::REFUSED,
            _ => cli_support::Exit::FAILED,
        }
    }
}

impl fmt::Display for LibError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for LibError {}

impl Diagnostic for LibError {
    fn code(&self) -> &str {
        match self {
            LibError::NoHome { .. } => code!("no-home"),
            LibError::RealHomeInTest { .. } => code!("real-home-in-test"),
            LibError::TempRootOnRealStore { .. } => code!("temp-root-on-real-store"),
            LibError::TestEnded { .. } => code!("test-ended"),
            LibError::BareRoot { .. } => code!("bare-root"),
            LibError::BadSession { .. } => code!("bad-session"),
            LibError::NoRuntime { .. } => code!("no-runtime"),
            LibError::Output { .. } => code!("output"),
            LibError::Project(cause) => cause.code(),
            LibError::DaemonOtherHome { .. } => code!("daemon-other-home"),
            LibError::DaemonNewer { .. } => code!("daemon-newer"),
            LibError::ProjectUnnamed { .. } => code!("project-unnamed"),
            LibError::ProjectNotMade { .. } => code!("project-not-made"),
            LibError::ProjectRootNeeded { .. } => code!("project-root-needed"),
            LibError::Checkout { .. } => code!("checkout"),
            LibError::Scan { .. } => code!("scan"),
            LibError::DevcontainerAmbiguous { .. } => code!("devcontainer-ambiguous"),
            LibError::DevcontainerUnreadable { .. } => code!("devcontainer-unreadable"),
            LibError::DaemonInstanceHeld { .. } => code!("daemon-instance-held"),
            LibError::DaemonWaitExpired { .. } => code!("daemon-wait-expired"),
            LibError::ChildDaemonUnreachable { .. } => code!("child-daemon-unreachable"),
            LibError::ChildDaemonStartRefused { .. } => code!("child-daemon-start-refused"),
            LibError::ContainerGuestUnusable { .. } => code!("container-guest-unusable"),
            LibError::ContainerDaemonUnreachable { .. } => code!("container-daemon-unreachable"),
            LibError::DaemonWaitInvalid { .. } => code!("daemon-wait-invalid"),
            LibError::DaemonGaveUp { .. } => code!("daemon-gave-up"),
            LibError::DaemonConfigUnreadable { .. } => code!("daemon-config-unreadable"),
            LibError::HookInputTooLarge { .. } => code!("hook-input-too-large"),
            LibError::LibraryMigrate { .. } => code!("library-migrate"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            LibError::NoHome { variable } => vec![("variable", variable.as_str().into())],
            LibError::RealHomeInTest { home } => vec![("home", home.as_str().into())],
            LibError::TempRootOnRealStore { root, home } => {
                vec![
                    ("root", root.as_str().into()),
                    ("home", home.as_str().into()),
                ]
            }
            LibError::TestEnded { lifeline } => vec![("lifeline", lifeline.as_str().into())],
            LibError::BareRoot { flag } => vec![("flag", flag.as_str().into())],
            LibError::BadSession { session, detail } => vec![
                ("session", session.as_str().into()),
                ("ext_err_txt", detail.as_str().into()),
            ],
            LibError::NoRuntime { detail } => vec![("ext_err_txt", detail.as_str().into())],
            LibError::Output { detail } => vec![("ext_err_txt", detail.as_str().into())],
            LibError::Project(cause) => cause.args(),
            LibError::DaemonOtherHome { home, daemon_home } => vec![
                ("home", home.as_str().into()),
                ("daemon_home", daemon_home.as_str().into()),
            ],
            LibError::DaemonNewer { found, current } => vec![
                ("found", found.to_string().into()),
                ("current", current.to_string().into()),
            ],
            LibError::ProjectUnnamed { root } | LibError::ProjectNotMade { root } => {
                vec![("root", root.as_str().into())]
            }
            LibError::ProjectRootNeeded { cwd } => vec![("cwd", cwd.as_str().into())],
            LibError::DevcontainerAmbiguous { paths } => vec![("paths", paths.as_str().into())],
            LibError::Checkout { path, detail }
            | LibError::Scan { path, detail }
            | LibError::DevcontainerUnreadable { path, detail } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", detail.as_str().into()),
            ],
            LibError::HookInputTooLarge { limit } => vec![("limit", limit.to_string().into())],
            LibError::LibraryMigrate {
                step,
                detail,
                placed,
            } => vec![
                ("step", step.as_str().into()),
                ("detail", detail.as_str().into()),
                ("placed", Arg::Uint(u64::from(*placed))),
            ],
            LibError::DaemonInstanceHeld { lock } => vec![("lock", lock.as_str().into())],
            LibError::DaemonConfigUnreadable { path, cause } => vec![
                ("path", path.as_str().into()),
                ("cause", Arg::nested(cause)),
            ],
            LibError::DaemonWaitInvalid { variable, value } => vec![
                ("variable", variable.as_str().into()),
                ("value", value.as_str().into()),
            ],
            LibError::DaemonGaveUp { why, at } => {
                vec![("why", why.as_str().into()), ("at", at.as_str().into())]
            }
            LibError::DaemonWaitExpired { phase, seconds } => vec![
                ("phase", phase.as_str().into()),
                ("seconds", seconds.to_string().into()),
            ],
            LibError::ChildDaemonUnreachable { variable }
            | LibError::ChildDaemonStartRefused { variable } => {
                vec![("variable", variable.as_str().into())]
            }
            LibError::ContainerGuestUnusable { path } => vec![("path", path.as_str().into())],
            LibError::ContainerDaemonUnreachable { endpoint } => {
                vec![("endpoint", endpoint.as_str().into())]
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
fn temp_root_sample() -> LibError {
    LibError::TempRootOnRealStore {
        root: "/tmp/proj".to_string(),
        home: "/home/a/.ctxloom".to_string(),
    }
}

/// One value of every error here, for a catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let mut samples: Vec<Box<dyn Diagnostic>> = vec![
        Box::new(LibError::NoHome {
            variable: "HOME".to_string(),
        }),
        Box::new(LibError::RealHomeInTest {
            home: "/home/a/.ctxloom".to_string(),
        }),
        Box::new(temp_root_sample()),
        Box::new(LibError::TestEnded {
            lifeline: "/tmp/ctxloom-test-lifelines/1-2.lock".to_string(),
        }),
        Box::new(LibError::BareRoot {
            flag: "--root".to_string(),
        }),
        Box::new(LibError::BadSession {
            session: "x".to_string(),
            detail: "invalid length".to_string(),
        }),
        Box::new(LibError::Output {
            detail: "broken pipe".to_string(),
        }),
        Box::new(LibError::NoRuntime {
            detail: "too many open files".to_string(),
        }),
        Box::new(LibError::DaemonOtherHome {
            home: "/home/u/.ctxloom-other".to_string(),
            daemon_home: "/home/u".to_string(),
        }),
        Box::new(LibError::DaemonNewer {
            found: 2,
            current: 1,
        }),
        Box::new(LibError::ProjectRootNeeded {
            cwd: "/home/u/newproj".to_string(),
        }),
        Box::new(LibError::ProjectNotMade {
            root: "/home/u/newproj".to_string(),
        }),
        Box::new(LibError::ProjectUnnamed {
            root: "/work/app".to_string(),
        }),
        Box::new(LibError::DaemonInstanceHeld {
            lock: "/home/u/.ctxloom/daemon/daemon.lock".to_string(),
        }),
        Box::new(LibError::LibraryMigrate {
            step: "copy".to_string(),
            detail: "permission denied".to_string(),
            placed: false,
        }),
        Box::new(LibError::DaemonConfigUnreadable {
            path: "/home/u/.ctxloom/config.yaml".to_string(),
            cause: Report::new("library-application-config-unparsable"),
        }),
        Box::new(LibError::ContainerGuestUnusable {
            path: "/home/u/.local/lib/ctxloom/ctxloom-guest".to_string(),
        }),
        Box::new(LibError::ContainerDaemonUnreachable {
            endpoint: "https://127.0.0.1:38831".to_string(),
        }),
        Box::new(LibError::ChildDaemonUnreachable {
            variable: "CTXLOOM_SESSION".to_string(),
        }),
        Box::new(LibError::ChildDaemonStartRefused {
            variable: "CTXLOOM_SESSION".to_string(),
        }),
        Box::new(LibError::DaemonWaitExpired {
            phase: "warming".to_string(),
            seconds: 300,
        }),
        Box::new(LibError::DaemonGaveUp {
            why: "5 crashes with no 10 minutes of healthy service between, the last: exit 32"
                .to_string(),
            at: "2026-12-07T10:15:00Z".to_string(),
        }),
        Box::new(LibError::DaemonWaitInvalid {
            variable: "CTXLOOM_DAEMON_WAIT".to_string(),
            value: "soon".to_string(),
        }),
        Box::new(LibError::Checkout {
            path: "/work/app/.ctxloom/state/checkout".to_string(),
            detail: "permission denied".to_string(),
        }),
        Box::new(LibError::Scan {
            path: "/work/app/.ctxloom".to_string(),
            detail: "permission denied".to_string(),
        }),
        Box::new(LibError::DevcontainerAmbiguous {
            paths: "/work/app/.devcontainer/a/devcontainer.json, /work/app/.devcontainer/b/devcontainer.json"
                .to_string(),
        }),
        Box::new(LibError::DevcontainerUnreadable {
            path: "/work/app/.devcontainer/devcontainer.json".to_string(),
            detail: "expected value at line 1".to_string(),
        }),
        Box::new(LibError::HookInputTooLarge { limit: 16_777_216 }),
    ];
    samples.extend(daemon_samples());
    samples
}

/// One value of every diagnostic the daemon's flush and wait say, for the
/// same catalog test.
#[cfg(any(test, feature = "test-support"))]
fn daemon_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(crate::daemon::flush::HeldSetAside {
            session: "brisk-copper-moth".to_string(),
            count: 2,
            why: crate::daemon::flush::Why::Said("the daemon refused it".to_string()),
        }),
        Box::new(crate::daemon::flush::HeldSetAside {
            session: "brisk-copper-moth".to_string(),
            count: 2,
            why: crate::daemon::flush::Why::Refused(
                daemon_api_contract::ApiRejection::ClientRevisionUnliftable {
                    package: "ctxloom.sessions.v1".to_string(),
                    floor: 2,
                    accepts: "ctxloom=1-1,ctxloom.sessions=2-2".to_string(),
                },
            ),
        }),
        Box::new(crate::daemon::flush::Said::Queued(
            crate::daemon::flush::HeldQueued {
                session: "brisk-copper-moth".to_string(),
                remaining: 2,
            },
        )),
        Box::new(crate::daemon::flush::Said::Draining(
            crate::daemon::flush::HeldDraining {
                session: "brisk-copper-moth".to_string(),
                delivered: 1,
                remaining: 2,
            },
        )),
        Box::new(crate::daemon::flush::Said::Clear(
            crate::daemon::flush::HeldClear {
                session: "brisk-copper-moth".to_string(),
                delivered: 2,
                duplicate: 1,
                set_aside: 0,
            },
        )),
        Box::new(crate::daemon::Waiting {
            phase: crate::daemon::Phase::Warming,
        }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
