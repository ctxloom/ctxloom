//! Gherkin features (S9, the surface half), run with cucumber-rs over the real
//! binary: Go ctxloom's own `.feature` text (revision f36e8dfb21, release/0.7;
//! each file's header names what was left out) with new Rust step definitions.
//!
//! plan supersedes Go, where a step differs:
//! - "the session index records harp ... on engine ...": a no-op. The engine
//!   whose codec reads the payload is the one `--engine` names (plan 8.4), not
//!   one looked up from the session index.
//! - "the project already has the bundle ...:" takes Go's inline bundle
//!   document and writes the tree this port reads (an envelope with inline
//!   items is refused by the tree reader).
//! - a skill's execute bit comes from its metadata's `executable:` (plan 8.2),
//!   not from the file's mode.
//! - the engines are the ones this port registers: `claude-code`, `mock`,
//!   `mock-launch`, `mock-lossy` and `mock-noskills`.

use std::fmt;
use std::path::{Path, PathBuf};

use cucumber::gherkin::Step;
use cucumber::{given, then, when};
use serde_json::Value;

use super::deps::git_in;
use super::gherkin_common::{common_steps, doc, Common, CommonWorld};
use super::library::{at, Project};
use super::surfaces::{additional_context, hook_lines};
use crate::tests::files;

const CONTEXT_MARKER: &str = "J000400-CONTEXT-MARKER-3f8a91";
const COMMAND_MARKER: &str = "J000400-COMMAND-BODY-MARKER-7c2d64";
const MCP_COMMAND: &str = "j000400-mcp-tool-9e1b52";
const HOOK_COMMAND: &str = "echo J000400-HOOK-COMMAND-4a6f18";
const HAND_AUTHORED: &str = "# Team conventions\n\n<!-- Alice wrote this by hand; ctxloom must never touch it -->\nJ000400-HAND-AUTHORED-MARKER-6d2e73: always use tabs, never spaces\n\n## House style\n\n- tabs, not spaces\n- no trailing whitespace\n";

/// Go's `steps_j000600_doctor.go`: the skill Alice authors.
const DOCTOR_SKILL: &str = "---\nname: ctxloom-doctor\ndescription: \"DOCTOR-SKILL-MARKER-7d4e21 - Validate a ctxloom setup: dependencies, agents, version currency, hooks and MCP; run before relying on isolation.\"\n---\n\n# ctxloom doctor\n\n## git-identity: required binaries on PATH\n\n## agents-resolve: agents resolve cleanly\n\n## version: version currency\n\n## hooks-registered: hooks and MCP\n";

/// Go's `steps_turn_transcript.go`: one prompt, one assistant message.
fn transcript(closing: &str) -> String {
    let text = Value::String(closing.to_string()).to_string();
    let user = r#"{"type":"user","isSidechain":false,"cwd":"/repo","sessionId":"s","version":"2.1.44","message":{"role":"user","content":[{"type":"text","text":"go"}]},"uuid":"u1","timestamp":"2026-08-22T10:00:00.000Z"}"#;
    let assistant = format!(
        r#"{{"type":"assistant","isSidechain":false,"cwd":"/repo","sessionId":"s","version":"2.1.44","message":{{"model":"m","id":"msg_1","type":"message","role":"assistant","content":[{{"type":"text","text":{text}}}],"stop_reason":"end_turn","usage":{{"input_tokens":1,"output_tokens":1}}}},"uuid":"a1","timestamp":"2026-08-22T10:00:02.000Z"}}"#
    );
    format!("{user}\n{assistant}\n")
}

#[derive(cucumber::World)]
#[world(init = Self::new)]
struct World {
    common: Common,
    /// The `-<engine>` target of a j000400 materialize.
    hand_authored: Option<(String, String)>,
    /// The engine and target of the last team materialize.
    team: Option<(String, String)>,
    /// The context the old engine's surface held before the switch (j002000).
    before: Option<String>,
    /// The team's bare origin and Bob's clone of it (j000700).
    origin: Option<PathBuf>,
    bob: Option<PathBuf>,
    /// The command Carol authored (j000700).
    command: String,
    /// What the onboarding scenarios keep (j000800).
    onboarding: onboarding::State,
    /// The git remotes the scenario seeds (search, deps), made on first use.
    remotes: Option<super::deps::Remotes>,
    /// The daemon a step started for the home (deps.feature's U4 rule),
    /// kept serving to the scenario's end.
    daemon: Option<std::process::Child>,
    /// What the CLI contract features' steps keep.
    cli: cli::State,
}

impl fmt::Debug for World {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "World")
    }
}

impl CommonWorld for World {
    fn common(&self) -> &Common {
        &self.common
    }

    fn common_mut(&mut self) -> &mut Common {
        &mut self.common
    }

    fn alice_runs(&mut self, step: &Step) {
        if onboarding::alice_starts(self, step) {
            return;
        }
        self.common.run_lines(&doc(step), "");
    }
}

impl World {
    fn new() -> World {
        World {
            common: Common::new(),
            hand_authored: None,
            team: None,
            before: None,
            origin: None,
            bob: None,
            command: String::new(),
            onboarding: onboarding::State::default(),
            remotes: None,
            daemon: None,
            cli: cli::State::default(),
        }
    }

    fn tree_has(&self, dir: &str, needle: &str) -> bool {
        self.common
            .project
            .tree(dir)
            .values()
            .any(|bytes| String::from_utf8_lossy(bytes).contains(needle))
    }
}

#[path = "gherkin_onboarding.test.rs"]
mod onboarding;

#[path = "gherkin_session_home.test.rs"]
mod session_home;

#[path = "gherkin_surfaces_cli.test.rs"]
mod cli;

// ------------------------------------------------------------------ given

/// Go's `a git remote "<name>" serving a ctxloom bundle`: a bare repository
/// whose `main` publishes the bundle `demo`, registered in the project.
#[given(expr = "a git remote {string} serving a ctxloom bundle")]
fn git_remote(w: &mut World, name: String) {
    let env: Vec<(&str, &str)> = w
        .common
        .env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    w.remotes
        .get_or_insert_with(super::deps::Remotes::new)
        .git_remote(&w.common.project, &env, &name);
}

/// A daemon serving for the scenario's home before the next command (step
/// 10 U4): `ctxloom daemon serve`, started with the scenario's environment
/// (so its `PATH` is never a later command's own), awaited until `daemon
/// status` names it. The project ends it with the scenario.
#[given("a ctxloom daemon is serving for this home")]
fn daemon_serving(w: &mut World) {
    let env: Vec<(&str, &str)> = w
        .common
        .env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    w.daemon = Some(
        w.common
            .project
            .start_with(&env, &["daemon", "serve", "--idle-seconds", "300"]),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let status = w
            .common
            .project
            .run_with(&env, &["daemon", "status", "--format", "json"]);
        assert_eq!(status.code, 0, "{}", status.said());
        if status.json()["daemons"][0].get("pid").is_some() {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the daemon never served"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Go's `the remote "<name>" advances its bundle`: version two, its fragment
/// rewritten.
#[given(expr = "the remote {string} advances its bundle")]
fn remote_advances(w: &mut World, name: String) {
    w.remotes
        .as_mut()
        .expect("a git remote was seeded")
        .advances(&name);
}

/// Go's `the profile "<profile>" draws on a bundle straight from an
/// unregistered git repository`.
#[given(
    expr = "the profile {string} draws on a bundle straight from an unregistered git repository"
)]
fn profile_unregistered(w: &mut World, profile: String) {
    w.remotes
        .get_or_insert_with(super::deps::Remotes::new)
        .profile_from_unregistered(&w.common.project, &profile);
}

/// Go's `a git remote "<name>" serving a bundle "<bundle>" whose profile
/// "<profile>" draws on bundle "<target>" of the remote "<other>"`.
#[given(
    expr = "a git remote {string} serving a bundle {string} whose profile {string} draws on bundle {string} of the remote {string}"
)]
fn git_remote_reaching(
    w: &mut World,
    name: String,
    bundle: String,
    profile: String,
    target: String,
    other: String,
) {
    let env: Vec<(&str, &str)> = w
        .common
        .env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    w.remotes
        .as_mut()
        .expect("a git remote was seeded")
        .git_remote_reaching(
            &w.common.project,
            &env,
            &name,
            (&bundle, &profile),
            (&target, &other),
        );
}

/// Go's `the remote "<name>" changes fragment "<fragment>" to "<content>"`.
#[given(expr = "the remote {string} changes fragment {string} to {string}")]
fn remote_changes_fragment(w: &mut World, name: String, fragment: String, content: String) {
    w.remotes
        .as_mut()
        .expect("a git remote was seeded")
        .changes_fragment(&name, &fragment, &content);
}

/// No object of the array at `path` has `key` as `value`'s text; an array
/// proto3 JSON leaves out (it is empty) holds none.
#[then(expr = "the JSON output array {string} contains no object whose {string} is {string}")]
fn array_lacks(w: &mut World, path: String, key: String, value: String) {
    let doc = w.common.json();
    let found = super::library::at(&doc, &path)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .any(|o| match &o[&key] {
            serde_json::Value::String(s) => *s == value,
            serde_json::Value::Null => false,
            other => serde_json::to_string(other).is_ok_and(|text| text == value),
        });
    assert!(!found, "an object with {key}={value}: {doc}");
}

#[given(expr = "the session harp is {string}")]
fn session_harp(w: &mut World, name: String) {
    w.common.env.push((
        "CTXLOOM_SESSION".to_string(),
        format!("projects/amber-quiet-heron/sessions/{name}"),
    ));
}

#[given(expr = "the session index records harp {string} on engine {string}")]
fn index_records(_w: &mut World, _harp: String, _engine: String) {
    // plan 8.4: `--engine` names the codec; nothing is looked up.
}

/// Go's inline bundle document, as the tree this port reads: the envelope, a
/// hook per entry (its `order:` in a sidecar), a fragment or command per
/// entry (its fields its front matter), a server per `mcp:` entry, a skill's
/// tags in its metadata.
#[given(expr = "the project already has the bundle {string}:")]
fn project_bundle(w: &mut World, step: &Step, name: String) {
    let parsed = angzarr_yaml::parse(&doc(step)).expect("a bundle document");
    let root = format!(".ctxloom/content/bundles/v2/{name}");
    let text = |key: &str| {
        parsed
            .get(key)
            .and_then(angzarr_yaml::Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let version = if text("version").is_empty() {
        "1.0.0".to_string()
    } else {
        text("version")
    };
    let mut envelope = format!("schema_version: 4\nversion: {version}\n");
    if !text("description").is_empty() {
        envelope.push_str(&format!("description: {}\n", text("description")));
    }
    w.common
        .project
        .write(&format!("{root}/bundle.yaml"), &envelope);
    for (event, hooks) in parsed
        .get("hooks")
        .and_then(angzarr_yaml::Value::as_map)
        .unwrap_or_default()
    {
        for (i, hook) in hooks.as_seq().unwrap_or_default().iter().enumerate() {
            let field = |k: &str| {
                hook.get(k)
                    .and_then(angzarr_yaml::Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            w.common.project.write(
                &format!("{root}/hooks/{event}/h{i}.yaml"),
                &format!("type: {}\ncommand: {}\n", field("type"), field("command")),
            );
            if !field("order").is_empty() {
                w.common.project.write(
                    &format!("{root}/hooks/{event}/.h{i}.meta.yaml"),
                    &format!("order: {}\n", field("order")),
                );
            }
        }
    }
    // A fragment or a command is its one file, its `content` the body and
    // every other field its front matter.
    for (key, dir) in [("fragments", "fragments"), ("commands", "prompts")] {
        for (item, body) in parsed
            .get(key)
            .and_then(angzarr_yaml::Value::as_map)
            .unwrap_or_default()
        {
            let fields = body.as_map().unwrap_or_default();
            let content = fields
                .iter()
                .find(|(k, _)| k == "content")
                .and_then(|(_, v)| v.as_str())
                .unwrap_or_default();
            let front: Vec<(String, angzarr_yaml::Value)> = fields
                .iter()
                .filter(|(k, _)| k != "content")
                .cloned()
                .collect();
            let text = if front.is_empty() {
                format!("{content}\n")
            } else {
                let front = angzarr_yaml::write(&angzarr_yaml::Value::Map(front), usize::MAX);
                format!("---\n{front}---\n{content}\n")
            };
            w.common
                .project
                .write(&format!("{root}/{dir}/{item}.md"), &text);
        }
    }
    // A server is its one file, `mcp/<name>.yaml` (owner T27), its fields
    // as Go's inline entry gave them.
    for (server, body) in parsed
        .get("mcp")
        .and_then(angzarr_yaml::Value::as_map)
        .unwrap_or_default()
    {
        w.common.project.write(
            &format!("{root}/mcp/{server}.yaml"),
            &angzarr_yaml::write(body, usize::MAX),
        );
    }
    for (skill, body) in parsed
        .get("skills")
        .and_then(angzarr_yaml::Value::as_map)
        .unwrap_or_default()
    {
        let tags: Vec<String> = body
            .get("tags")
            .and_then(angzarr_yaml::Value::as_seq)
            .unwrap_or_default()
            .iter()
            .filter_map(|t| t.as_str().map(str::to_string))
            .collect();
        w.common.project.write(
            &format!("{root}/skills/{skill}/.meta.yaml"),
            &format!("tags:\n  - {}\n", tags.join("\n  - ")),
        );
    }
}

#[given(expr = "a {string} transcript at {string} whose turn ends with:")]
fn transcript_at(w: &mut World, step: &Step, _engine: String, rel: String) {
    w.common.project.write(&rel, &transcript(&doc(step)));
}

#[given(expr = "Carol's team profile carries a shared fragment, command, MCP server, and hook")]
fn team(w: &mut World) {
    let project = Project::initialized();
    let root = ".ctxloom/content/bundles/v2/team";
    project.write(
        &format!("{root}/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\ndescription: J000400 shared team bundle\n",
    );
    project.write(
        &format!("{root}/fragments/onboarding-context.md"),
        CONTEXT_MARKER,
    );
    project.write(
        &format!("{root}/prompts/onboarding.md"),
        &format!("---\ndescription: J000400 onboarding command\n---\n{COMMAND_MARKER}"),
    );
    project.write(
        &format!("{root}/mcp/toolserver.yaml"),
        &format!("command: {MCP_COMMAND}\nargs:\n  - \"--flag\"\n"),
    );
    project.write(
        &format!("{root}/hooks/session_start/team-hook.yaml"),
        &format!("type: command\ncommand: {HOOK_COMMAND:?}\n"),
    );
    project.profile("team", "team");
    w.common.project = project;
}

#[given(expr = "Alice's team already hand-authored {word} for {word} with their own conventions")]
fn hand_authored(w: &mut World, file: String, engine: String) {
    w.common
        .project
        .write(&format!("out-{engine}/{file}"), HAND_AUTHORED);
    w.hand_authored = Some((engine, file));
}

#[given(expr = "Alice's project has a directory-form bundle {string}")]
fn directory_bundle(w: &mut World, name: String) {
    w.common.project = Project::initialized();
    w.common.project.write(
        &format!(".ctxloom/content/bundles/v2/{name}/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
}

/// The listing has skill `skill` of bundle `bundle`: in json an entry named
/// `<bundle>/<skill>` whose `source` is the bundle, in text its
/// `- <bundle>/<skill>` line.
#[then(expr = "the skill list output includes {string} from bundle {string}")]
fn skill_listed(w: &mut World, skill: String, bundle: String) {
    let ran = w.common.ran();
    let name = format!("{bundle}/{skill}");
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(&ran.stdout) else {
        ran.contains(&format!("- {name}"));
        return;
    };
    // OD-40: `ListSkillsResponse`, each skill named below its bundle.
    let suffix = format!("/bundles/{bundle}/skills/{skill}");
    let listed = doc["skills"].as_array().is_some_and(|skills| {
        skills
            .iter()
            .any(|s| s["name"].as_str().is_some_and(|n| n.ends_with(&suffix)))
    });
    assert!(listed, "no skill {name} of bundle {bundle}: {}", ran.said());
}

#[given(expr = "Alice starts a ctxloom-doctor skill in {string} described as {string}")]
fn start_skill(w: &mut World, bundle: String, described: String) {
    w.common.run_lines(
        &format!("ctxloom bundle skill create {bundle} ctxloom-doctor -d {described}"),
        "",
    );
    w.ran().succeeds();
}

fn skill_dir(reference: &str) -> String {
    let (bundle, rest) = reference.split_once('#').expect("a skill reference");
    let name = rest.trim_start_matches("skills/");
    format!(".ctxloom/content/bundles/v2/{bundle}/skills/{name}")
}

#[given(expr = "Alice authors the ctxloom-doctor skill's full body in {string}")]
fn author_skill(w: &mut World, reference: String) {
    w.common
        .project
        .write(&format!("{}/SKILL.md", skill_dir(&reference)), DOCTOR_SKILL);
}

#[given(
    regex = r#"^Alice adds an executable scripts/run.sh carrying the marker "([^"]*)" to the skill "([^"]*)"$"#
)]
fn add_script(w: &mut World, marker: String, reference: String) {
    let dir = skill_dir(&reference);
    w.common.project.write(
        &format!("{dir}/scripts/run.sh"),
        &format!("#!/bin/sh\necho {marker}\n"),
    );
    // The skill's metadata, inside its directory (owner T27); a new
    // skill's is the empty mapping, which a key replaces.
    let meta = format!("{dir}/.meta.yaml");
    let held = w.common.project.read(&meta).unwrap_or_default();
    let held = if held.trim() == "{}" {
        String::new()
    } else {
        held
    };
    w.common
        .project
        .write(&meta, &format!("{held}executable:\n  - scripts/run.sh\n"));
}

/// Go's `a companion "ctxloom-companion-<name>" shipping a "<event>" hook is
/// on PATH`: the stub companion's program on the `PATH`, answering a
/// loadout with one hook on `event`. A companion is registered by name in
/// this port (OD-10), so it is added too, as Alice would add it.
#[given(
    regex = r#"^a companion "ctxloom-companion-([^"]+)" shipping a "([^"]+)" hook is on PATH$"#
)]
fn companion_with_hook(w: &mut World, name: String, event: String) {
    let loadout = format!(
        "run:\n  version: 1.0.0\n  hooks:\n    {event}:\n      - command: echo COMPANION-HOOK-{name}\n        type: command\n"
    );
    let dir = w.scratch().join("companion-hooks");
    let stub = crate::tests::companion_stub::Stub::install(&dir, &name, &loadout);
    w.common.project.put_on_path(stub.bin());
    let args = stub.add_args(&name);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    w.common.project.run(&args).succeeds();
}

/// A second directory-form bundle beside the project's first (Go's `a
/// directory-form bundle "landed" exists`): the project stays as it is.
#[given(expr = "a directory-form bundle {string} exists")]
fn another_directory_bundle(w: &mut World, name: String) {
    w.common.project.write(
        &format!(".ctxloom/content/bundles/v2/{name}/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
}

/// Every file of the landed skill is the authored one's, byte for byte, and
/// none is missing or added; the modes travel by the metadata, the ONLY word
/// on a file's executability: the landed skill's declares what the
/// authored one's does.
#[then(
    expr = "the imported files under {string} match the originally-authored {string}, byte for byte"
)]
fn imported_match(w: &mut World, landed: String, authored: String) {
    let (landed_dir, authored_dir) = (skill_dir(&landed), skill_dir(&authored));
    let got = w.common.project.tree(&landed_dir);
    let want = w.common.project.tree(&authored_dir);
    assert!(
        !want.is_empty(),
        "nothing was authored under {authored_dir}"
    );
    assert_eq!(
        got.keys().collect::<Vec<_>>(),
        want.keys().collect::<Vec<_>>(),
        "the imported skill's files are not the authored ones: {}",
        w.ran().said()
    );
    for (rel, bytes) in &want {
        assert!(got.get(rel) == Some(bytes), "{rel} differs once imported");
    }
    let meta = |dir: &str| format!("{dir}/.meta.yaml");
    let declared = |dir: &str| {
        let text = w.common.project.read(&meta(dir)).unwrap_or_default();
        // The metadata's `executable:` list, one `  - <path>` line each.
        let mut listed: Vec<String> = text
            .lines()
            .skip_while(|l| l.trim_end() != "executable:")
            .skip(1)
            .map_while(|l| l.trim().strip_prefix("- "))
            .map(|p| p.trim_matches('"').to_string())
            .collect();
        listed.sort();
        listed
    };
    assert_eq!(
        declared(&landed_dir),
        declared(&authored_dir),
        "the imported skill does not declare the authored one's executables"
    );
    assert!(
        declared(&landed_dir).contains(&"scripts/run.sh".to_string()),
        "the imported skill declares no scripts/run.sh executable"
    );
}

#[given(expr = "profile {string} curates skill {string}")]
fn curate(w: &mut World, name: String, reference: String) {
    let rel = format!(".ctxloom/content/bundles/v2/project/profiles/{name}.yaml");
    let held = w.common.project.read(&rel).expect("the profile");
    w.common
        .project
        .write(&rel, &format!("{held}skills:\n  - {reference}\n"));
}

// ------------------------------------------------------------------- when

#[when(regex = r"^Alice materializes the team profile for (\S+)$")]
fn materialize_team(w: &mut World, engine: String) {
    let target = format!("out-{engine}");
    w.common.run_lines(
        &format!("ctxloom project materialize team --to {target} --engine {engine}"),
        "",
    );
    w.ran().succeeds();
    w.team = Some((engine, target));
}

#[when(regex = r#"^Carol materializes the "([^"]*)" profile for (\S+)$"#)]
fn materialize_profile(w: &mut World, profile: String, engine: String) {
    let target = format!("out-{engine}");
    w.common.run_lines(
        &format!("ctxloom project materialize {profile} --to {target} --engine {engine}"),
        "",
    );
    w.ran().succeeds();
    w.team = Some((engine, target));
}

// ------------------------------------------------------------------- then

/// A pattern of `\A`, `\z`, `\n`, `\n?`, `\s+`, `[\s\S]*` and literal text,
/// led by `(?s)` (its `.*` then any text, `[\s\S]*`) or `(?m)^` (starting at
/// a line's start), which is all Go's scenarios use.
fn matches(pattern: &str, text: &str) -> bool {
    fn go(p: &str, t: &str, at_start: bool) -> bool {
        if let Some(rest) = p.strip_prefix("\\s+") {
            let spaces = t.len() - t.trim_start().len();
            return (1..=spaces)
                .filter(|i| t.is_char_boundary(*i))
                .any(|i| go(rest, &t[i..], false));
        }
        if let Some(rest) = p.strip_prefix("\\A") {
            return at_start && go(rest, t, at_start);
        }
        if p == "\\z" {
            return t.is_empty();
        }
        if let Some(rest) = p.strip_prefix("[\\s\\S]*") {
            return (0..=t.len())
                .filter(|i| t.is_char_boundary(*i))
                .any(|i| go(rest, &t[i..], false));
        }
        if let Some(rest) = p.strip_prefix("\\n?") {
            return t.strip_prefix('\n').is_some_and(|t| go(rest, t, false)) || go(rest, t, false);
        }
        if let Some(rest) = p.strip_prefix("\\n") {
            return t.strip_prefix('\n').is_some_and(|t| go(rest, t, false));
        }
        match (p.chars().next(), t.chars().next()) {
            (None, _) => true,
            (Some(a), Some(b)) if a == b => go(&p[a.len_utf8()..], &t[b.len_utf8()..], false),
            _ => false,
        }
    }
    if let Some(rest) = pattern.strip_prefix("(?s)") {
        return matches(&rest.replace(".*", "[\\s\\S]*"), text);
    }
    if let Some(rest) = pattern.strip_prefix("(?m)^") {
        return (0..=text.len())
            .filter(|i| *i == 0 || text.as_bytes()[i - 1] == b'\n')
            .any(|i| go(rest, &text[i..], false));
    }
    // An unanchored pattern may start anywhere.
    if pattern.starts_with("\\A") {
        go(pattern, text, true)
    } else {
        (0..=text.len())
            .filter(|i| text.is_char_boundary(*i))
            .any(|i| go(pattern, &text[i..], false))
    }
}

/// "No such content" is said, never answered with no output: in text the
/// words, in json an answer whose count is 0 and whose lists are empty.
/// An empty collection said: in text the words, in json nothing (or an
/// empty list) at `path`.
#[then("the search said, in so many words, that nothing matched")]
fn search_said_nothing(w: &mut World) {
    let ran = w.ran().succeeds();
    if w.common.text_asked() {
        ran.contains("No results found");
        return;
    }
    // proto3 JSON (OD-40) leaves a zero count and an empty list out.
    let doc = ran.json();
    assert!(super::library::holds(&doc, "count", "0").is_ok(), "{doc}");
    for side in ["local", "remote"] {
        assert_eq!(super::library::entries(&doc, side), 0, "{side}: {doc}");
    }
}

#[then(expr = "the output matches {string}")]
fn output_matches(w: &mut World, pattern: String) {
    assert!(
        matches(&pattern, &w.ran().output()),
        "{pattern}: {}",
        w.ran().said()
    );
}

#[then(expr = "the file {string} matches {string}")]
fn file_matches(w: &mut World, rel: String, pattern: String) {
    let held = w.common.project.read(&rel).expect("a file");
    assert!(matches(&pattern, &held), "{rel}: {held:?}");
}

#[then(expr = "the file {string} registers a SessionStart hook whose command contains {string}")]
fn registers_hook(w: &mut World, rel: String, text: String) {
    assert!(
        w.common.project.registers_hook(&rel, "SessionStart", &text),
        "{rel}"
    );
}

#[then(expr = "the file {string} registers no SessionStart hook whose command contains {string}")]
fn registers_no_hook(w: &mut World, rel: String, text: String) {
    assert!(
        !w.common.project.registers_hook(&rel, "SessionStart", &text),
        "{rel}"
    );
}

#[then(expr = "the file {string} registers no MCP server named {string}")]
fn registers_no_mcp(w: &mut World, rel: String, name: String) {
    assert!(
        !w.common.project.registers_mcp(&rel, "mcpServers", &name),
        "{rel}"
    );
}

#[then(expr = "the JSON output array {string} contains an object whose {string} is {string}")]
fn array_has(w: &mut World, path: String, key: String, value: String) {
    let doc = w.json();
    let array = at(&doc, &path)
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("no array at {path}: {doc}"));
    assert!(array.iter().any(|o| o[&key] == value.as_str()), "{doc}");
}

#[then(expr = "every object in the JSON output array {string} has a non-empty {string}")]
fn every_non_empty(w: &mut World, path: String, key: String) {
    let doc = w.json();
    let array = at(&doc, &path)
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("no array at {path}: {doc}"));
    assert!(array
        .iter()
        .all(|o| o[&key].as_str().is_some_and(|s| !s.is_empty())));
}

#[then(expr = "the hook's additionalContext contains {string}")]
fn context_contains(w: &mut World, text: String) {
    let context = additional_context(w.ran());
    assert!(context.contains(&text), "{}", w.ran().said());
}

#[then("the hook's additionalContext is empty")]
fn context_empty(w: &mut World) {
    assert_eq!(additional_context(w.ran()), "", "{}", w.ran().said());
}

// j000400

fn team_target(w: &World, engine: &str) -> String {
    match &w.team {
        Some((e, target)) if e == engine => target.clone(),
        _ => format!("out-{engine}"),
    }
}

#[then(
    regex = r"^the materialized (\S+) context carries the shared fragment's marker, in its own native shape$"
)]
fn team_context(w: &mut World, engine: String) {
    let file = if engine == "claude-code" {
        "CLAUDE.md"
    } else {
        "MOCK_CONTEXT.md"
    };
    let target = team_target(w, &engine);
    w.common
        .project
        .file_contains(&format!("{target}/{file}"), CONTEXT_MARKER);
}

#[then(
    regex = r"^the materialized (\S+) MCP configuration carries the shared server's command, in its own native shape$"
)]
fn team_mcp(w: &mut World, engine: String) {
    let target = team_target(w, &engine);
    let mcp = w.common.project.json_file(&format!("{target}/.mcp.json"));
    assert_eq!(mcp["mcpServers"]["toolserver"]["command"], MCP_COMMAND);
}

#[then(
    regex = r"^the materialized (\S+) MCP configuration registers no server under ctxloom's own name$"
)]
fn team_mcp_no_ctxloom(w: &mut World, engine: String) {
    let target = team_target(w, &engine);
    let mcp = w.common.project.json_file(&format!("{target}/.mcp.json"));
    let servers = mcp["mcpServers"]
        .as_object()
        .unwrap_or_else(|| panic!("{engine}: no mcpServers table: {mcp}"));
    assert!(!servers.contains_key("ctxloom"), "{engine}: {mcp}");
}

#[then(
    regex = r"^the materialized (\S+) hook configuration carries the shared hook's command, in its own native shape$"
)]
fn team_hook(w: &mut World, engine: String) {
    let target = team_target(w, &engine);
    let doc = w
        .common
        .project
        .json_file(&format!("{target}/.claude/settings.json"));
    assert!(
        hook_lines(&doc, "SessionStart")
            .iter()
            .any(|l| l.contains(HOOK_COMMAND)),
        "{doc}"
    );
}

#[then(
    regex = r"^the materialized (\S+) command file carries the shared command's body, in its own native shape$"
)]
fn team_command(w: &mut World, engine: String) {
    let target = team_target(w, &engine);
    w.common.project.file_contains(
        &format!("{target}/.claude/commands/team-onboarding.md"),
        COMMAND_MARKER,
    );
}

#[then(
    regex = r"^no (\S+) surface anywhere in the materialized tree carries the shared (hook's command|MCP server's command|command's body)$"
)]
fn nowhere(w: &mut World, engine: String, what: String) {
    let needle = match what.as_str() {
        "hook's command" => HOOK_COMMAND,
        "MCP server's command" => MCP_COMMAND,
        _ => COMMAND_MARKER,
    };
    assert!(
        !w.tree_has(&format!("out-{engine}"), needle),
        "{engine}: {what}"
    );
}

#[then(regex = r"^the materialize report names each surface (\S+) does not carry, with a reason$")]
fn report_names(w: &mut World, engine: String) {
    if w.common.text_asked() {
        // Go's text arm: the report says "NOT carried" and names each surface.
        let said = w.ran().output();
        assert!(said.contains("NOT carried"), "{engine}: {said}");
        for surface in ["mcp", "hooks", "commands"] {
            assert!(said.contains(surface), "{surface}: {said}");
        }
        return;
    }
    let doc = w.json();
    let carried = doc["engines"][0]["not_carried"].to_string();
    for surface in ["mcp", "hooks", "commands"] {
        assert!(carried.contains(surface), "{surface}: {carried}");
    }
    assert!(carried.contains("reason"), "{carried}");
}

#[then(regex = r"^the materialize report names the hook it could not deliver to (\S+)$")]
fn report_names_hook(w: &mut World, engine: String) {
    let said = w.ran().output();
    assert!(
        said.to_lowercase().contains("hook"),
        "the {engine} materialize report never mentions hooks at all: {said}"
    );
    if engine == "mock-lossy" {
        // Go's materialize_loss_report_test.go: the line says WHICH hook and WHY.
        assert!(
            said.contains("mock-lossy has no native session_start event"),
            "the {engine} report names the hook but not why: {said}"
        );
    }
}

#[then(regex = r"^(\S+) still carries Alice's hand-authored conventions, byte-for-byte$")]
fn hand_authored_kept(w: &mut World, file: String) {
    let (engine, _) = w.hand_authored.clone().expect("a hand-authored file");
    let held = w
        .common
        .project
        .read(&format!("out-{engine}/{file}"))
        .expect("the file");
    let authored = HAND_AUTHORED.trim_end_matches('\n');
    assert!(held.starts_with(authored), "{file}: {held:?}");
    assert!(
        !held[authored.len()..].trim().is_empty(),
        "nothing alongside"
    );
}

// j000600

#[then(expr = "the claude-code skill surface carries the doctor skill's marker {string}")]
fn skill_marker(w: &mut World, marker: String) {
    w.common.project.file_contains(
        "out-claude-code/.claude/skills/ctxloom-doctor/SKILL.md",
        &marker,
    );
}

#[then(expr = "{string} is executable")]
fn is_executable(w: &mut World, rel: String) {
    // A host that keeps no execute bit skips the scenario, named.
    if os::host().flavor() != os::Flavor::Unix {
        panic!(
            "{}an execute bit on disk: Windows keeps none",
            files::UNSUPPORTED
        );
    }
    assert!(w.common.project.is_executable(&rel), "{rel}");
}

#[then(expr = "{string} does not exist")]
fn does_not_exist(w: &mut World, rel: String) {
    assert!(!w.common.project.exists(&rel), "{rel} exists");
}

#[then(expr = "{string} carries the marker {string}")]
fn carries_marker(w: &mut World, rel: String, marker: String) {
    w.common.project.file_contains(&rel, &marker);
}

// ------------------------------------------------- j002000: engine switch day

/// Go's `j002000Marker`: the team's guidance.
const J002000_MARKER: &str = "J002000-TEAM-GUIDANCE-MARKER";

/// Go's `j002000Setup`: a project declaring both engines (the new one is
/// `mock-lossy`, as in Go), an agent `dev` bound
/// to the old one, and the team's guidance composed into the profile it names.
#[given("Alice's team has standardised on one engine and is moving to another")]
fn j002000_setup(w: &mut World) {
    w.common.project = Project::initialized();
    w.common.project.write(
        ".ctxloom/config.yaml",
        "schema_version: 9\nagents:\n  dev:\n    engine: claude-code\n    profiles:\n      - default\ndefault_agent: dev\n",
    );
    let root = ".ctxloom/content/bundles/v2/house";
    w.common.project.write(
        &format!("{root}/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    );
    w.common.project.write(
        &format!("{root}/fragments/house-guidance.md"),
        J002000_MARKER,
    );
    w.common.project.write(
        &format!("{root}/hooks/session_end/h0.yaml"),
        "type: command\ncommand: echo j002000-session-end\n",
    );
    // Go's scaffold: a seed bundle and a "default" profile including it.
    w.common.run_lines(
        "ctxloom bundle create seed -d \"J000200 seed bundle\"\nctxloom profile create default --add-bundle seed -d \"J000200 default profile\"\nctxloom profile edit default --add-bundle house",
        "",
    );
    w.ran().succeeds();
}

const J002000_AGENT: &str = "dev";
const J002000_OLD: &str = "claude-code";
const J002000_NEW: &str = "mock-lossy";

/// Go's `j002000Materialize`: the default profile materialized for `engine`,
/// and the bytes of the context file that engine reads.
fn j002000_materialize(w: &mut World, engine: &str) -> String {
    let target = format!("out-{engine}");
    w.common.run_lines(
        &format!("ctxloom project materialize default --to {target} --engine {engine}"),
        "",
    );
    w.ran().succeeds();
    let file = if engine == J002000_OLD {
        "CLAUDE.md"
    } else {
        "MOCK_CONTEXT.md"
    };
    w.common
        .project
        .read(&format!("{target}/{file}"))
        .unwrap_or_else(|| {
            panic!(
                "materializing for {engine} wrote no {file}: {}",
                w.ran().said()
            )
        })
}

#[given("the team's guidance reaches the old engine's own surface")]
fn j002000_before(w: &mut World) {
    let body = j002000_materialize(w, J002000_OLD);
    assert!(
        body.contains(J002000_MARKER),
        "the {J002000_OLD} surface does not carry the team's guidance before the switch: {body}"
    );
    w.before = Some(body);
}

/// The swap, confirmed: the new engine cannot carry the session-end hook the
/// old one did, so the edit is a preview without `--yes`.
#[when("Alice swaps the engine under the binding")]
fn j002000_swap(w: &mut World) {
    w.common.run_lines(
        &format!("ctxloom agent edit {J002000_AGENT} --engine {J002000_NEW} --yes"),
        "",
    );
}

#[then("the binding on disk names the new engine, and so does what ctxloom reports")]
fn j002000_bound(w: &mut World) {
    let config = w
        .common
        .project
        .read(".ctxloom/config.yaml")
        .expect("config.yaml");
    let recorded = config
        .lines()
        .skip_while(|l| l.trim() != format!("{J002000_AGENT}:"))
        .skip(1)
        .find_map(|l| {
            l.trim()
                .strip_prefix("engine:")
                .map(|v| v.trim().to_string())
        })
        .unwrap_or_else(|| panic!("config.yaml records no engine for {J002000_AGENT}: {config}"));
    assert_eq!(
        recorded,
        J002000_NEW,
        "config.yaml still binds the agent after the swap: {}",
        w.ran().said()
    );
    w.common
        .run_lines(&format!("ctxloom agent show {J002000_AGENT}"), "");
    w.ran().succeeds();
    assert!(
        w.ran().stdout.contains(J002000_NEW),
        "`agent show` does not name {J002000_NEW} after the swap: {}",
        w.ran().stdout
    );
}

#[then("the same guidance reaches the new engine's own surface, unchanged")]
fn j002000_after(w: &mut World) {
    let after = j002000_materialize(w, J002000_NEW);
    assert!(
        after.contains(J002000_MARKER),
        "the {J002000_NEW} surface does not carry the team's guidance after the switch: {after}"
    );
    let before = w.before.clone().expect("no before-state was captured");
    assert_eq!(
        before.trim(),
        after.trim(),
        "the composed context differs across the switch"
    );
}

/// Go's `ctxloom refuses and names the engines it knows`.
#[then("ctxloom refuses and names the engines it knows")]
fn refuses_naming_engines(w: &mut World) {
    let ran = w.ran();
    ran.fails();
    let said = ran.said();
    assert!(
        said.contains("mock") || said.contains("claude-code"),
        "ctxloom refused without naming any engine it knows: {said}"
    );
}

// ------------------------------------------ j000700: a team lead shares a command

const J000700_BUNDLE: &str = "team-standards";
const J000700_PROFILE: &str = "default";
/// Go's `j000700CommandMarkerV1`/`V2`: the command before and after the edit.
const J000700_V1: &str = "J000700-CONVENTIONAL-COMMITS-V1-USE-IMPERATIVE-MOOD-IN-THE-SUBJECT-LINE";
const J000700_V2: &str = "J000700-CONVENTIONAL-COMMITS-V2-INCLUDE-A-SCOPE-IN-THE-SUBJECT-LINE";

impl World {
    /// The directory beside the project and home that the scenario's own
    /// repositories live in.
    fn scratch(&self) -> PathBuf {
        self.common
            .project
            .dir()
            .parent()
            .expect("the project has a parent")
            .to_path_buf()
    }

    fn bob_dir(&self) -> &Path {
        self.bob.as_deref().expect("Bob has not pulled the project")
    }

    /// `ctxloom args` in Bob's checkout, which must succeed.
    fn run_bob(&self, args: &[&str]) {
        let ran = self.common.project.run_in(self.bob_dir(), args);
        assert_eq!(
            ran.code,
            0,
            "{args:?} failed in Bob's checkout: {}",
            ran.said()
        );
    }

    /// Go's `findBobCommandFile`: the text of the materialized command file
    /// backing the command (its exact basename is the engine's own business).
    fn bob_command_file(&self) -> String {
        let dir = self.bob_dir().join("out/.claude/commands");
        let name = if self.command.is_empty() {
            "conventional-commits"
        } else {
            &self.command
        };
        let found = files::children(&dir)
            .into_iter()
            .find(|p| {
                let file = p.file_name().expect("a name").to_string_lossy();
                file.contains(name) && file.ends_with(".md")
            })
            .unwrap_or_else(|| {
                panic!(
                    "no materialized command file for {name} under {}",
                    dir.display()
                )
            });
        files::read(found).expect("a readable command file")
    }
}

/// Go's `j000700SetupTeamProject`: Carol's checkout on `main`, the team
/// bundle and its default profile created by the CLI, committed, and pushed
/// to a bare origin both Carol and Bob use.
#[given("Carol is working in the team's project")]
fn j000700_project(w: &mut World) {
    w.common.project = Project::initialized();
    let project = w.common.project.dir().to_path_buf();
    git_in(&project, &["init", "-q", "-b", "main"]);
    w.common.run_lines(
        &format!(
            "ctxloom bundle create {J000700_BUNDLE} -d \"Team standards\"\nctxloom profile create {J000700_PROFILE} --add-bundle {J000700_BUNDLE} -d \"Team default profile\""
        ),
        "",
    );
    w.ran().succeeds();
    git_in(&project, &["add", "-A"]);
    git_in(
        &project,
        &["commit", "-q", "-m", "initial ctxloom project scaffold"],
    );
    let origin = w.scratch().join("origin/team.git");
    files::mkdirs(origin.parent().expect("a parent"));
    git_in(
        origin.parent().expect("a parent"),
        &["init", "-q", "--bare", "-b", "main", "team.git"],
    );
    git_in(
        &project,
        &["remote", "add", "origin", origin.to_str().expect("utf-8")],
    );
    git_in(&project, &["push", "-q", "-u", "origin", "main"]);
    w.origin = Some(origin);
}

/// Go's `j000700AuthorCommand`: the bundle's one command, written whole, so
/// an edit replaces the content rather than adding to it.
fn j000700_author(w: &mut World, name: &str, marker: &str) {
    w.command = name.to_string();
    w.common.project.write(
        &format!(".ctxloom/content/bundles/v2/{J000700_BUNDLE}/prompts/{name}.md"),
        &format!("---\ndescription: {name}\n---\n{marker}\n"),
    );
}

#[when(regex = r#"^Carol authors a "([^"]*)" command$"#)]
fn j000700_authors(w: &mut World, name: String) {
    j000700_author(w, &name, J000700_V1);
}

fn j000700_commit(w: &mut World, message: &str) {
    let project = w.common.project.dir().to_path_buf();
    git_in(&project, &["add", "-A"]);
    git_in(&project, &["commit", "-q", "-m", message]);
    git_in(&project, &["push", "-q", "origin", "main"]);
}

#[when("she commits it to the project")]
fn j000700_commits(w: &mut World) {
    j000700_commit(w, "author the command");
}

/// Go's `j000700BobPull`: the first pull clones the origin into Bob's own
/// directory, each later one is a real `git pull` in that checkout.
fn j000700_pull(w: &mut World) {
    let origin = w.origin.clone().expect("the team project was set up");
    match w.bob.clone() {
        None => {
            let scratch = w.scratch();
            git_in(
                &scratch,
                &[
                    "clone",
                    "-q",
                    origin.to_str().expect("utf-8"),
                    "bob-project",
                ],
            );
            w.bob = Some(scratch.join("bob-project"));
        }
        Some(bob) => {
            git_in(&bob, &["pull", "-q", "origin", "main"]);
        }
    }
}

#[when("Bob pulls the project")]
fn j000700_bob_pulls(w: &mut World) {
    j000700_pull(w);
}

#[then("Bob's assistant can invoke the conventional-commits command")]
fn j000700_can_invoke(w: &mut World) {
    w.run_bob(&[
        "project",
        "materialize",
        J000700_PROFILE,
        "--to",
        "out",
        "--engine",
        "claude-code",
    ]);
    let body = w.bob_command_file();
    assert!(
        body.contains(J000700_V1),
        "the materialized command file lacks the command's content: {body}"
    );
}

#[given("Bob's assistant already has Carol's conventional-commits command")]
fn j000700_already(w: &mut World) {
    j000700_project(w);
    j000700_author(w, "conventional-commits", J000700_V1);
    j000700_commit(w, "author conventional-commits command");
    j000700_pull(w);
    w.run_bob(&[
        "project",
        "materialize",
        J000700_PROFILE,
        "--to",
        "out",
        "--engine",
        "claude-code",
    ]);
}

#[when("Carol edits the command")]
fn j000700_edits(w: &mut World) {
    let name = w.command.clone();
    j000700_author(w, &name, J000700_V2);
}

#[when("she commits the change")]
fn j000700_commits_change(w: &mut World) {
    j000700_commit(w, "edit conventional-commits command");
}

#[when("Bob pulls the project again")]
fn j000700_bob_pulls_again(w: &mut World) {
    j000700_pull(w);
}

#[then("Bob's assistant has the updated command")]
fn j000700_updated(w: &mut World) {
    w.run_bob(&[
        "project",
        "materialize",
        J000700_PROFILE,
        "--to",
        "out",
        "--engine",
        "claude-code",
    ]);
    let body = w.bob_command_file();
    assert!(
        body.contains(J000700_V2),
        "the materialized command file lacks the updated marker: {body}"
    );
}

#[then("it no longer has the previous version")]
fn j000700_not_previous(w: &mut World) {
    let body = w.bob_command_file();
    assert!(
        !body.contains(J000700_V1),
        "the materialized command file still carries the previous version: {body}"
    );
}

/// Go's `ensureProjectWithEngine`: a config declaring the engine and an
/// agent bound to it, a seed bundle and a `default` profile including it.
fn j000200_scaffold(w: &mut World, engine: &str) {
    w.common.project.write(
        ".ctxloom/config.yaml",
        &format!(
            "schema_version: 9\nagents:\n  default:\n    engine: {engine}\n    profiles:\n      - default\ndefault_agent: default\n"
        ),
    );
    w.common.run_lines(
        "ctxloom bundle create seed -d \"J000200 seed bundle\"\nctxloom profile create default --add-bundle seed -d \"J000200 default profile\"",
        "",
    );
    w.ran().succeeds();
}

// ------------------------------------------------------------ the features

common_steps!();

/// Run one feature file with this World: whether it passed, and each
/// scenario's outcome.
pub(super) fn run(file: &Path) -> super::gherkin_common::FeatureRun {
    run_only(file, None)
}

/// [`run`], only the scenario whose id is `only` when one is named.
pub(super) fn run_only(file: &Path, only: Option<&str>) -> super::gherkin_common::FeatureRun {
    super::gherkin_common::run_feature::<World>(file, only)
}
