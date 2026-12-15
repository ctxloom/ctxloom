//! The `project trust` and `project list` verbs (step 8 U1, ruling 142): the
//! user's verdict on this project's own settings, previewed first.
//!
//! ```text
//! ctxloom project trust [--yes]           (preview, then trust what was shown)
//! ctxloom project trust --undo [--yes]
//! ctxloom project list
//! ```
//!
//! Each is a client of the user's daemon ([`daemon_api_client::TrustWrites`]). The
//! preview is `GetTrust`: what trusting the project would allow, and the
//! etag of it. At a terminal the human is asked, `[y/N]`, and her yes sends
//! the grant naming that etag; off one the preview is printed and nothing
//! changes (exit 0, 17 under `--detailed-exitcode` when the apply would
//! change something); `--yes` applies at once. The grant is refused
//! `trust-plan-stale` when what the preview showed changed before the yes.

use std::io::Write;

use clap::{Args, Command};
use ctxloom_presentation::Speaker;
use daemon_api_client::{TrustWrites, Trusted};
use daemon_proto::{v1, v2};

use crate::error::CliFault;
use crate::run::{answer, call_failure, fault, Done, Failure};
use crate::text::Text;

/// The verbs this adds to the `project` noun, which the program's wiring
/// assembles from every crate that has one: `list`, then `trust`.
pub fn project_verbs() -> Vec<Command> {
    vec![
        Command::new("list")
            .about("List the projects you trust now")
            .after_help("Examples:\n  ctxloom project list"),
        Trust::augment_args(Command::new("trust"))
            .about(
                "Trust this project's own settings that reach past it, once you have looked at them",
            )
            .after_help(
                "Examples:\n  ctxloom project trust\n  ctxloom project trust --yes\n  ctxloom project trust --undo --yes",
            ),
    ]
}

/// `project trust`: the project's trust previewed and given.
#[derive(Args, Debug, Default)]
pub struct Trust {
    /// Take the trust back: the project's own settings are held back again
    #[arg(long)]
    pub undo: bool,
    /// Apply what this invocation shows, without asking
    #[arg(short = 'y', long)]
    pub yes: bool,
}

/// The person at the terminal, when there is one: asked yes or no.
pub trait Asking {
    /// Whether a person is there to answer.
    fn is_terminal(&self) -> bool;
    /// Ask `question`, offered as `[y/N]`: only `y` or `yes` is a yes.
    fn confirm(&self, question: &str) -> bool;
}

/// Run `trust`'s command on the user's `writes`, the grant or revoke made by
/// `user` and, at a terminal, asked of `asking` first; its answer to `out`.
pub fn trust<W: TrustWrites>(
    command: &Trust,
    writes: &W,
    user: &str,
    asking: &dyn Asking,
    speaker: &Speaker<'_>,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<Done, Failure> {
    // Time and I/O: the daemon is called over the network.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            fault(CliFault::Runtime {
                ext_err_txt: e.to_string(),
            })
        })?;
    runtime.block_on(async {
        let shown = writes.get_trust().await.map_err(call_failure)?;
        // What the apply would change: a grant of what is not trusted, or a
        // revoke of what is.
        let would_change = shown.trusted == command.undo;
        if !command.yes {
            let asks = would_change && asking.is_terminal();
            // At a terminal the person is asked before anything else is said
            // under json: the one document is then the answer she made, or
            // the preview she declined.
            let held = speaker.structured() && asks;
            if !held {
                preview(command, &shown, speaker, (out, err))?;
            }
            let question = match command.undo {
                false => Text::TrustQuestion,
                true => Text::TrustUndoQuestion,
            }
            .said();
            if !(asks && asking.confirm(&question)) {
                if held {
                    preview(command, &shown, speaker, (out, err))?;
                }
                return Ok(Done {
                    would_change: would_change && !asking.is_terminal(),
                });
            }
        }
        let applied = match command.undo {
            false => writes.grant_trust(&shown.etag, user).await,
            true => writes.revoke_trust(user).await,
        }
        .map_err(call_failure)?;
        answer::<v2::GetTrustResponse>(speaker, out, &applied.trust, |out| {
            applied_text(&applied, out)
        })?;
        Ok(Done::default())
    })
}

/// What trusting would allow: the trust as the answer, and the note that it is
/// only a preview, with the command that applies it.
fn preview(
    command: &Trust,
    shown: &v1::Trust,
    speaker: &Speaker<'_>,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<(), Failure> {
    speaker.previewed(&apply_command(command), err);
    answer::<v2::GetTrustResponse>(speaker, out, shown, |out| {
        preview_text(shown, command.undo, out)
    })
}

/// The command that applies what `command` previewed.
fn apply_command(command: &Trust) -> String {
    match command.undo {
        false => "ctxloom project trust --yes".to_string(),
        true => "ctxloom project trust --undo --yes".to_string(),
    }
}

/// `project list` on the user's `writes`: the projects trusted now.
pub fn trusted<W: TrustWrites>(
    writes: &W,
    home: &str,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Done, Failure> {
    // Time and I/O: the daemon is called over the network.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            fault(CliFault::Runtime {
                ext_err_txt: e.to_string(),
            })
        })?;
    runtime.block_on(async {
        let listed = writes.list_trusts().await.map_err(call_failure)?;
        answer::<v2::ListTrustsResponse>(speaker, out, &listed, |out| {
            listed_text(&listed, home, out)
        })?;
        Ok(Done::default())
    })
}

/// The preview in text: the trust, and what trusting it allows.
fn preview_text(shown: &v1::Trust, undo: bool, out: &mut dyn Write) -> std::io::Result<()> {
    let name = shown.name.clone();
    let state = match shown.trusted {
        true => Text::Trusted { name },
        false => Text::NotTrusted { name },
    };
    writeln!(out, "{}", state.said())?;
    match shown.settings.is_empty() {
        true => writeln!(out, "{}", Text::TrustNothing.said())?,
        false => {
            writeln!(out, "{}", Text::TrustAllows.said())?;
            for setting in &shown.settings {
                writeln!(out, "  {}: {}", setting.path, setting.value)?;
            }
        }
    }
    match (undo, shown.trusted) {
        (false, false) => writeln!(out, "{}", Text::TrustApply.said()),
        (true, true) => writeln!(out, "{}", Text::TrustUndoApply.said()),
        _ => Ok(()),
    }
}

/// A grant or a revoke, said in text.
fn applied_text(applied: &Trusted, out: &mut dyn Write) -> std::io::Result<()> {
    let name = applied.trust.name.clone();
    let said = match (applied.trust.trusted, applied.applied) {
        (true, true) => Text::Trusted { name },
        (true, false) => Text::AlreadyTrusted { name },
        (false, true) => Text::NoLongerTrusted { name },
        (false, false) => Text::NotTrusted { name },
    };
    writeln!(out, "{}", said.said())
}

/// A trust's project as the list names it: its name and the end of its
/// root's path where the daemon names the root, else the trust's name.
fn labelled(trust: &v1::Trust, home: &str) -> String {
    let harp = trust
        .name
        .strip_prefix("projects/")
        .and_then(|rest| rest.strip_suffix("/trust"));
    match (harp, trust.root.is_empty()) {
        (Some(harp), false) => ctxloom_presentation::project_label(harp, &trust.root, home, None),
        _ => trust.name.clone(),
    }
}

/// `project list` in text: each project trusted, by whom and since when.
fn listed_text(
    listed: &v1::ListTrustsResponse,
    home: &str,
    out: &mut dyn Write,
) -> std::io::Result<()> {
    if listed.trusts.is_empty() {
        return writeln!(out, "{}", Text::NoneTrusted.said());
    }
    for trust in &listed.trusts {
        let (name, actor) = (labelled(trust, home), trust.actor.clone());
        let line = match trust.grant_time.as_ref() {
            Some(t) => Text::TrustedBySince {
                name,
                actor,
                seconds: t.seconds,
            },
            None => Text::TrustedBy { name, actor },
        };
        writeln!(out, "{}", line.said())?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "trust.test.rs"]
mod tests;
