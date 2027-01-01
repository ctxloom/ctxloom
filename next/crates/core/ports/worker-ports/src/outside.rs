//! What the daemon asks of the outside world, as traits that its composition fills: starting a runner, the settings and roles,
//! the places where things lie. The rest of the outside (the runner's lock, the worktrees, ending a process, the clock) are
//! the ports that already exist.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::{Clock, Moments, Refusal, Role, Setting, WorkerName};
use tree_ports::WorkerTrees;

/// The times of the settings, and the flag that lets a role with its prompts off run on the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Times {
    /// The first wait before a new start, and the longest: the setting has the second; the first is ctxloom's own.
    pub first_wait: Duration,
    pub longest_wait: Duration,
    pub give_up_after: Duration,
    /// What a runner has to react to a stop.
    pub stop_wait: Duration,
    /// How long an ask of an agent waits for an answer before its run declines it.
    pub ask_wait: Duration,
    /// How long the runners of the runs that live have, after a start of the daemon, to connect before the time of a start counts.
    pub runner_wait: Duration,
    pub allow_prompts_off_on_host: bool,
}

/// A role that may be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Admitted {
    pub role: Role,
    /// The text of the role's guidance files, in order.
    pub guidance: String,
    /// The program's own prompts are off, and the setting allowed that on the host.
    pub prompts_off: bool,
    /// The names in the blocks of the fragments given, in order; none where the guidance does not come from a library.
    pub fragments: Vec<String>,
    /// The blocks of the fragments given, in order: the start carries one piece for each. None where the guidance does not come from a
    /// library.
    pub blocks: Vec<loadout::Block>,
    /// Everything the role's profiles reach, each with its state and why (every kind of item); none where the guidance does not come from
    /// a library.
    pub items: Vec<loadout::Item>,
    /// Where the home layer of the library was read from, as the runner is to read it too; empty where the guidance does not come from
    /// a library.
    pub library_home: String,
    /// Whether the person had agreed to the project when the role was admitted: servers and hooks of a project that is not trusted are
    /// held back, and its agent's program is started without the project's own settings. Decided by the daemon at every start, and
    /// false where the guidance does not come from a library.
    pub trusted: bool,
    /// What the person is told at the start, one thing to a line: what the role brings that is not given, what does not count while
    /// the project is not trusted. Empty where there is nothing to say.
    pub notes: Vec<String>,
    /// The tools that the role's profiles deny the agent, each once, in the order the profiles name them: a guard, which a start never
    /// loses silently. Empty where the guidance does not come from a library.
    pub denied: Vec<String>,
    /// What the role gives of commands, skills and hooks, whole: the content that each id was made of. Only what is given; empty where the
    /// guidance does not come from a library.
    pub whole: Vec<Whole>,
}

/// What the role gives of one command, skill or hook, whole: its kind, its name, its content id and exactly the content that the id was
/// made of. A command and a hook are `text` (a JSON object of the fields that the program needs, those that the id covers among them); a
/// skill is its `files`.
#[derive(Clone, PartialEq, Eq)]
pub struct Whole {
    pub kind: loadout::Kind,
    pub name: String,
    pub id: String,
    pub text: String,
    pub files: Vec<WholeFile>,
}

/// One file of a skill.
#[derive(Clone, PartialEq, Eq)]
pub struct WholeFile {
    pub path: String,
    pub bytes: Vec<u8>,
    pub executable: bool,
}

/// A hook's command can hold a secret: what is said of one names it and shows nothing of its content.
impl std::fmt::Debug for Whole {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Whole")
            .field("kind", &self.kind)
            .field("name", &self.name)
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// The settings and the roles, as the files of the data directory say them. A fault in a file is a typed refusal that names it.
pub trait Config: Send + Sync {
    fn times(&self) -> Result<Times, Refusal>;
    /// Whether these settings (the permission document the program will run with) leave its prompts off. The one reading of that text,
    /// the program's own: what a start is judged by is what the program is given, never a flag carried beside the settings.
    fn prompts_off(&self, settings: Option<&str>) -> bool;
    /// The settings in force, each with where it comes from.
    fn listing(&self) -> Result<Vec<Setting>, Refusal>;
    /// What a close does with the files that version control ignores: which folders are build output, and how much is kept.
    fn ignored_rule(&self) -> tree_ports::IgnoredRule {
        tree_ports::IgnoredRule::default()
    }
    /// The role, if it may be opened here: refused when it is not there, when its file is wrong, when it says container and when its
    /// prompts are off and the setting does not allow it.
    /// `folder` is the folder whose library the role is looked for in (the one the person's command ran in; a child's: its
    /// orchestrator's), and the person's own library.
    fn admit(&self, role: &str, folder: &std::path::Path) -> Result<Admitted, Refusal>;
    /// As [`Config::admit`], for a worker that may go on without what its profiles cannot give: a new worker whose person said
    /// `--degraded`, and one that is resumed or started again (it began with a whole profile; a profile broken since must not stop it). What
    /// is left out is said in the notes. The same as `admit` where the guidance does not come from a library.
    fn admit_degraded(
        &self,
        role: &str,
        folder: &std::path::Path,
        degraded: bool,
    ) -> Result<Admitted, Refusal> {
        let _ = degraded;
        self.admit(role, folder)
    }
    /// As [`Config::admit_degraded`], for an agent that will work in `working`, which is not always the folder the library is read from (a
    /// child works in a worktree of its own): what its program reads there counts. The same as `admit_degraded` where the guidance does
    /// not come from a library.
    fn admit_working(
        &self,
        role: &str,
        folder: &std::path::Path,
        working: &std::path::Path,
        degraded: bool,
    ) -> Result<Admitted, Refusal> {
        let _ = working;
        self.admit_degraded(role, folder, degraded)
    }
    /// The model that makes titles, as the program names it; empty: none is made and no call is paid for. Read from the listing, so
    /// that a composition lists it and nothing more.
    fn title_model(&self) -> String {
        self.listing()
            .ok()
            .and_then(|all| {
                all.into_iter().find_map(|s| match s.value {
                    crate::SettingValue::Text(model) if s.name == TITLE_MODEL => Some(model),
                    _ => None,
                })
            })
            .unwrap_or_default()
    }
}

/// The name of the setting that holds the model that makes titles.
pub const TITLE_MODEL: &str = "title.model";

/// Where things lie on this machine.
pub trait Layout: Send + Sync {
    /// The folder under which the worktrees of the workers are made.
    fn trees_dir(&self) -> PathBuf;
    /// The home of the program's files for a worker, where a leftover agent is looked for.
    fn worker_home(&self, worker: &WorkerName) -> PathBuf;
    /// The names of the folders that are in the trees directory, whose workers a start looks at again.
    fn tree_folders(&self) -> Vec<String>;
}

/// Where the name of a new worker comes from.
pub trait WorkerNames: Send + Sync {
    /// A name for the worker that `input` (the call and its attempt) opens, which `taken` does not say is in use. `None` leaves it to
    /// the daemon's own: a harp name made from `input`. A test home gives the names its scenario names.
    fn make(&self, input: &[u8], taken: &dyn Fn(&str) -> bool) -> Option<String>;
}

/// The daemon's own names: harp names made from the call.
pub struct OwnNames;

impl WorkerNames for OwnNames {
    fn make(&self, _: &[u8], _: &dyn Fn(&str) -> bool) -> Option<String> {
        None
    }
}

/// What the daemon's composition reads of the outside: the clock, the settings and roles, the places, the worktrees, the names.
#[derive(Clone)]
pub struct Outside {
    pub clock: Arc<dyn Clock>,
    pub moments: Arc<dyn Moments>,
    pub trees: Arc<dyn WorkerTrees + Send + Sync>,
    pub config: Arc<dyn Config>,
    pub layout: Arc<dyn Layout>,
    pub names: Arc<dyn WorkerNames>,
}
