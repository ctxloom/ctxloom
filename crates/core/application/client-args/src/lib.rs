//! What the client's parse hands the use cases: the global flags and the run
//! request. Plain data, no behaviour.

/// The flags and variables that bear on the configuration.
#[derive(Clone, Debug, Default)]
pub struct Flags {
    /// `--degraded` (or `CTXLOOM_DEGRADED=1`).
    pub degraded: bool,
    /// Every `--config-set <path>=<value>`.
    pub config_set: Vec<String>,
    /// `--no-companions`.
    pub no_companions: bool,
    /// Whether the user trusts the project (step 8 U2, ruling 142): the
    /// daemon's verdict, from its trust index, for a launch it makes and
    /// every library read it serves (step 10a U7, D7). Only
    /// then does the project layer's own project-only settings (ruling 46's
    /// keys) apply; otherwise they are held back, said, and named in
    /// `Config::held_back`. Never the client's to say: no flag or variable
    /// sets it, and every in-process verb holds them back (until T13).
    pub trusted: bool,
}

/// What `run --dry-run` is asked.
#[derive(Clone, Debug, Default)]
pub struct RunRequest {
    pub agent: String,
    pub profile: String,
    pub fragments: Vec<String>,
    pub tags: Vec<String>,
    /// `--engine`: the engine to drive instead of the agent's.
    pub engine: String,
    /// An `--engine` was named though `engine` is empty: one this build
    /// does not drive, planned on the agent's own engine (ruling 73d). With
    /// no agent configured, as for `engine`, none is bound.
    pub engine_named: bool,
    pub prompt: String,
    /// `--command <name>`: the saved command whose body is the prompt.
    pub saved_command: String,
    pub workspace: String,
    /// `--no-context` (owner OD-38): nothing ctxloom assembles reaches the
    /// engine (no profile, fragment, premise index or companion guidance)
    /// and no MCP server, ctxloom's own included; the run's hooks, and the
    /// engine's own setup (its session home, credential and the agent's
    /// permissions), stay.
    pub no_context: bool,
}
