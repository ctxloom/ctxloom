//! Shared by the tests of the new read path: layers as a consumer reads them
//! (YAML text through tidemark-yaml, every key kept) and the engines an
//! adapter set declares.

use tidemark_files::{Loader, Value};
use tidemark_yaml::Yaml;

use super::declared::{Declared, DeclaredEngine};
use super::evaluated::{Evaluated, NamedLayer};

/// The document of `text`, already at the current generation.
pub(super) fn tree(text: &str) -> Value {
    Yaml::default()
        .read(&mut text.as_bytes())
        .unwrap_or_else(|e| panic!("{e}"))
        .tree()
        .clone()
}

pub(super) fn layer(name: &str, text: &str) -> NamedLayer {
    NamedLayer {
        name: name.to_string(),
        tree: tree(text),
    }
}

/// What claude-code's and opencode's adapters declare, and one more engine to
/// show the set is open.
pub(super) fn declared() -> Declared {
    let engine = |name: &str, types: &[&str]| DeclaredEngine {
        name: name.to_string(),
        auth_types: types.iter().map(ToString::to_string).collect(),
    };
    Declared {
        engines: vec![
            engine("claude-code", &["subscription", "api-key", "login", "none"]),
            engine("opencode", &["provider-keys", "login", "none"]),
            engine("acme", &["badge", "none"]),
        ],
    }
}

pub(super) fn evaluated(layers: &[(&str, &str)]) -> Evaluated {
    Evaluated::new(
        layers.iter().map(|(n, t)| layer(n, t)).collect(),
        &declared(),
    )
    .unwrap_or_else(|e| panic!("{e}"))
}

/// The design's own example: the user's engine block with three credential
/// types, an agent that bills by api key.
pub(super) const HOME: &str = r#"
schema_version: 11
engines:
  claude-code:
    env: { DISABLE_TELEMETRY: "1", SHARED: "from-engine" }
    auth:
      use: subscription
      subscription:
        env: { CLAUDE_CODE_OAUTH_TOKEN: "${file:~/.config/secrets/claude-oauth-token}" }
      api-key:
        env: { ANTHROPIC_API_KEY: "${env:WORK_ANTHROPIC_KEY}", ANTHROPIC_BASE_URL: "https://api.example.test" }
      login:
        file: ~/.claude/.credentials.json
agents:
  batch:
    engine: { use: claude-code, claude-code: { model: haiku } }
    auth: { use: api-key }
    env: { SHARED: "from-agent" }
  plain:
    engine: { use: claude-code }
"#;

pub(super) const PROJECT: &str = r#"
schema_version: 11
agents:
  batch:
    auth:
      api-key:
        env: { ANTHROPIC_API_KEY: "${file:/run/secrets/team-key}" }
"#;
