//! Claude's reading of a role's settings, as the worker crates take it: the adapter reads, this names the answer in the words of the
//! port (`worker_ports::Mode`). The one list of modes is the adapter's; the list that an unknown mode is refused with is made from it.
//! This file is included by the acceptance crate's tests as well, so it uses nothing of this program.

use worker_ports::Mode;

/// What the settings of a role say of claude's permission mode.
pub fn claude_mode(settings: Option<&str>) -> Mode {
    match engine_claude::mode(settings) {
        engine_claude::Mode::Unset => Mode::Unset,
        engine_claude::Mode::Asks => Mode::Asks,
        engine_claude::Mode::NoPrompts => Mode::NoPrompts,
        engine_claude::Mode::Unsupported(mode) => Mode::Unsupported(mode),
        engine_claude::Mode::Unknown => Mode::Unknown {
            allowed: engine_claude::ASKING_MODES
                .iter()
                .chain(&engine_claude::NO_PROMPT_MODES)
                .chain(&engine_claude::UNSUPPORTED_MODES)
                .map(|m| (*m).to_owned())
                .collect(),
        },
    }
}
