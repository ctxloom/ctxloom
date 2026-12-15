//! `hook <engine> execute <hook-name>`: the one callback every engine fires
//! (the owner's ruling, 2026-11-08). Translation only: it knows no engine.
//! `statusline` is the engine's statusline command, rendered here; every other
//! name is the engine's native hook event, answered by the application through
//! the registry's engine codec.

use coded_diagnostic::Diagnostic;
use hook_relay::HookAnswer;

use crate::{hud, HookService, HookWarning};

/// The hook name every engine's statusline command is installed as.
pub const STATUSLINE: &str = "statusline";

/// The hook name an engine's own UI polls for the count of waiting permission
/// asks: the same count the statusline shows, printed alone.
pub const ASKS: &str = "asks";

/// What the hook answered: the engine's input, and what it warned of.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Outcome {
    pub stdout: String,
    pub warnings: Vec<HookWarning>,
}

/// Print the outcome to the engine and FLUSH. Nothing is acknowledged
/// afterwards: what a hook's context carries of the session's messages was
/// recorded delivered by the daemon before it was handed (owner 2026-12-10),
/// so a print that times out or fails cannot make the same context offer it
/// again.
pub fn deliver(outcome: &Outcome, out: &mut dyn std::io::Write) -> std::io::Result<()> {
    out.write_all(outcome.stdout.as_bytes())?;
    out.flush()
}

/// The statusline command's answer with `asks` permission asks waiting in
/// the session's project (the caller asked a daemon already serving, within
/// its own bound; 0 when it could not) and `held` records in the session's
/// own outbox (the caller counted them on disk): rendering only, nothing
/// recorded.
pub fn statusline(input: &str, harp: &str, asks: u32, held: u32) -> Outcome {
    Outcome {
        stdout: hud(input, harp, asks, held),
        ..Outcome::default()
    }
}

/// The `asks` event's answer: the waiting asks `asks` (counted as the
/// statusline's are) as a number and a newline, nothing recorded.
pub fn asks(asks: u32) -> Outcome {
    Outcome {
        stdout: format!("{asks}\n"),
        ..Outcome::default()
    }
}

/// Run the callback. `input` is stdin, `harp` the session the hook runs in
/// (may be empty).
///
/// - the name is the service's answer (the statusline is [`statusline`]'s,
///   never the service's); a session with no usable harp is the
///   `NoUsableHarp` warning and empty stdout;
/// - the service's refusal (an engine the registry does not know, a payload
///   the codec cannot read) is returned as it is.
pub fn execute(
    engine: &str,
    hook_name: &str,
    input: &str,
    harp: &str,
    service: &dyn HookService,
) -> Result<Outcome, Box<dyn Diagnostic>> {
    answer(engine, hook_name, input, harp, service).map(|(outcome, _)| outcome)
}

/// [`execute`], and with the outcome the application's answer when there is
/// one to act on further (not for a harp-less session).
pub(crate) fn answer(
    engine: &str,
    hook_name: &str,
    input: &str,
    harp: &str,
    service: &dyn HookService,
) -> Result<(Outcome, Option<HookAnswer>), Box<dyn Diagnostic>> {
    let answer = service.execute(engine, hook_name, input, harp)?;
    if answer.harp_missing {
        return Ok((
            Outcome {
                stdout: String::new(),
                warnings: vec![HookWarning::NoUsableHarp {
                    harp: harp.to_string(),
                }],
            },
            None,
        ));
    }
    let outcome = Outcome {
        stdout: answer.stdout.clone(),
        warnings: Vec::new(),
    };
    Ok((outcome, Some(answer)))
}

#[cfg(test)]
#[path = "execute.test.rs"]
mod tests;
