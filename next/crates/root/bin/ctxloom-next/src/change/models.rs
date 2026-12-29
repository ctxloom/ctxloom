//! Asking a model once: the one port, with the program as a value.
//!
//! What is asked is a request, as text, and what comes back is text; the program that is asked is named by the role that the person
//! says (its engine), so that a role for distilling may name any program that can be asked. Nothing asks a model of its own accord:
//! only a command that the person gave does, and a command that does not ask has no way to (it is not handed this port).

use std::sync::Arc;

use file_system::Fs;
use process_env::EnvSnapshot;

/// The engine that Claude Code is called in a role.
pub const CLAUDE: &str = "claude-code";

/// A model asked once.
pub trait Models {
    /// `request` put to `model` of `program`; the answer, or why there is none. No secret is in the reason.
    fn ask(&self, program: &str, model: &str, request: &str) -> Result<String, String>;
}

/// The programs on this machine, asked as each is asked: Claude Code in an empty folder with nothing kept, the login handed on by name.
pub struct Programs {
    claude: Box<dyn worker_ports::Model>,
}

impl Programs {
    pub fn new(fs: Arc<dyn Fs>, env: EnvSnapshot) -> Programs {
        Programs {
            claude: crate::program::named(CLAUDE)
                .expect("the program this one has")
                .model(fs, env),
        }
    }
}

impl Models for Programs {
    fn ask(&self, program: &str, model: &str, request: &str) -> Result<String, String> {
        match program {
            CLAUDE => self
                .claude
                .ask(model, request)
                .map_err(|e| crate::messages::say(&e)),
            other => Err(format!("a model is not yet asked through {other}")),
        }
    }
}

/// No model is asked: what every command is given that does not distil, in the tests.
#[cfg(test)]
pub struct Never;

#[cfg(test)]
impl Models for Never {
    fn ask(&self, program: &str, _: &str, _: &str) -> Result<String, String> {
        Err(format!("this command does not ask a model ({program})"))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn test_a_program_that_cannot_be_asked_yet_is_said_and_no_program_is_started_for_it() {
        let fs: Arc<dyn Fs> = Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap());
        let programs = Programs::new(fs, EnvSnapshot::from_process());

        let refused = programs.ask("opencode", "m", "a request").unwrap_err();

        assert!(
            refused.contains("not yet asked through opencode"),
            "{refused}"
        );
    }
}
