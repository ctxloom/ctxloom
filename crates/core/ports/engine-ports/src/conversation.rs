//! What an agent program says of its conversations: where one is, which of the things given into it it holds, and how a launch goes on
//! with a turn that was cut. The place and the format of the program's record stay inside its adapter.

use std::path::PathBuf;

/// Whether a conversation holds one thing that was given into it: whether the agent, resumed in it, knows it. Two answers, as the
/// verdict of a reactor has two: `Holds` is skip, and anything else (the record is not there, cannot be read, or the program keeps
/// none) is `Lacks`, which is deliver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holding {
    /// It knows it.
    Holds,
    /// It does not, or nothing can be said of it.
    Lacks,
}

/// What a conversation says of a list of keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Looked {
    /// One for each key asked about, in order.
    pub holding: Vec<Holding>,
    /// The turn that took the messages that are held has ended: the agent has nothing to go on with. Meaningless when none is held.
    pub turn_over: bool,
    /// What that turn answered, in the conversation's words, when it can be had.
    pub answer: Option<String>,
}

impl Looked {
    /// The answer for `count` keys when nothing can be said: none is held, the turn is not over, there is no answer.
    pub fn lacking(count: usize) -> Looked {
        Looked {
            holding: vec![Holding::Lacks; count],
            turn_over: false,
            answer: None,
        }
    }
}

/// Where a worker's conversation is, as its program's adapter finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversationAt {
    /// The name of the worker whose conversation it is: what the adapter names a key by may depend on it.
    pub worker: String,
    /// The program's configuration folder of the worker.
    pub home: PathBuf,
    /// The folder the agent works in.
    pub directory: PathBuf,
    /// The program's own id of the conversation.
    pub conversation: String,
}

/// What a launch changes in the agent's environment so that its program goes on with a turn that was cut. Names and values
/// are the program's own; the body applies them to the launch and reads none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchVariables {
    /// Set, whatever the environment says.
    pub set: Vec<(String, String)>,
    /// Taken out of the environment.
    pub unset: Vec<String>,
    /// Set unless the environment has them already.
    pub defaults: Vec<(String, String)>,
}

/// What the conversation's own file holds of the guidance: the system prompt that it began with, and the texts that hooks gave into it
/// since its last compaction, in order. The texts are the program's own; the blocks in them are read by the caller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeldGuidance {
    pub prompt: String,
    pub hooks: Vec<String>,
    /// The servers that the program's last start of this worker was given, by name, ctxloom's own left out: its home still has the files of
    /// that start until the next one writes them.
    pub servers: Vec<String>,
}

/// What a program's adapter knows of its conversations: which of the things given into one it holds, and how a launch goes on with
/// a turn that was cut.
pub trait Conversations: Send + Sync {
    /// The guidance that the conversation holds: what its file says of the system prompt and of the hooks' texts after its last
    /// compaction. None where the program keeps no such record, or the file cannot be read: what the conversation holds is then not known.
    fn guidance_held(&self, _at: &ConversationAt) -> Option<HeldGuidance> {
        None
    }

    /// Which of `keys` the conversation at `at` holds: the key is what the caller named the thing by when it gave it, and the adapter
    /// knows how that stands in its program's record. The default is that nothing is held: an adapter that cannot look into its
    /// program's record says nothing and is right, the thing is given again with the same key. Where a program's own reader
    /// cannot read, it answers the same.
    fn holds(&self, _at: &ConversationAt, keys: &[String]) -> Looked {
        Looked::lacking(keys.len())
    }

    /// The variables of the launch of a child. `go_on`: its program goes on with the turn that was cut, by itself. Never after
    /// a turn that was cut on purpose.
    /// Whether the last turn of the conversation is open: the program was cut in it, and a resumed program that is told to go on
    /// finishes it. A conversation that cannot be read, or holds nothing, is not open: a program told to go on with nothing waits for
    /// a turn that never comes.
    fn last_turn_open(&self, _at: &ConversationAt) -> bool {
        false
    }

    fn launch_variables(&self, go_on: bool) -> LaunchVariables;

    /// Whether a program launched with `env` (its whole environment) waits out a usage limit by itself and goes on. The program
    /// decides this, and the adapter knows how it is told to.
    fn waits_out_limit(&self, env: &std::collections::BTreeMap<String, String>) -> bool;
}
