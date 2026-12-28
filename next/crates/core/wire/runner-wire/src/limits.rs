//! How much text may cross between the daemon and a runner, in one place.
//!
//! Everything between them crosses the bus, whose message is limited ([`crate::DEFAULT_MAX_PAYLOAD`], 1 MiB; our own bus
//! configuration sets none of its own). What crosses as a message of its own is a text with a small envelope: a message to a
//! run, a request of the runner (a message to another worker, a launch's task). The order to a runner, with its guidance and every
//! waiting text, is an answer, and an answer is sent in chunks ([`crate::frame`]), so it arrives whole.
//!
//! The rule is that whoever sends what cannot arrive is told at once, before anything is recorded ([`check`], and
//! [`Refusal::TooLarge`] in the words of the sender), and that what was accepted arrives. The agent's answer is the one text that is
//! never refused: the runner cuts it at [`TEXT_LIMIT`] and says so (`runner-app`'s `WORKER_TEXT_LIMIT` is this limit).

use crate::Refusal;

/// The most of one text: a message, a launch's task, a role's guidance, the worker's copy of a turn's answer. [inferred] Half the
/// bus's message, so that the text and its envelope, whatever the envelope holds, fit one message with room to spare; and an
/// answer that was cut to it can be passed on whole as a message.
pub const TEXT_LIMIT: usize = 512 * 1024;

/// `text` as the worker's copy of a turn's answer holds it: whole up to [`TEXT_LIMIT`], else cut there, with a word that says so. The
/// runner's record is whole in either case.
pub fn worker_copy(text: &str) -> String {
    if text.len() <= TEXT_LIMIT {
        return text.to_owned();
    }
    let mut end = TEXT_LIMIT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n[cut here: the worker's copy holds {end} of the {} bytes; the run's record is whole]",
        &text[..end],
        text.len()
    )
}

/// The most that waits for a run together: the messages of one worker that its agent has not been given. [inferred] Sixteen
/// whole texts. They cross as one answer in chunks, so the bus does not need it; what needs it is the runner's memory and the
/// half minute that an answer is waited for.
pub const WAITING_LIMIT: usize = 16 * TEXT_LIMIT;

/// What a refusal of a text says it is.
pub const MESSAGE: &str = "message";
/// A launch's task.
pub const TASK: &str = "task";
/// A role's guidance.
pub const GUIDANCE: &str = "guidance";
/// The messages of a worker that wait together.
pub const WAITING: &str = "waiting messages";

/// Whether a text of `size` bytes may be sent, as the refusal that says why not.
pub fn check(what: &str, size: usize) -> Result<(), Refusal> {
    refuse_over(what, size, TEXT_LIMIT)
}

/// Whether `size` bytes may wait for a run together, `what` being the message that would make them more.
pub fn check_waiting(size: usize) -> Result<(), Refusal> {
    refuse_over(WAITING, size, WAITING_LIMIT)
}

fn refuse_over(what: &str, size: usize, limit: usize) -> Result<(), Refusal> {
    if size <= limit {
        return Ok(());
    }
    Err(Refusal::TooLarge {
        what: what.to_owned(),
        size: size as u64,
        limit: limit as u64,
    })
}
