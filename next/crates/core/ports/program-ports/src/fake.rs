//! A program that is no program: it has a name, answers what a port must answer, and runs nothing. It stands for an adapter in the tests
//! of what takes a program by its port. What it is asked to run (a turn, a child, a conversation's file) is not answered: no test of
//! it starts a program.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent_feed_port::MessageDelivery;
use engine_ports::{
    ChildEngine, ChildError, ChildSpec, Engine, EngineError, Launch, Leftover, PrepareRequest,
    Prepared, RunnerLauncher, RunningAgents, StartedChild, Stdio, TerminalWake, TurnCommand,
    TurnOutcome, TurnOutput, TurnRequest,
};
use file_system::Fs;
use process_env::EnvSnapshot;
use worker_ports::{ConversationAt, Conversations, LaunchVariables, Mode, Model, ModelFailure};

use crate::{Adapter, AgentProgram, Heard, Lent, ProgramImage};

/// A program of a name that a test gives it.
pub struct FakeProgram {
    name: &'static str,
}

impl FakeProgram {
    pub const fn named(name: &'static str) -> FakeProgram {
        FakeProgram { name }
    }
}

struct Engineless(&'static str);

impl Engine for Engineless {
    fn name(&self) -> &str {
        self.0
    }
    fn prepare(&self, _: &PrepareRequest) -> Result<Prepared, EngineError> {
        unreachable!("a fake program prepares nothing")
    }
    fn drive_turn(&self, _: &TurnRequest) -> Result<TurnCommand, EngineError> {
        unreachable!("a fake program runs no turn")
    }
    fn finish_turn(&self, _: &TurnOutput) -> TurnOutcome {
        unreachable!("a fake program runs no turn")
    }
    fn drive_interactive(&self, _: &TurnRequest) -> Result<TurnCommand, EngineError> {
        unreachable!("a fake program runs no terminal")
    }
}

impl ChildEngine for Engineless {
    fn command(&self, _: &ChildSpec) -> Result<TurnCommand, ChildError> {
        unreachable!("a fake program starts no child")
    }
    fn start(
        &self,
        _: &ChildSpec,
        _: &Launch,
        _: &dyn RunnerLauncher,
    ) -> Result<StartedChild, ChildError> {
        unreachable!("a fake program starts no child")
    }
    fn stdio(&self) -> Stdio {
        Stdio::Piped
    }
    fn deliveries(&self) -> &'static [MessageDelivery] {
        &[MessageDelivery::Wake]
    }
}

struct Nothing;

impl TerminalWake for Nothing {}

impl RunningAgents for Nothing {
    fn running(&self, _: &Path) -> Result<Vec<Leftover>, engine_ports::CannotTell> {
        Ok(Vec::new())
    }
}

impl Conversations for Nothing {
    fn launch_variables(&self, _: bool) -> LaunchVariables {
        LaunchVariables::default()
    }
    fn waits_out_limit(&self, _: &std::collections::BTreeMap<String, String>) -> bool {
        false
    }
}

impl Model for Nothing {
    fn ask(&self, _: &str, _: &str) -> Result<String, ModelFailure> {
        Err(ModelFailure::NoLogin)
    }
}

impl AgentProgram for FakeProgram {
    fn name(&self) -> &'static str {
        self.name
    }

    fn image(&self) -> ProgramImage {
        ProgramImage {
            name: self.name.to_owned(),
            layer: String::new(),
            version_command: vec![self.name.to_owned(), "--version".to_owned()],
        }
    }

    fn command(&self) -> &'static str {
        self.name
    }

    fn protected_files(&self) -> Vec<crate::ProtectedFile> {
        Vec::new()
    }

    fn adapter(&self, _: Option<&Path>, _: &EnvSnapshot, _: &dyn Fs) -> Adapter {
        let one = Arc::new(Engineless(self.name));
        Adapter {
            engine: one.clone(),
            program: one,
        }
    }

    fn adapter_without_callbacks(&self, env: &EnvSnapshot, fs: &dyn Fs) -> Adapter {
        self.adapter(None, env, fs)
    }

    fn engine_calling(&self, _: &str) -> Arc<dyn Engine> {
        Arc::new(Engineless(self.name))
    }

    fn wake(&self) -> Arc<dyn TerminalWake> {
        Arc::new(Nothing)
    }

    fn prompts_off(&self, _: Option<&str>) -> bool {
        false
    }

    fn mode(&self, _: Option<&str>) -> Mode {
        Mode::Unset
    }

    fn conversations(&self, _: Arc<dyn Fs>, _: Lent) -> Arc<dyn Conversations> {
        Arc::new(Nothing)
    }

    fn conversation_is_there(&self, _: Arc<dyn Fs>, _: Lent, _: &ConversationAt) -> bool {
        false
    }

    fn conversation_file(&self, _: &Path, _: &str, _: &str) -> Option<PathBuf> {
        None
    }

    fn system_prompt_of(&self, _: &dyn Fs, _: &Path, _: &str, _: &str) -> Option<String> {
        None
    }

    fn hear(&self, _: &str, _: &str, _: &dyn Fn(&str) -> Vec<String>) -> Heard {
        Heard {
            seen: None,
            context_lost: false,
            compaction: false,
            takes_context: false,
        }
    }

    fn hook_answer(&self, _: &str, _: &str) -> Vec<u8> {
        Vec::new()
    }

    fn running(&self, _: Arc<dyn Fs>) -> Arc<dyn RunningAgents> {
        Arc::new(Nothing)
    }

    fn model(&self, _: Arc<dyn Fs>, _: EnvSnapshot) -> Box<dyn Model> {
        Box::new(Nothing)
    }

    fn plan_token(&self) -> &'static str {
        "FAKE_PLAN_TOKEN"
    }

    fn credential_names(&self) -> &'static [&'static str] {
        &[]
    }

    fn secret_files(&self) -> [&'static str; 2] {
        ["", ""]
    }

    fn waits_out_limit_variable(&self) -> &'static str {
        "FAKE_WAITS_OUT_LIMIT"
    }

    fn messages(&self) -> (&'static str, &'static str) {
        ("program-ports", "")
    }
}

#[cfg(test)]
#[path = "fake.test.rs"]
mod tests;
