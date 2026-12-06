//! The `Tasks` port over the taskloom command line (S8): ctxloom keeps no
//! tasks or plans, and taskloom stays a separate program, so the Deferred
//! tasks are read by running
//! `taskloom tasks list --status Deferred --format json --project <id>` and
//! parsing what it prints. The program is `TASKLOOM_BIN` from the injected
//! environment, else `taskloom` on that environment's `PATH`; the run is
//! bounded in time and the program given exactly that environment.
//!
//! taskloom's list is an array of task objects (`harp_id`, `title` (`text` before it was renamed), `status`,
//! `checked`, `text_hash`, `trigger`, `origin_session`, `tags`, `created_at`,
//! `derived_priority`, and `deferred_since` where this taskloom emits it);
//! only the fields a `DeferredTask` holds are read, the rest ignored. A
//! failing taskloom prints `{code, args, message}` on standard error.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use coded_diagnostic::Report;
use process_env::EnvSnapshot;
use run_within::{run_within, RunError, Spec, Within};
use serde::Deserialize;
use tasks_ports::{DeferredTask, Tasks, TasksError};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

/// The variable naming the taskloom program.
pub const BIN_VAR: &str = "TASKLOOM_BIN";

/// How long one taskloom run may take.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long, once a run is over, its output is waited for: a helper taskloom
/// started that outlives it can hold the pipes open.
pub const DEFAULT_DRAIN_GRACE: Duration = Duration::from_secs(2);

/// Asks taskloom, for one project.
#[derive(Clone, Debug)]
pub struct TaskloomCli {
    program: OsString,
    project: String,
    timeout: Duration,
    drain_grace: Duration,
    env: Arc<EnvSnapshot>,
}

impl TaskloomCli {
    /// A client for `project` (taskloom's `--project`), running the program
    /// `env` names (`TASKLOOM_BIN`, else `taskloom`), with `env` as its
    /// environment.
    pub fn new(env: Arc<EnvSnapshot>, project: impl Into<String>) -> TaskloomCli {
        let program = env
            .non_empty(BIN_VAR)
            .map_or_else(|| OsString::from("taskloom"), OsString::from);
        TaskloomCli {
            program,
            project: project.into(),
            timeout: DEFAULT_TIMEOUT,
            drain_grace: DEFAULT_DRAIN_GRACE,
            env,
        }
    }

    /// The same client with `timeout` as the limit on a run.
    pub fn with_timeout(mut self, timeout: Duration) -> TaskloomCli {
        self.timeout = timeout;
        self
    }

    /// The same client waiting `grace` for a finished run's output.
    pub fn with_drain_grace(mut self, grace: Duration) -> TaskloomCli {
        self.drain_grace = grace;
        self
    }

    fn name(&self) -> String {
        self.program.to_string_lossy().into_owned()
    }
}

impl TaskloomCli {
    /// Takes out of taskloom's registry every binding of the directory
    /// `root` that names a project other than `keep`, by running
    /// `taskloom manage doctor unbind <keep> --yes --format json` in `root`
    /// and reading the plan it prints under the envelope's `value`: whether
    /// any binding was taken out.
    pub fn unbind(&self, root: &Path, keep: &str) -> Result<bool, TasksError> {
        let stdout = self.run(
            &[
                "manage", "doctor", "unbind", keep, "--yes", "--format", "json",
            ],
            Some(root),
        )?;
        parse_plan(&stdout).map_err(|why| TasksError::Unparsable {
            program: self.name(),
            why,
        })
    }

    /// Runs taskloom with `args` (in `dir`, where given), bounded in time:
    /// its standard output where it succeeded.
    fn run(&self, args: &[&str], dir: Option<&Path>) -> Result<Vec<u8>, TasksError> {
        let program = self.name();
        let mut spec = Spec::new(&self.program).args(args).envs(self.env.vars());
        if let Some(dir) = dir {
            spec = spec.current_dir(dir);
        }
        let within = Within::new(self.timeout).drain_grace(self.drain_grace);
        let output = match run_within(&spec, &within) {
            Ok(output) => output,
            Err(RunError::NotFound { .. }) => return Err(TasksError::NotFound { program }),
            Err(other) => {
                return Err(TasksError::Unrunnable {
                    program,
                    why: other.io().to_string(),
                })
            }
        };
        let Some(status) = output.status else {
            return Err(TasksError::TimedOut {
                program,
                timeout: duration_text::format_exact(self.timeout),
            });
        };
        if status.success() {
            return Ok(output.stdout);
        }
        let exit = status.to_string();
        Err(match failure_of(&output.stdout) {
            Some(cause) => TasksError::Refused {
                program,
                exit,
                cause,
            },
            None => TasksError::Failed {
                program,
                exit,
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            },
        })
    }
}

impl Tasks for TaskloomCli {
    fn deferred(&self) -> Result<Vec<DeferredTask>, TasksError> {
        let stdout = self.run(
            &[
                "tasks",
                "list",
                "--status",
                "Deferred",
                "--format",
                "json",
                "--project",
                &self.project,
            ],
            None,
        )?;
        parse(&stdout).map_err(|why| TasksError::Unparsable {
            program: self.name(),
            why,
        })
    }
}

/// The plan `taskloom manage doctor unbind` prints, under the envelope's
/// `value`; only whether it has changes is read.
fn parse_plan(stdout: &[u8]) -> Result<bool, String> {
    #[derive(Deserialize)]
    struct Plan {
        changes: Vec<serde::de::IgnoredAny>,
    }
    #[derive(Deserialize)]
    struct Envelope {
        value: Plan,
    }
    let Envelope { value } = serde_json::from_slice(stdout).map_err(|e| e.to_string())?;
    Ok(!value.changes.is_empty())
}

/// One task as taskloom prints it; fields not held here are not read.
#[derive(Deserialize)]
struct TaskJson {
    harp_id: String,
    /// The task's headline: `title` from a taskloom that has one, else the
    /// older `text`.
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    trigger: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    deferred_since: Option<String>,
}

/// What taskloom prints under `--format json`: one document, the list under
/// its `value`.
#[derive(Deserialize)]
struct Document {
    value: Vec<TaskJson>,
}

fn parse(stdout: &[u8]) -> Result<Vec<DeferredTask>, String> {
    let Document { value: tasks } = serde_json::from_slice(stdout).map_err(|e| e.to_string())?;
    tasks
        .into_iter()
        .map(|task| {
            let deferred_since = task
                .deferred_since
                .as_deref()
                .map(|at| {
                    since_epoch(at)
                        .map_err(|e| format!("{}: deferred_since {at:?}: {e}", task.harp_id))
                })
                .transpose()?;
            let text = task
                .title
                .or(task.text)
                .ok_or_else(|| format!("{}: neither title nor text", task.harp_id))?;
            Ok(DeferredTask {
                harp_id: task.harp_id,
                text,
                trigger: task.trigger.unwrap_or_default(),
                tags: task.tags,
                deferred_since,
            })
        })
        .collect()
}

/// An RFC 3339 time as the time since the Unix epoch.
fn since_epoch(at: &str) -> Result<Duration, String> {
    let at = OffsetDateTime::parse(at, &Rfc3339).map_err(|e| e.to_string())?;
    Duration::try_from(at - OffsetDateTime::UNIX_EPOCH)
        .map_err(|_| "before the Unix epoch".to_string())
}

/// taskloom's failure, the `error` of the one document it printed on
/// standard output, as a diagnostic: its code and args (a value that is not
/// text as its JSON) and its own message.
fn failure_of(stdout: &[u8]) -> Option<Report> {
    #[derive(Deserialize)]
    struct Ext {
        // Sorted by name, whatever serde_json's map keeps (its
        // `preserve_order`, which agent-client-protocol turns on, would keep
        // the document's own order).
        #[serde(default)]
        args: std::collections::BTreeMap<String, serde_json::Value>,
    }
    #[derive(Deserialize)]
    struct Line {
        code: String,
        #[serde(default)]
        message: String,
        ext: Ext,
    }
    #[derive(Deserialize)]
    struct Failed {
        error: Option<Line>,
    }
    let line = serde_json::from_slice::<Failed>(stdout).ok()?.error?;
    let mut report = Report::new(line.code);
    for (name, value) in line.ext.args {
        let text = match value {
            serde_json::Value::String(text) => text,
            other => other.to_string(),
        };
        report = report.arg(name, text);
    }
    Some(report.arg("message", line.message))
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;

#[cfg(test)]
#[path = "real.test.rs"]
mod real_tests;
