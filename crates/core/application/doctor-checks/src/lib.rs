//! `ctxloom doctor` (S12): the deterministic setup checks, one row each,
//! every row named for what it checks, in kebab-case, the name the
//! "ctxloom-doctor" skill shares. A name is never reused for another check. Of the Go doctor's 26 checks these are ported
//! (some reshaped); the rest are left to their slices:
//!
//! | check | what it checks |
//! |---|---|
//! | `project-config` | the `.ctxloom` marker and the config's validity |
//! | `git-identity` | `git` on the PATH and a git identity |
//! | `agents-resolve` | every configured agent names an engine |
//! | `credentials` | the credential each configured engine needs is exported (presence only, never the value); a missing one is a `fail` when nothing can run on it, a `warn` naming what a child needs when the primary can still sign in |
//! | `version` | the binary's version |
//! | `hooks-registered` | ctxloom's hooks registered with the engine (the trust store half is dead since ADR 0037) |
//! | `gitignore` | no blanket `.ctxloom` ignore rule |
//! | `stale-hooks` | no hook entry runs a `ctxloom hook` subcommand this ctxloom lacks |
//! | `not-carried` | every agent's engine carries the hooks its profiles configure; one it cannot is a `warn` naming the agent, the engine and each (the capability-loss report `agent show` gives too) |
//! | `stale-distilled` | every distilled form matches its source (T30, S51); a stale one is a `warn` naming each (asked only where the library's listing is wired) |
//! | `foreign-worktrees` | the project's worktrees ctxloom did not create (j001300), each with its merge and dirty state and the commands that remove it; ctxloom removes none (asked only where a worktrees port is wired) |
//! | `held-facts` | the capture facts this home's holds keep that no daemon has recorded (s4-Q14): `info` while a daemon of their version takes them, `warn` for a hold held over an hour, of a newer ctxloom, with gaps, set-aside parts, an unreadable format or a bad tail (asked only where the holds are wired) |
//! | `dead-letters` | the dead letters the kernel kept (a projector's or policy's step it gave up on): `warn` naming each component, session and reason (asked only where the daemon wires its store) |
//! | `container` | whether containerized agents can launch here: `ok`, or `info` with the container check's diagnostic (the machine's, not the project's, so never a warning); the probe takes seconds, so the whole report says it was not made and `--check container` makes it |
//! | `engine-version` | whether the engine's binary is the version ctxloom's plugins are written against: `warn` with the launch's code on a mismatch or an unreadable version (asked only where the engine is wired to say) |
//! | `engine-wiring` | what ctxloom has wired into each engine's own files (settings, hooks at rest or at launch, MCP), and a `warn` for a delivered kind its file no longer shows |
//! | `engine-ingestion` | the stated limit: whether the engine reads what ctxloom wrote |
//!
//! Left out here: the run-end and
//! runner/MCP-state checks (S6), and the
//! lockstep check against the installed taskloom (unruled: D15/D3b).
//!
//! A row is `ok`, `warn`, `fail` or `info`. A warning is advisory; a `fail`
//! guarantees `ctxloom run` refuses, and makes doctor exit 48.

mod checks;
mod dead_letters;
mod doctor;
mod held;
mod hooks;

pub use checks::{
    broker, container, container_unprobed, engine_version, engine_wiring, BrokerFindings, Check,
    ContainerFacts, EngineVersionFindings, EngineWiring, Sibling, Status, NAMES,
};
/// The ports' types the doctor's services speak, so a driving adapter's tests
/// fake them without linking the ports.
pub use ctxloom_ports::{
    ConfigFiles, Executables, Failure, ForeignListing, ForeignWorktree, ForeignWorktrees,
    GitIdentity, LayerText, Put, Scope, Source, UserFiles,
};
pub use dead_letters::{dead_letters, DeadLetterFinding, CHECK as DEAD_LETTERS_CHECK};
pub use doctor::{CompanionsAsked, DeadLettersAsked, Doctor, Report};
pub use held::{CHECK as HELD_FACTS_CHECK, STALE_AFTER_SECONDS};

#[cfg(test)]
#[path = "checks.test.rs"]
mod checks_tests;

#[cfg(test)]
#[path = "hooks.test.rs"]
mod hooks_tests;

#[cfg(test)]
#[path = "dead_letters.test.rs"]
mod dead_letters_tests;

#[cfg(test)]
#[path = "held.test.rs"]
mod held_tests;

#[cfg(test)]
#[path = "doctor.test.rs"]
mod doctor_tests;
