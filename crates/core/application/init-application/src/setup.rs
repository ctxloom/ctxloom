//! The default setup a first init makes (owner ruling 2026-12-02): the
//! profiles and agents every project wants, with a reviewer for each language
//! the project's root files show. Pure: the daemon reads the files and makes
//! the writes; this says what to make.
//!
//! No model is chosen here. Every agent is bound to the one engine the
//! project resolves, and `init prompt` has the LLM research current models
//! and set them with the user's say-so.

/// The question that asks where the agents run, once for all of them.
pub fn runtime_question() -> String {
    let [host, rootless, rootful] = RUNTIME_CHOICES;
    format!("Run agents on the host or in containers? Answer {host}, {rootless} or {rootful}.")
}

/// The id of the runtime question.
pub const RUNTIME_ID: &str = "runtime";

/// The runtime answers, the first the suggestion: the axis' own words. Each is
/// written as it is into every agent init creates: never an inherited default.
pub const RUNTIME_CHOICES: [&str; 3] = isolation_axes::Runtime::WORDS;

/// What a first init says when it made profiles and no agents: no runtime
/// was chosen, and an agent's runtime is never left to a default.
pub fn no_agents_without_runtime() -> String {
    format!(
        "No agents were created: no runtime was chosen. Run `ctxloom init --runtime <{}>`, or create them with `ctxloom agent create`.",
        RUNTIME_CHOICES.join("|")
    )
}

/// What a first init says when it could not make its default setup at all.
pub const SETUP_NOT_MADE: &str =
    "The default profiles and agents were not created: the project could not be read.";

/// A language a project's root files show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Rust,
    Go,
    JavaScript,
    Python,
    Java,
}

impl Language {
    /// The word its reviewer's profile and agent are named by.
    pub fn id(&self) -> &'static str {
        match self {
            Language::Rust => "rust",
            Language::Go => "go",
            Language::JavaScript => "javascript",
            Language::Python => "python",
            Language::Java => "java",
        }
    }
}

/// The root files that show a language, in the order languages are listed.
const MARKERS: [(&str, Language); 7] = [
    ("Cargo.toml", Language::Rust),
    ("go.mod", Language::Go),
    ("package.json", Language::JavaScript),
    ("pyproject.toml", Language::Python),
    ("requirements.txt", Language::Python),
    ("pom.xml", Language::Java),
    ("build.gradle", Language::Java),
];

/// The files to look for at the project's root.
pub fn marker_files() -> Vec<&'static str> {
    MARKERS.iter().map(|(file, _)| *file).collect()
}

/// The languages `present` (the root files that exist) show, each once, in
/// the table's order.
pub fn detect(present: &[String]) -> Vec<Language> {
    let mut found: Vec<Language> = Vec::new();
    for (file, language) in MARKERS {
        if present.iter().any(|p| p == file) && !found.contains(&language) {
            found.push(language);
        }
    }
    found
}

/// A profile to create: its name and the bundle references it includes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileSpec {
    pub name: String,
    /// The profiles it inherits: always the project's `default`, since the
    /// library refuses a profile with neither a parent nor a bundle.
    pub parents: Vec<String>,
    pub bundles: Vec<String>,
}

/// An agent to create: its name and the one profile it composes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSpec {
    pub name: String,
    pub profile: String,
}

/// What a first init creates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub profiles: Vec<ProfileSpec>,
    pub agents: Vec<AgentSpec>,
    /// The agent a bare `ctxloom run` binds.
    pub default_agent: &'static str,
}

/// ctxloom-default's language-independent bundles, which a first init's
/// `default` profile includes (owner ruling 2026-12-02, superseding 117),
/// each named under the default remote.
const GENERAL_BUNDLES: [&str; 3] = ["conduct", "code-quality", "ai-coding-general"];

/// The bundle references the `default` profile gains from a first init that
/// registered ctxloom-default.
pub fn default_profile_bundles() -> Vec<String> {
    GENERAL_BUNDLES
        .iter()
        .map(|bundle| format!("{}/{bundle}", crate::DEFAULT_REMOTE_ID))
        .collect()
}

/// The profile a first init's profiles inherit, the project's own.
pub const DEFAULT_PROFILE: &str = "default";

/// The orchestrator's delegation fragment, ctxloom's own built-in.
const DELEGATE: &str = "ctxloom#fragments/delegate-to-children";

fn profile(name: &str, bundles: &[&str]) -> ProfileSpec {
    ProfileSpec {
        name: name.to_string(),
        parents: vec![DEFAULT_PROFILE.to_string()],
        bundles: bundles.iter().map(ToString::to_string).collect(),
    }
}

fn agent(name: &str, profile: &str) -> AgentSpec {
    AgentSpec {
        name: name.to_string(),
        profile: profile.to_string(),
    }
}

/// The profiles and agents to create for a project in `languages`: an
/// orchestrator that delegates, a developer, a finder, triage and distiller,
/// and a reviewer for each language.
pub fn plan(languages: &[Language]) -> Plan {
    let mut profiles = vec![
        profile("orchestrator", &[DELEGATE]),
        profile("working", &[]),
        profile("reader", &[]),
        profile("triage", &[]),
        profile("distiller", &[]),
    ];
    let mut agents = vec![
        agent("orchestrator", "orchestrator"),
        agent("developer", "working"),
        agent("finder", "reader"),
        agent("triage", "triage"),
        agent("distiller", "distiller"),
    ];
    for language in languages {
        let name = format!("reviewer-{}", language.id());
        profiles.push(profile(&name, &[]));
        agents.push(agent(&name, &name));
    }
    Plan {
        profiles,
        agents,
        default_agent: "orchestrator",
    }
}

#[cfg(test)]
#[path = "setup.test.rs"]
mod tests;
