//! What a project would run, shown to the person before they agree to it, and whether they have agreed to it as it is now.
//!
//! The yes is kept in ctxloom-next's own settings (`trust.projects`: the project's path and the digest of what was shown). A project
//! counts as trusted only when its path is there **and** what it would run now has the digest it had then; one that changed since is
//! untrusted again until the next yes. [inferred] The design says the agreement lasts "whatever those settings say later" and wants
//! the difference shown "later"; the owner's brief for this step asks for the safe side, and that is built.
//!
//! The path that is compared is the project's `.ctxloom` directory as the system resolves it (links followed). So a link to the project
//! is the project; a moved folder, a copy and another worktree of the same repository are other paths, and are not trusted (they ask
//! again). That is the safe side.

use std::path::Path;

use sha2::{Digest, Sha256};
use surface_ports::{Hook, McpServer, CTXLOOM_SERVER};
use worker_config::TrustedProject;
use worker_ports::Refusal;

use crate::library::{flags, Libraries};
use client_args::RunRequest;

/// What a project would run, as lines, and the digest of those lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The project's `.ctxloom` directory, resolved.
    pub app: String,
    /// What is shown, one thing to a line. Text of the project: shown to a person only through `worker_cli::plain`.
    pub lines: Vec<String>,
    pub digest: String,
}

/// The digest of the lines: SHA-256 over each line and a newline, in hex.
pub fn digest_of(lines: &[String]) -> String {
    let mut hash = Sha256::new();
    for line in lines {
        hash.update(line.as_bytes());
        hash.update(b"\n");
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn server_line(server: &McpServer) -> String {
    let what = match server.url.is_empty() {
        true => std::iter::once(server.command.as_str())
            .chain(server.args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" "),
        false => server.url.clone(),
    };
    format!("  server {}: {what}", server.name)
}

fn hook_line(event: &str, hook: &Hook) -> String {
    let what = match hook.command.is_empty() {
        true => format!("prompt {}", hook.prompt),
        false => std::iter::once(hook.command.as_str())
            .chain(hook.args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" "),
    };
    format!("  hook {event}: {what}")
}

/// The servers, hooks, commands and skills that a role brings besides ctxloom's own callbacks, as lines.
pub fn brought(inputs: &surface_ports::Inputs) -> Vec<String> {
    let mut lines: Vec<String> = inputs
        .mcp
        .iter()
        .filter(|server| server.name != CTXLOOM_SERVER)
        .map(server_line)
        .collect();
    for (event, hooks) in &inputs.hooks {
        lines.extend(
            hooks
                .iter()
                .filter(|hook| !hook.is_callback())
                .map(|hook| hook_line(event, hook)),
        );
    }
    // A slash command or a skill is text for the agent, not a program of its own: named, not shown whole. [inferred]
    lines.extend(
        inputs
            .commands
            .iter()
            .map(|command| format!("  command /{}", command.name)),
    );
    lines.extend(
        inputs
            .skills
            .iter()
            .map(|skill| format!("  skill {}", skill.name)),
    );
    lines
}

impl Libraries {
    /// What the project of `folder` would run: for each role of its `agents:`, the permissions the project itself sets, and the
    /// servers, hooks, commands and skills it brings; then the settings that only a trusted project may make. `None` where `folder`
    /// is in no project. `home` is the directory of today's program, as for [`Libraries::admit`].
    pub fn shown(&self, folder: &Path, home: &Path) -> Result<Option<Shown>, Refusal> {
        let Some((library, app)) = self.open(folder, home) else {
            return Ok(None);
        };
        let app_path = self
            .fs()
            .canonicalize(&app)
            .unwrap_or_else(|_| app.clone())
            .display()
            .to_string();
        let mut lines = vec![format!("project {app_path}")];
        for row in self.rows(folder, home)? {
            lines.push(format!(
                "role {} (engine {}, runtime {})",
                row.name,
                row.engine,
                if row.runtime.is_empty() {
                    "host"
                } else {
                    &row.runtime
                }
            ));
            let request = RunRequest {
                agent: row.name.clone(),
                ..RunRequest::default()
            };
            match library.dry_run(&flags(), &request).result {
                Err(e) => lines.push(format!("  cannot be read: {}", library.say(&e))),
                Ok(previewed) => {
                    if let Some(fatal) = previewed.fatal.first() {
                        lines.push(format!("  cannot be started: {}", fatal.text));
                    }
                    let plan = previewed.plan;
                    if let (Some(permissions), false) =
                        (&plan.permissions, persons_own(&plan, home))
                    {
                        lines.push(format!("  permissions the project sets: {permissions}"));
                    }
                    lines.extend(brought(&plan.surfaces));
                }
            }
        }
        match library.trust_settings() {
            Err(e) => lines.push(format!(
                "settings held back: cannot be read: {}",
                library.say(&e)
            )),
            Ok(held) => lines.extend(
                held.iter()
                    .map(|h| format!("held back until you trust it: {} = {}", h.path, h.value)),
            ),
        }
        let digest = digest_of(&lines);
        Ok(Some(Shown {
            app: app_path,
            lines,
            digest,
        }))
    }

    /// Whether the person agreed to the project of `folder` as it is now: its path is among `trusted` and what it would run has the
    /// digest it had when they said yes. A project that cannot be read is not trusted.
    pub fn trusts(&self, folder: &Path, home: &Path, trusted: &[TrustedProject]) -> bool {
        let Some((_, app)) = self.open(folder, home) else {
            return false;
        };
        let app = self.fs().canonicalize(&app).unwrap_or(app);
        let Some(entry) = trusted.iter().find(|t| Path::new(&t.path) == app.as_path()) else {
            return false;
        };
        matches!(self.shown(folder, home), Ok(Some(shown)) if shown.digest == entry.digest)
    }
}

/// `source`, a layer's file as a plan names it (its path, with what the paths of the layers have in common cut off from the front), is
/// the end of `file`'s path. An empty source is none.
fn ends_with(file: &Path, source: &str) -> bool {
    !source.is_empty() && file.ends_with(source)
}

/// Whether the role's permissions are the person's own words: said in their own library (the home layer's file, by its path, or the
/// layer of the process' environment or flags), or nobody's (the defaults). Anything else is the project's, or unknown, and counts
/// only once the project is trusted: the safe side. A layer is named by its file's path in a plan.
pub fn persons_own(plan: &library_application::DryRun, home: &Path) -> bool {
    use library::config::evaluated::{LAYER_DEFAULT, LAYER_ENV, LAYER_FLAGS, LAYER_HOME};
    let library = config_files::home_library(home).join("config.yaml");
    let old = home.join("config.yaml");
    plan.settings.as_ref().is_none_or(|s| {
        let source = s.permissions.source.as_str();
        [LAYER_DEFAULT, LAYER_ENV, LAYER_FLAGS, LAYER_HOME].contains(&source)
            || ends_with(&library, source)
            || ends_with(&old, source)
    })
}

#[cfg(test)]
#[path = "trust.test.rs"]
mod tests;
