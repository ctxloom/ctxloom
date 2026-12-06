//! What a config may say (Go's `resources/schema/input/config-schema.json`):
//! its keys, and the shape of each value. A violation is worded as Go words
//! it, so the same file is refused in the same terms.

use std::sync::OnceLock;

use angzarr_yaml::Value;

use crate::yamlx::nearest;

/// One way the document breaks the schema.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Violation {
    /// A key the schema does not describe: its dotted path, where it would
    /// have been legal (`the top level` or a path), and the keys that are.
    UnknownKey {
        path: String,
        site: String,
        known: Vec<String>,
    },
    /// A value of the wrong type: the key, what it holds (`string`, `number`,
    /// `boolean`, `array`, `object`) and what was expected.
    Holds {
        path: String,
        holds: String,
        expected: String,
    },
    /// A value the schema refuses: the key and why.
    Breaks { path: String, detail: String },
}

impl Violation {
    /// The violation as Go words it, naming `file`.
    pub fn text(&self, file: &str) -> String {
        match self {
            Violation::UnknownKey { path, site, known } => {
                let key = path.rsplit('.').next().unwrap_or(path);
                let refs: Vec<&str> = known.iter().map(String::as_str).collect();
                let mut out = format!("unknown key `{path}` in {file}: ctxloom does not know it");
                let near = nearest(key, &refs);
                if !near.is_empty() {
                    out.push_str(&format!(" — did you mean `{near}`?"));
                }
                if !known.is_empty() {
                    out.push_str(&format!(" (known keys at {site}: {})", known.join(", ")));
                }
                out
            }
            Violation::Holds {
                path,
                holds,
                expected,
            } => format!(
                "{file}: `{}` holds a {holds}, expected {expected}",
                shown(path)
            ),
            Violation::Breaks { path, detail } => {
                format!("{file}: `{}` breaks the schema: {detail}", shown(path))
            }
        }
    }

    /// Whether the value is of the wrong shape for its key, so that reading
    /// the config into its model fails (rather than reading on).
    pub fn is_shape(&self) -> bool {
        matches!(self, Violation::Holds { .. })
    }
}

/// A violation's key as it is shown: the document root has no dotted path.
fn shown(path: &str) -> &str {
    if path.is_empty() {
        "(top level)"
    } else {
        path
    }
}

/// What a string must look like.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pat {
    Duration,
    Age,
    /// A span of rust-support's grammar, or `now` ([`super::span`]).
    Span,
    ListWindow,
    PrefixKey,
    /// A directory on the host, in the host's own form: absolute, or the
    /// user's home (`~`, `~/...`).
    HostPath,
    /// An absolute path inside a container.
    ContainerPath,
}

impl Pat {
    /// The pattern as the schema writes it.
    fn source(self) -> &'static str {
        match self {
            Pat::Duration => "^[0-9]+(\\.[0-9]+)?(ns|us|\u{b5}s|ms|s|m|h)([0-9]+(\\.[0-9]+)?(ns|us|\u{b5}s|ms|s|m|h))*$",
            Pat::Age => "^[0-9]+(d|w|h|m|s)$",
            Pat::Span => "now, or a span such as 5m, 1h30m or 1.5h",
            Pat::ListWindow => "^(all|0|[0-9]+(d|w|h|m|s))$",
            Pat::PrefixKey => "^ctrl[-+].$",
            Pat::HostPath => "an absolute path, or ~ or ~/...",
            Pat::ContainerPath => "an absolute path (starting with /)",
        }
    }

    fn matches(self, s: &str) -> bool {
        match self {
            Pat::Duration => durations(s, &["ns", "us", "\u{b5}s", "ms", "s", "m", "h"]),
            Pat::Age => age(s),
            Pat::Span => duration_text::parse(s).is_ok(),
            Pat::ListWindow => s == "all" || s == "0" || age(s),
            Pat::HostPath => host_path(s),
            Pat::ContainerPath => s.starts_with('/'),
            Pat::PrefixKey => {
                let mut chars = s.chars();
                s.starts_with("ctrl")
                    && matches!(s.chars().nth(4), Some('-' | '+'))
                    && s.chars().count() == 6
                    && chars.nth(5).is_some_and(|c| c != '\n')
            }
        }
    }
}

/// A host path in any host's form: `/x`, `~`, `~/x`, `C:\\x`, `C:/x`, `\\\\server`.
fn host_path(s: &str) -> bool {
    let bytes = s.as_bytes();
    s.starts_with('/')
        || s == "~"
        || s.starts_with("~/")
        || s.starts_with("\\\\")
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/'))
}

/// `[0-9]+(d|w|h|m|s)`.
fn age(s: &str) -> bool {
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && matches!(&s[digits..], "d" | "w" | "h" | "m" | "s")
}

/// One or more `<number><unit>` runs.
fn durations(s: &str, units: &[&str]) -> bool {
    if s.is_empty() {
        return false;
    }
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return false;
    }
    let mut rest = &s[digits..];
    if let Some(after_dot) = rest.strip_prefix('.') {
        let fraction = after_dot.chars().take_while(char::is_ascii_digit).count();
        if fraction == 0 {
            return false;
        }
        rest = &after_dot[fraction..];
    }
    units.iter().any(|unit| {
        rest.strip_prefix(unit)
            .is_some_and(|after| after.is_empty() || durations(after, units))
    })
}

/// How a mapping treats keys its properties do not list.
#[derive(Clone, Debug)]
enum Extra {
    Deny,
    Any,
    Each(Box<Node>),
}

/// The schema, as a tree of what each position holds.
#[derive(Clone, Debug)]
enum Node {
    Str {
        choices: &'static [&'static str],
        pattern: Option<Pat>,
        min_len: bool,
    },
    Int {
        min: Option<i64>,
    },
    Array {
        items: Box<Node>,
        unique: bool,
    },
    Object {
        props: Vec<(&'static str, Node)>,
        extra: Extra,
    },
    /// An `engines.<engine>.auth`: a word, or a source of variable names
    /// and/or a file (read by [`AuthSource::parse`], the one reading).
    Auth,
    /// An `env` of an engine block or an agent: `VARIABLE: "<template>"`, each
    /// key a variable name the run does not own and each value a template
    /// (`env_template`'s grammar).
    EnvMap,
    /// Whatever there is.
    Free,
    /// `node`, whose mapping must hold each of `required`.
    Needs {
        required: &'static [&'static str],
        node: Box<Node>,
    },
}

fn string() -> Node {
    Node::Str {
        choices: &[],
        pattern: None,
        min_len: false,
    }
}

fn non_empty() -> Node {
    Node::Str {
        choices: &[],
        pattern: None,
        min_len: true,
    }
}

fn pattern(p: Pat) -> Node {
    Node::Str {
        choices: &[],
        pattern: Some(p),
        min_len: false,
    }
}

fn choice(choices: &'static [&'static str]) -> Node {
    Node::Str {
        choices,
        pattern: None,
        min_len: false,
    }
}

fn int(min: Option<i64>) -> Node {
    Node::Int { min }
}

fn list(items: Node) -> Node {
    Node::Array {
        items: Box::new(items),
        unique: false,
    }
}

fn object(props: Vec<(&'static str, Node)>) -> Node {
    Node::Object {
        props,
        extra: Extra::Deny,
    }
}

/// `node` with members it cannot do without.
fn needing(required: &'static [&'static str], node: Node) -> Node {
    Node::Needs {
        required,
        node: Box::new(node),
    }
}

fn map_of(each: Node) -> Node {
    Node::Object {
        props: Vec::new(),
        extra: Extra::Each(Box::new(each)),
    }
}

const RUNTIMES: &[&str] = &isolation_axes::Runtime::WORDS;

/// The engines ctxloom drives: the keys `engines` may name, and what an
/// agent's `engine` may be, in name order. A build without `test-support`
/// (the one that ships) knows only the real engines (ruling 52).
#[cfg(not(feature = "test-support"))]
pub const ENGINES: &[&str] = &["claude-code", "opencode"];

/// The engines ctxloom drives, the mock and the mock-* test engines included:
/// `test-support` compiles them, for the acceptance tests.
#[cfg(feature = "test-support")]
pub const ENGINES: &[&str] = &[
    "claude-code",
    "mock",
    "mock-launch",
    "mock-lossy",
    "mock-noskills",
    "opencode",
];

/// Whose home an engine runs on: a session home of its own, or the user's.
const SESSION_HOMES: &[&str] = &["host", "session"];

/// One `engines.<engine>` block: what its agents share. `model`, `effort` and
/// `permissions` are the agent's, never here; `approval_timeout` is the
/// engine's alone (no agent overrides it).
fn engine_block() -> Node {
    object(vec![
        ("command", non_empty()),
        ("session_home", choice(SESSION_HOMES)),
        ("auth", Node::Auth),
        ("runtime", choice(RUNTIMES)),
        ("env", Node::EnvMap),
        // OD-41 (D16): how long an ask of the engine's child waits for an
        // answer, a span or `now` (every ask denied at once); 300 s unsaid
        // ([`super::engines::APPROVAL_TIMEOUT_DEFAULT`]).
        ("approval_timeout", pattern(Pat::Span)),
    ])
}

/// The functions of ctxloom's own that an agent can be named for
/// (`infrastructure.<function>`): the closed set the schema accepts.
pub const INFRASTRUCTURE: [&str; 2] = ["titling", "distilling"];

/// The schema of a config (`resources/schema/input/config-schema.json`).
fn root() -> Node {
    Node::Object {
        props: vec![
            ("schema_version", int(None)),
            (
                "engines",
                object(ENGINES.iter().map(|e| (*e, engine_block())).collect()),
            ),
            (
                "editor",
                object(vec![("command", string()), ("args", list(string()))]),
            ),
            (
                "config",
                object(vec![
                    // Owner ruling 59: what a fragment delivers, and whose
                    // statusline; words, never booleans.
                    ("content_form", choice(&["distilled", "original"])),
                    // Owner ruling of 2026-11-12: when a fragment with a
                    // premise loads (`on-demand`, the default, or `always`).
                    ("premised", choice(&["on-demand", "always"])),
                    ("statusline", choice(&["ctxloom", "none"])),
                ]),
            ),
            // Rulings 59 and 60: what `run` does with the dependencies at its
            // start (`missing`, the default, installs what is not there).
            (
                "sync",
                object(vec![("on_run", choice(&["none", "missing"]))]),
            ),
            // Owner, 2026-11-15: how long a drain (`ctxloom daemon stop <DURATION>`, a
            // SIGTERM to the daemon) waits for what it hosts before it
            // stops what remains; the home config's alone.
            (
                "daemon",
                object(vec![("drain_timeout", pattern(Pat::Span))]),
            ),
            ("workspace", choice(&isolation_axes::Workspace::WORDS)),
            ("runtime", choice(RUNTIMES)),
            // Owner ruling 134: no engine-neutral `permissions` (approver,
            // approval_timeout, sandbox, network) at the project level; an
            // engine's permissions are its own document, on the agent.
            (
                "delegation",
                object(vec![
                    ("concurrency", int(Some(1))),
                    ("depth", int(Some(1))),
                    ("idle_timeout", pattern(Pat::Duration)),
                ]),
            ),
            (
                "shell_timeout",
                object(vec![
                    ("default", pattern(Pat::Duration)),
                    ("max", pattern(Pat::Duration)),
                ]),
            ),
            // Which image a container runs: `ctxloom`, `devcontainer` or a
            // local image ref (project or home layer; it changes which
            // image runs, never a mount).
            (
                "isolation",
                object(vec![
                    ("base", non_empty()),
                    // A machine fact: the home config's alone (`HOME_ONLY`).
                    ("wsl_distro", non_empty()),
                    // Per project id, the directories a container sees beyond
                    // the project: the home config's alone (`HOME_ONLY`).
                    ("projects", map_of(object(vec![("maps", list(map_node()))]))),
                ]),
            ),
            // Ruling 106: where a session's outputs go, relative to the
            // project root unless absolute.
            ("output", object(vec![("dir", non_empty())])),
            // A registration is the name alone (OD-10); its state a word
            // (OD-9: `enabled`, the default, or `disabled`).
            (
                "companions",
                map_of(object(vec![(
                    "state",
                    choice(&crate::companion::STATE_WORDS),
                )])),
            ),
            ("agents", map_of(binding())),
            // Owner ruling 2026-12-01: ctxloom's own functions each name an
            // agent; a function with no key is off.
            (
                "infrastructure",
                object(
                    INFRASTRUCTURE
                        .iter()
                        .map(|function| (*function, non_empty()))
                        .collect(),
                ),
            ),
            ("default_agent", string()),
            (
                "ui",
                object(vec![
                    ("prefix_key", pattern(Pat::PrefixKey)),
                    ("list_window", pattern(Pat::ListWindow)),
                ]),
            ),
            ("session_reap_age", pattern(Pat::Age)),
            ("session_purge_age", pattern(Pat::Age)),
            ("session_transcript_retention", pattern(Pat::Age)),
            // plan supersedes Go: D28, json and text only
            ("non_tty_format", choice(&["json", "text"])),
        ],
        extra: Extra::Deny,
    }
}

/// One directory map of `isolation.projects.<id>.maps`: the host directory,
/// where a container sees it, whether it may write, and what it shows of a
/// ctxloom home it covers.
fn map_node() -> Node {
    needing(
        &["host"],
        object(vec![
            ("host", pattern(Pat::HostPath)),
            ("to", pattern(Pat::ContainerPath)),
            ("access", choice(&["ro", "rw"])),
            ("ctxloom_home", choice(&["masked", "as-is"])),
        ]),
    )
}

/// An agent's settings for one engine (`agents.<name>.engines.<engine>`,
/// owner ruling 57): its model, effort and permissions. The permissions are
/// the engine's own document, copied to it verbatim (owner rulings 135,
/// 137): any document is taken, and nothing inside it is checked.
fn agent_engine_block() -> Node {
    object(vec![
        ("model", non_empty()),
        ("effort", non_empty()),
        (
            "permissions",
            Node::Object {
                props: Vec::new(),
                extra: Extra::Any,
            },
        ),
    ])
}

/// An `agents.<name>` binding. Its engine-neutral settings (profiles,
/// runtime, env, ...) are its own; what is in an
/// engine's vocabulary is per engine, under `engines` (ruling 57).
fn binding() -> Node {
    Node::Object {
        props: vec![
            ("engine", choice(ENGINES)),
            (
                "engines",
                object(ENGINES.iter().map(|e| (*e, agent_engine_block())).collect()),
            ),
            ("profiles", list(non_empty())),
            // What the agent is for, in a few words: free text a launcher
            // chooses an agent by. Optional, so no generation changes.
            ("description", non_empty()),
            ("runtime", choice(RUNTIMES)),
            // Owner ruling of 2026-11-13 (superseding 44(b) for this key):
            // the agent's own, the engine block's its default.
            ("session_home", choice(SESSION_HOMES)),
            (
                "may_delegate",
                Node::Array {
                    items: Box::new(non_empty()),
                    unique: true,
                },
            ),
            ("driving", choice(&["conversational", "oneshot"])),
            ("surfaces", map_of(string())),
            ("roots", map_of(string())),
            ("env", Node::EnvMap),
        ],
        extra: Extra::Deny,
    }
}

fn schema() -> &'static Node {
    static ROOT: OnceLock<Node> = OnceLock::new();
    ROOT.get_or_init(root)
}

/// The type a scalar's text reads as, as the schema's validator names it.
fn type_of_scalar(text: &str) -> &'static str {
    if text.parse::<i64>().is_ok() || text.parse::<f64>().is_ok_and(f64::is_finite) {
        "number"
    } else if text == "true" || text == "false" {
        "boolean"
    } else {
        "string"
    }
}

/// What a value is, as the schema's validator names it.
fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Scalar(text) => type_of_scalar(text),
        Value::Seq(_) => "array",
        Value::Map(_) => "object",
    }
}

fn dotted(path: &[String]) -> String {
    path.join(".")
}

fn push(path: &[String], key: &str) -> Vec<String> {
    let mut next = path.to_vec();
    next.push(key.to_string());
    next
}

/// The keys any shape of `node` lists, sorted.
fn keys_of(node: &Node) -> Vec<String> {
    let mut keys: Vec<String> = match peeled(node) {
        Node::Object { props, .. } => props.iter().map(|(k, _)| (*k).to_string()).collect(),
        _ => Vec::new(),
    };
    keys.sort();
    keys.dedup();
    keys
}

/// `node` without its requirements.
fn peeled(node: &Node) -> &Node {
    match node {
        Node::Needs { node, .. } => peeled(node),
        other => other,
    }
}

/// The node under `key` of `node`, if the schema has one: a property, or the
/// shape every label of a map takes.
fn child<'a>(node: &'a Node, key: &str) -> Option<std::borrow::Cow<'a, Node>> {
    match peeled(node) {
        Node::Object { props, extra } => props
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, n)| std::borrow::Cow::Borrowed(n))
            .or_else(|| match extra {
                Extra::Each(each) => Some(std::borrow::Cow::Borrowed(each.as_ref())),
                Extra::Any => Some(std::borrow::Cow::Owned(Node::Free)),
                Extra::Deny => None,
            }),
        Node::Array { items, .. } if key.parse::<usize>().is_ok() => {
            Some(std::borrow::Cow::Borrowed(items.as_ref()))
        }
        Node::Free => Some(std::borrow::Cow::Owned(Node::Free)),
        // An entry's value is its template's text: a `--config-set` of it is
        // read as the text written.
        Node::EnvMap => Some(std::borrow::Cow::Owned(string())),
        _ => None,
    }
}

/// The node at `path`, if the schema describes it.
fn node_at(path: &[String]) -> Option<std::borrow::Cow<'static, Node>> {
    let mut here = std::borrow::Cow::Borrowed(schema());
    for key in path {
        here = match here {
            std::borrow::Cow::Borrowed(node) => match child(node, key)? {
                std::borrow::Cow::Borrowed(b) => std::borrow::Cow::Borrowed(b),
                std::borrow::Cow::Owned(o) => std::borrow::Cow::Owned(o),
            },
            std::borrow::Cow::Owned(node) => {
                std::borrow::Cow::Owned(child(&node, key)?.into_owned())
            }
        };
    }
    Some(here)
}

/// One key only the home config may say, and what the user is told of it.
#[derive(Clone, Copy, Debug)]
pub struct HomeOnly {
    pub section: &'static str,
    pub key: &'static str,
    /// Why only the home config may say it.
    pub reason: &'static str,
    /// What the user should know before setting it.
    pub advice: &'static str,
}

impl HomeOnly {
    /// The key as a dotted path.
    pub fn dotted(&self) -> String {
        format!("{}.{}", self.section, self.key)
    }
}

/// The keys only the home config may say: `daemon.drain_timeout` (owner, 2026-11-15), the user's one
/// daemon's, which no project owns; `isolation.projects` and
/// `isolation.wsl_distro` (design r11 4.6): what a container may see beyond
/// its project, and a machine fact, neither of which a repository may choose.
pub const HOME_ONLY: &[HomeOnly] = &[
    HomeOnly {
        section: "daemon",
        key: "drain_timeout",
        reason: "the user's one daemon belongs to no project",
        advice: "a span such as 5m, or `now`: how long a drain waits for what the daemon hosts before it stops what remains",
    },
    HomeOnly {
        section: "isolation",
        key: "projects",
        reason: "it decides what a container of a project can see beyond the project, and a checked-out repository must not widen that",
        advice: "Maps decide what a container of that project can see beyond the project. A map that covers your home gives the agent your home as it is. Where any mount covers the ctxloom home, its store, keys, daemon directory and config.yaml are masked unless the map says `ctxloom_home: as-is`, and the masks are not a complete defence: a host rewrite of config.yaml, or a daemon restart under a live terminal, lapses a file mask until the run ends. A map with `as-is` that covers the ctxloom home is as good as a host run: not recommended. Write maps by editing the home config.yaml (`config set` cannot set a list); an omitted `access` is `ro`, and `ro` stops writes, not reads. `/tmp` shows sockets such as an ssh-agent's. A project nested under the project or a mapped directory is not protected. Write your home alone as a quoted '~': YAML reads a bare ~ as null.",
    },
    HomeOnly {
        section: "isolation",
        key: "wsl_distro",
        reason: "it is a fact about this machine, which a checked-out repository cannot know and must not choose",
        advice: "the WSL2 distribution containers run in. WSL2 and macOS container support is untested on real hosts.",
    },
];

/// The [`HOME_ONLY`] entry at the dotted path `key`, if there is one.
pub fn home_only_at(key: &str) -> Option<&'static HomeOnly> {
    HOME_ONLY.iter().find(|entry| entry.dotted() == key)
}

/// Take each of [`HOME_ONLY`] out of a PROJECT layer and return its dotted
/// path, so the loader can refuse it (and `--degraded` never reads it); a
/// section left empty goes too. Nothing else is touched.
pub fn take_home_only(layer: &mut Value) -> Vec<String> {
    let mut taken = Vec::new();
    for entry in HOME_ONLY {
        let Some(block @ Value::Map(_)) = layer.get_mut(entry.section) else {
            continue;
        };
        if block.get(entry.key).is_some() {
            block.remove(entry.key);
            taken.push(entry.dotted());
        }
        if block.as_map().is_some_and(<[_]>::is_empty) {
            layer.remove(entry.section);
        }
    }
    taken
}

pub fn validate(doc: &Value) -> Vec<Violation> {
    let mut out = Vec::new();
    check(schema(), doc, &mut Vec::new(), &mut out);
    out
}

/// `value` against `node`, its place `path`.
fn check(node: &Node, value: &Value, path: &mut Vec<String>, out: &mut Vec<Violation>) {
    match node {
        Node::Free => {}
        Node::Auth => check_auth(value, path, out),
        Node::EnvMap => check_env_map(value, path, out),
        Node::Str {
            choices,
            pattern,
            min_len,
        } => check_str(value, choices, *pattern, *min_len, path, out),
        Node::Int { min } => match value {
            Value::Scalar(text) if text.parse::<i64>().is_ok() => {
                let n: i64 = text.parse().unwrap_or(0);
                if let Some(min) = min.filter(|min| n < *min) {
                    out.push(Violation::Breaks {
                        path: dotted(path),
                        detail: format!("must be >= {min} but found {n}"),
                    });
                }
            }
            other => out.push(holds(path, other, "integer")),
        },
        Node::Array { items, unique } => check_array(items, *unique, value, path, out),
        Node::Object { props, extra } => check_object(node, props, extra, value, path, out),
        Node::Needs { required, node } => {
            check(node, value, path, out);
            if let Value::Map(entries) = value {
                for key in *required {
                    if !entries.iter().any(|(k, _)| k == key) {
                        out.push(Violation::Breaks {
                            path: dotted(path),
                            detail: format!("missing required property '{key}'"),
                        });
                    }
                }
            }
        }
    }
}

fn holds(path: &[String], value: &Value, expected: &str) -> Violation {
    Violation::Holds {
        path: dotted(path),
        holds: type_of(value).to_string(),
        expected: expected.to_string(),
    }
}

fn check_str(
    value: &Value,
    choices: &[&str],
    pattern: Option<Pat>,
    min_len: bool,
    path: &[String],
    out: &mut Vec<Violation>,
) {
    let Value::Scalar(text) = value else {
        out.push(holds(path, value, "string"));
        return;
    };
    if !choices.is_empty() && !choices.contains(&text.as_str()) {
        let list: Vec<String> = choices.iter().map(|c| format!("{c:?}")).collect();
        out.push(Violation::Breaks {
            path: dotted(path),
            detail: format!("value must be one of {}", list.join(", ")),
        });
    } else if let Some(p) = pattern.filter(|p| !p.matches(text)) {
        out.push(Violation::Breaks {
            path: dotted(path),
            detail: format!("does not match pattern '{}'", p.source()),
        });
    } else if min_len && text.is_empty() {
        out.push(Violation::Breaks {
            path: dotted(path),
            detail: "length must be >= 1, but got 0".to_string(),
        });
    }
}

fn check_array(
    items: &Node,
    unique: bool,
    value: &Value,
    path: &mut Vec<String>,
    out: &mut Vec<Violation>,
) {
    let Value::Seq(entries) = value else {
        out.push(holds(path, value, "array"));
        return;
    };
    for (i, entry) in entries.iter().enumerate() {
        path.push(i.to_string());
        check(items, entry, path, out);
        path.pop();
    }
    if unique {
        for (j, entry) in entries.iter().enumerate() {
            if let Some(i) = entries[..j].iter().position(|earlier| earlier == entry) {
                out.push(Violation::Breaks {
                    path: dotted(path),
                    detail: format!("items at index {i} and {j} are equal"),
                });
                break;
            }
        }
    }
}

fn check_object(
    node: &Node,
    props: &[(&'static str, Node)],
    extra: &Extra,
    value: &Value,
    path: &mut Vec<String>,
    out: &mut Vec<Violation>,
) {
    let Value::Map(entries) = value else {
        out.push(holds(path, value, "object"));
        return;
    };
    for (key, entry) in entries {
        let here = props.iter().find(|(k, _)| k == key).map(|(_, n)| n);
        path.push(key.clone());
        match (here, extra) {
            (Some(prop), _) => check(prop, entry, path, out),
            (None, Extra::Each(each)) => check(each, entry, path, out),
            (None, Extra::Any) => {}
            (None, Extra::Deny) => {
                path.pop();
                out.push(Violation::UnknownKey {
                    path: dotted(&push(path, key)),
                    site: site(path),
                    known: keys_of(node),
                });
                path.push(key.clone());
            }
        }
        path.pop();
    }
}

/// Where a key would have been legal, as the message names it.
fn site(path: &[String]) -> String {
    if path.is_empty() {
        "the top level".to_string()
    } else {
        format!("`{}`", dotted(path))
    }
}

/// The names a run owns and an `env` key may never be: every `CTXLOOM_*`.
/// The rest of the owned names (HOME, PATH, the tool homes) are judged at the
/// launch, from what the launch sets (ruling 78b), so no copy drifts here.
const RUNS_OWN_PREFIX: &str = "CTXLOOM_";

/// An `env` mapping of templates. A violation names the entry's path and why,
/// and never echoes a literal: a secret pasted as a value must not be shown.
fn check_env_map(value: &Value, path: &mut Vec<String>, out: &mut Vec<Violation>) {
    let Value::Map(entries) = value else {
        out.push(holds(path, value, "object"));
        return;
    };
    for (key, entry) in entries {
        path.push(key.clone());
        if !env_template::is_variable_name(key) {
            out.push(Violation::Breaks {
                path: dotted(path),
                detail: "is not an environment variable name".to_string(),
            });
        } else if key.starts_with(RUNS_OWN_PREFIX) {
            out.push(Violation::Breaks {
                path: dotted(path),
                detail: format!("names a {RUNS_OWN_PREFIX}* variable, which the run sets itself"),
            });
        }
        match entry {
            Value::Scalar(text) => {
                if let Err(why) = env_template::Template::parse(text) {
                    out.push(Violation::Breaks {
                        path: dotted(path),
                        detail: format!("is not a template: {why}"),
                    });
                }
            }
            other => out.push(holds(path, other, "string")),
        }
        path.pop();
    }
}

/// The dotted paths of `env` entries whose value is a literal that looks like
/// a secret (a random-looking token: `secret_mask`'s judgement), in document
/// order. A reference is never one; a project's config refuses them (it is
/// committed), the home's warns.
pub fn secret_literals(doc: &Value) -> Vec<String> {
    let mut found = Vec::new();
    for (section, label) in [("engines", "engines"), ("agents", "agents")] {
        let Some(Value::Map(blocks)) = doc.get(section) else {
            continue;
        };
        for (name, block) in blocks {
            let Some(Value::Map(entries)) = block.get("env") else {
                continue;
            };
            for (variable, template) in entries {
                let literal = template
                    .as_str()
                    .and_then(|text| env_template::Template::parse(text).ok())
                    .and_then(|t| t.literal_text());
                if literal.is_some_and(|text| secret_mask::mask(&text).changed()) {
                    found.push(format!("{label}.{name}.env.{variable}"));
                }
            }
        }
    }
    found
}

/// The dotted paths of `env` entries whose template reads a secret file
/// (`${file:PATH}`), in document order. A project's own config may name one
/// only once the user trusts the project.
pub fn file_sources(doc: &Value) -> Vec<String> {
    let mut found = Vec::new();
    for section in ["engines", "agents"] {
        let Some(Value::Map(blocks)) = doc.get(section) else {
            continue;
        };
        for (name, block) in blocks {
            let Some(Value::Map(entries)) = block.get("env") else {
                continue;
            };
            for (variable, template) in entries {
                let reads_file = template
                    .as_str()
                    .and_then(|text| env_template::Template::parse(text).ok())
                    .is_some_and(|t| !t.file_paths().is_empty());
                if reads_file {
                    found.push(format!("{section}.{name}.env.{variable}"));
                }
            }
        }
    }
    found
}

/// An `engines.<engine>.auth`, judged by the one reading of it. A refusal
/// names the key and never the text written there: a secret pasted where a
/// variable name belongs must not be echoed.
fn check_auth(value: &Value, path: &[String], out: &mut Vec<Violation>) {
    use crate::config::engines::{AuthError, AuthSource};
    let Err(why) = AuthSource::parse(value) else {
        return;
    };
    let (key, detail) = match why {
        AuthError::Shape => (
            None,
            "must be `none`, `login`, `token`, or a mapping of `env` and/or `file`",
        ),
        AuthError::UnknownKey { key } => {
            out.push(Violation::UnknownKey {
                path: dotted(&push(path, &key)),
                site: site(path),
                known: vec!["env".to_string(), "file".to_string()],
            });
            return;
        }
        AuthError::Empty => (None, "needs `env` (variable names) or `file`"),
        AuthError::NotAName { index } => {
            let at = push(&push(path, "env"), &index.to_string());
            out.push(Violation::Breaks {
                path: dotted(&at),
                detail: "is not an environment variable NAME (the source names a variable, never holds a credential)".to_string(),
            });
            return;
        }
        AuthError::EmptyFile => (Some("file"), "must not be empty"),
    };
    let at = key.map_or_else(|| path.to_vec(), |k| push(path, k));
    out.push(Violation::Breaks {
        path: dotted(&at),
        detail: detail.to_string(),
    });
}

/// Whether the schema describes `path` (a key, or a free-form label under a
/// map such as `agents.<name>.runtime`).
pub fn known_path(path: &[String]) -> bool {
    node_at(path).is_some()
}

/// Whether `value` is one the schema allows at `path`.
pub fn validate_at(path: &[String], value: &Value) -> Result<(), String> {
    let Some(node) = node_at(path) else {
        return Ok(());
    };
    let mut found = Vec::new();
    check(&node, value, &mut path.to_vec(), &mut found);
    match found.first() {
        None => Ok(()),
        Some(Violation::UnknownKey { path, .. }) => Err(format!("unknown key `{path}`")),
        Some(Violation::Holds {
            holds, expected, ..
        }) => Err(format!("holds a {holds}, expected {expected}")),
        Some(Violation::Breaks { detail, .. }) => Err(detail.clone()),
    }
}

/// The type of the scalars the schema puts at `path`, for output.
pub(crate) fn scalar_kind(path: &[String]) -> ScalarKind {
    match node_at(path).as_deref() {
        Some(Node::Int { .. }) => ScalarKind::Int,
        Some(Node::Free) => ScalarKind::Inferred,
        _ => ScalarKind::Str,
    }
}

/// How a scalar is printed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ScalarKind {
    Int,
    Str,
    /// Not in the schema: numbers and booleans read as what they look like.
    Inferred,
}

/// The keys of a mapping at `path` in the order its record lists them, then
/// the rest sorted; `None` for a position the schema lists nothing at.
pub(crate) fn field_order(path: &[String]) -> Vec<String> {
    match node_at(path).as_deref() {
        Some(Node::Object { props, .. }) => props.iter().map(|(k, _)| (*k).to_string()).collect(),
        _ => Vec::new(),
    }
}

/// The top-level keys, in the order a section is named: `config show nonsense`
/// lists them.
pub const SECTIONS: [&str; 20] = [
    "schema_version",
    "engines",
    "editor",
    "config",
    "sync",
    "agents",
    "infrastructure",
    "default_agent",
    "workspace",
    "runtime",
    "delegation",
    "shell_timeout",
    "isolation",
    "companions",
    "output",
    "ui",
    "session_reap_age",
    "session_purge_age",
    "session_transcript_retention",
    "non_tty_format",
];

#[cfg(test)]
#[path = "schema.test.rs"]
mod tests;
