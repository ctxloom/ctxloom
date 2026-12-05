//! Which editor to run (Go's `GetEditorCommand` and `EditorFromEnv`): the
//! config's `editor.command` with `editor.args` after it, else `$VISUAL`, else
//! `$EDITOR`, else the platform default (nano; notepad on Windows). A value with several words is split as a shell
//! splits it (`shell-words`: quotes group a path with a space in it); quoting
//! that does not close is a refusal.

use angzarr_yaml::Value;
use ctxloom_ports::EditorCommand;

use crate::config::Config;
use crate::write::error::WriteError;

/// `value` split into a program and the arguments that follow
/// it; none for a blank value.
fn words(value: &str) -> Result<Option<(String, Vec<String>)>, WriteError> {
    let mut parts = shell_words::split(value)
        .map_err(|_| WriteError::EditorUnparsable {
            command: value.to_string(),
        })?
        .into_iter();
    let Some(program) = parts.next() else {
        return Ok(None);
    };
    Ok(Some((program, parts.collect())))
}

/// The editor of a platform that names none: Windows ships notepad and no
/// nano; everywhere else nano is the one an unconfigured user can leave.
fn default_program(os: &str) -> &'static str {
    if os == "windows" {
        "notepad"
    } else {
        "nano"
    }
}

fn from_env(environ: &[(String, String)]) -> Result<EditorCommand, WriteError> {
    for name in ["VISUAL", "EDITOR"] {
        let value = environ
            .iter()
            .find(|(n, _)| n == name)
            .map_or("", |(_, v)| v.as_str());
        if let Some((program, args)) = words(value)? {
            return Ok(EditorCommand { program, args });
        }
    }
    Ok(EditorCommand {
        program: default_program(std::env::consts::OS).to_string(),
        args: Vec::new(),
    })
}

/// The editor for a command that has the configuration.
pub(crate) fn editor_command(
    config: &Config,
    environ: &[(String, String)],
) -> Result<EditorCommand, WriteError> {
    if let Some((program, mut args)) = words(&config.text("editor.command"))? {
        if let Some(Value::Seq(more)) = config.value.get("editor").and_then(|e| e.get("args")) {
            args.extend(
                more.iter()
                    .filter_map(|a| a.as_str().map(ToString::to_string)),
            );
        }
        return Ok(EditorCommand { program, args });
    }
    from_env(environ)
}

/// The editor of the environment alone, for `config edit`, which has to work
/// on a config that does not load.
pub(crate) fn editor_from_env(environ: &[(String, String)]) -> Result<EditorCommand, WriteError> {
    from_env(environ)
}

#[cfg(test)]
#[path = "editor.test.rs"]
mod tests;
