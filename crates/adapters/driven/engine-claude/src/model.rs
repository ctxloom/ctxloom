//! The question to the model that ctxloom asks for itself (a title), as Claude's program answers it: started once in an empty
//! temporary folder under a temporary home, with the arguments of [`question_args`] (no tools, no servers, no prompts,
//! no hooks, no guidance, nothing kept on disk), the login handed on by name from the daemon's environment as a child's is, and the
//! request on standard input. A time limit ends it. No login, no argument and no log line holds a secret.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use engine_ports::{Model, ModelFailure};
use file_system::Fs;
use process_env::EnvSnapshot;
use run_within::{run_within, Spec, Within};
use serde_json::Value;

use crate::{question_args, CHILD_CREDENTIAL_ENV};

/// How long a question has before it is ended. [inferred]
pub(crate) const LIMIT: Duration = Duration::from_secs(90);

/// The longest answer that is read: a title is a line.
const ANSWER_LIMIT: usize = 64 * 1024;

/// The longest reason that is kept of a failure.
const WHY_LIMIT: usize = 200;

/// Claude, asked once.
pub struct ClaudeModel {
    fs: Arc<dyn Fs>,
    env: EnvSnapshot,
    program: String,
    limit: Duration,
    made: AtomicU64,
}

impl ClaudeModel {
    pub fn new(fs: Arc<dyn Fs>, env: EnvSnapshot) -> ClaudeModel {
        ClaudeModel {
            fs,
            env,
            program: "claude".to_owned(),
            limit: LIMIT,
            made: AtomicU64::new(0),
        }
    }

    /// Another program than `claude` on the path, and another time limit: for a test that names its stand-in.
    #[cfg(test)]
    pub fn with(mut self, program: &str, limit: Duration) -> ClaudeModel {
        self.program = program.to_owned();
        self.limit = limit;
        self
    }

    /// The names the login is handed on by, and the values that this environment has for them.
    fn login(&self) -> Vec<(&'static str, String)> {
        CHILD_CREDENTIAL_ENV
            .iter()
            .filter_map(|name| {
                self.env
                    .non_empty(name)
                    .and_then(|v| v.to_str())
                    .map(|v| (*name, v.to_owned()))
            })
            .collect()
    }

    /// A folder of its own under the temporary one: its name is no secret and no request.
    fn folder(&self) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let n = self.made.fetch_add(1, Ordering::Relaxed);
        self.env.temp_dir().join(format!(
            "ctxloom-question-{}-{nanos}-{n}",
            std::process::id()
        ))
    }
}

impl Model for ClaudeModel {
    fn ask(&self, model: &str, request: &str) -> Result<String, ModelFailure> {
        let login = self.login();
        if login.is_empty() {
            return Err(ModelFailure::NoLogin);
        }
        let folder = self.folder();
        let work = folder.join("work");
        let home = folder.join("home");
        for dir in [&work, &home] {
            self.fs
                .create_dir_all(dir, os::Mode::DIR)
                .map_err(|e| failed(format!("a folder for the question could not be made: {e}")))?;
        }
        let answered = run(self, model, request, &work, &home, &login);
        let _ = self.fs.remove_dir_all(&folder);
        answered
    }
}

fn failed(why: String) -> ModelFailure {
    ModelFailure::Failed {
        why: why
            .chars()
            .filter(|c| !c.is_control())
            .take(WHY_LIMIT)
            .collect(),
    }
}

fn run(
    me: &ClaudeModel,
    model: &str,
    request: &str,
    work: &std::path::Path,
    home: &std::path::Path,
    login: &[(&'static str, String)],
) -> Result<String, ModelFailure> {
    let mut variables: Vec<(OsString, OsString)> = vec![
        ("HOME".into(), home.into()),
        (
            "CLAUDE_CONFIG_DIR".into(),
            home.join(".claude").into_os_string(),
        ),
        ("DISABLE_AUTOUPDATER".into(), "1".into()),
    ];
    if let Some(path) = me.env.var("PATH") {
        variables.push(("PATH".into(), path.to_owned()));
    }
    variables.extend(
        login
            .iter()
            .map(|(name, value)| (OsString::from(*name), OsString::from(value))),
    );
    // The program runs in a group of its own, under the limit, with the request on its input and only this environment; what is past the
    // limit ends it with all it started. `[inferred]` What is gone from before: on Linux the question died with a killed daemon; now it
    // ends with its own answer, by the limit, or by the broken pipe.
    let spec = Spec::new(&me.program)
        .args(question_args(model))
        .envs(variables)
        .current_dir(work)
        .stdin(request.as_bytes().to_vec());
    let outcome = run_within(&spec, &Within::new(me.limit).max_bytes(ANSWER_LIMIT))
        .map_err(|e| failed(format!("the program could not be started: {e}")))?;
    match outcome.timed_out {
        true => Err(failed("the program did not answer in time".to_owned())),
        false => answer_of(&String::from_utf8_lossy(&outcome.stdout)),
    }
}

/// What the program's stream of JSON lines says: its answer, or why there is none. A refused limit counts when it is said, with the
/// time it names; a result that is an error is a limit, a login that was refused, or a failure.
pub(crate) fn answer_of(stream: &str) -> Result<String, ModelFailure> {
    let mut lifts = None;
    let mut limited = false;
    for line in stream.lines() {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match event.get("type").and_then(Value::as_str) {
            Some("rate_limit_event") => {
                let info = event.get("rate_limit_info");
                if info.and_then(|i| i.get("status")).and_then(Value::as_str) == Some("rejected") {
                    limited = true;
                    lifts = info
                        .and_then(|i| i.get("resetsAt"))
                        .and_then(Value::as_u64)
                        .map(Duration::from_secs);
                }
            }
            Some("result") => {
                let error = event.get("is_error").and_then(Value::as_bool) == Some(true);
                let status = event.get("api_error_status").and_then(Value::as_u64);
                if limited || status == Some(429) {
                    return Err(ModelFailure::UsageLimit { lifts_at: lifts });
                }
                if matches!(status, Some(401 | 403)) {
                    return Err(ModelFailure::NoLogin);
                }
                if error {
                    return Err(failed(
                        "the program ended its turn with an error".to_owned(),
                    ));
                }
                return match event.get("result").and_then(Value::as_str) {
                    Some(text) if !text.trim().is_empty() => Ok(text.to_owned()),
                    _ => Err(failed("the program answered nothing".to_owned())),
                };
            }
            _ => {}
        }
    }
    match limited {
        true => Err(ModelFailure::UsageLimit { lifts_at: lifts }),
        false => Err(failed("the program said no result".to_owned())),
    }
}

#[cfg(test)]
#[path = "model.test.rs"]
mod tests;
