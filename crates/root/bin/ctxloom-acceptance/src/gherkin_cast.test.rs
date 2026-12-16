//! `@cast`: a scenario so tagged (on itself, its Rule or its Feature) has its
//! real run recorded as an asciicast by popcorn-pickle, and the cast is
//! written only if the scenario passed. Nothing is re-run and no text is
//! made up: each command a step ran gives its line and what it printed
//! (`Common::run_lines_at`), as does each check a Given or Then step makes
//! in the terminal (`Common::run_shell`: `ls`, `cat`, `printenv`, `ctxloom
//! daemon status`), and the step that ran it is named by the step itself
//! (`in_step`). A program on a terminal (`terminal::Term`) is recorded
//! in popcorn-pickle's session mode instead ([`session`]): every read of
//! its output and every key sent, at its real time (pauses capped at the
//! recorder's idle limit), each under the step running when it happened.
//!
//! The recording is per thread: a scenario's hooks and its steps run on one
//! thread (a cucumber run blocks its one executor thread), and a run of
//! scenarios that could interleave on one thread refuses to record.
//!
//! A credential the scenario sets in its environment (`env_set`) is
//! declared to the recorder as a secret: no cast shows one, a fixture's
//! fake token included.
//!
//! `GHERKIN_CASTS=<absolute dir>` is where the casts go, else `target/casts`
//! under the workspace. A cast's path is its scenario's own
//! (`popcorn_pickle::cast::Scenario::cast_path`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cucumber::gherkin::{Feature, Rule, Scenario, Step};
use popcorn_pickle::capture::{Outcome, Recorder, Step as CastStep};
use popcorn_pickle::cast::Scenario as CastScenario;

use super::Ran;
use crate::tests::files;
use crate::tests::terminal::Io;

/// The tag that opts a scenario in.
pub(crate) const TAG: &str = "cast";

thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

struct Active {
    recorder: Recorder,
    /// The step now running, by line (its key in the recorder).
    step: Option<usize>,
    /// When each step began (named itself, `in_step`), in order: a
    /// terminal's session is put under the step running at each moment.
    began: Vec<(Instant, usize)>,
}

/// What a scenario's temporary project directory is called in a cast: the
/// real one is random, so a regenerated cast would differ for nothing.
const SHOWN_PROJECT: &str = "/home/you/project";

/// What a scenario's temporary home is called in a cast (the daemon's
/// endpoint is below it), for the same reason.
const SHOWN_HOME: &str = "/home/you";

/// Where casts go.
pub(crate) fn cast_dir() -> PathBuf {
    super::host_var("GHERKIN_CASTS").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../target/casts"),
        PathBuf::from,
    )
}

/// A scenario starts: begin recording it if it is tagged (on itself, its
/// Rule or its Feature). `feature_path` is the feature's path under
/// `features/`, which with the scenario's name is the cast's identity.
pub(crate) fn begin(
    feature_path: &str,
    feature: &Feature,
    rule: Option<&Rule>,
    scenario: &Scenario,
) {
    let mut tags: Vec<String> = Vec::new();
    for tag in feature
        .tags
        .iter()
        .chain(rule.iter().flat_map(|r| &r.tags))
        .chain(&scenario.tags)
    {
        if !tags.contains(tag) {
            tags.push(tag.clone());
        }
    }
    if !tags.iter().any(|t| t == TAG) {
        return;
    }
    // Background steps run before the scenario's own, the feature's first.
    let background = [
        feature.background.as_ref(),
        rule.and_then(|r| r.background.as_ref()),
    ];
    let steps = background
        .into_iter()
        .flatten()
        .flat_map(|b| &b.steps)
        .chain(&scenario.steps)
        .map(|step| CastStep {
            key: step.position.line,
            keyword: step.keyword.trim().to_string(),
            text: step.value.clone(),
        })
        .collect();
    let identity = CastScenario {
        feature: feature_path.to_string(),
        name: scenario.name.clone(),
        tags,
        description: scenario.description.clone().unwrap_or_default(),
    };
    ACTIVE.with(|active| {
        let mut active = active.borrow_mut();
        assert!(
            active.is_none(),
            "a @cast scenario began while another is recording on this thread"
        );
        *active = Some(Active {
            recorder: Recorder::new(identity, steps),
            step: None,
            began: Vec::new(),
        });
    });
}

/// The step `step` is about to run commands.
pub(crate) fn in_step(step: &Step) {
    ACTIVE.with(|active| {
        if let Some(active) = active.borrow_mut().as_mut() {
            active.step = Some(step.position.line);
            active.began.push((Instant::now(), step.position.line));
        }
    });
}

/// The scenario set the environment variable `name` to `value` (every
/// setting goes through `Common::set_env`): if the name is a credential's
/// ([`names_a_credential`]), the value is declared a secret, so the cast
/// shows it as `popcorn_pickle::secret::REDACTED` wherever a step prints
/// it, even a fixture's fake one. An empty value (a credential cleared) is
/// nothing to hide; one too short to redact safely fails the scenario
/// rather than reach the cast.
pub(crate) fn env_set(name: &str, value: &str) {
    if value.is_empty() || !names_a_credential(name) {
        return;
    }
    ACTIVE.with(|active| {
        if let Some(active) = active.borrow_mut().as_mut() {
            active.recorder.secret(value).unwrap_or_else(|e| {
                panic!("the credential {name} cannot be kept out of the cast: {e}")
            });
        }
    });
}

/// Whether an environment variable's name says it holds a credential: it
/// names a token, a key, a secret, a password or credentials
/// (`CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_API_KEY`, `MY_OC_KEY`).
pub(crate) fn names_a_credential(name: &str) -> bool {
    const MARKS: [&str; 5] = ["TOKEN", "KEY", "SECRET", "PASSWORD", "CREDENTIAL"];
    let name = name.to_ascii_uppercase();
    MARKS.iter().any(|mark| name.contains(mark))
}

/// A command ran: `line` exactly as it ran, and what it did (stdout, then
/// stderr), the scenario's temporary `project_dir` shown as
/// [`SHOWN_PROJECT`] and its `home_dir` as [`SHOWN_HOME`] in both.
///
/// Invariant: a cast shows real I/O, except redaction of declared secrets
/// and this one approved rewrite of the scenario's temp project dir and HOME.
pub(crate) fn command(line: &str, ran: &Ran, project_dir: &str, home_dir: &str) {
    ACTIVE.with(|active| {
        let mut active = active.borrow_mut();
        let Some(active) = active.as_mut() else {
            return;
        };
        let step = active.step.expect(
            "a command ran in a @cast scenario outside any step that named itself (cast::in_step)",
        );
        // Invariant: real I/O, except redaction of declared secrets and
        // this one approved rewrite of the temp project dir and HOME.
        let shown = |text: &str| {
            text.replace(project_dir, SHOWN_PROJECT)
                .replace(home_dir, SHOWN_HOME)
        };
        let output = shown(&format!("{}{}", ran.stdout, ran.stderr));
        active
            .recorder
            .exchange(step, &shown(line), &output)
            .unwrap_or_else(|e| panic!("the command is not recorded: {e:?}"));
    });
}

/// The scenario wrote a credentials file (`text`, JSON, e.g. a
/// `.credentials.json`): each string in it under a key that names a
/// credential ([`names_a_credential`]: `accessToken`, `refreshToken`) is
/// declared a secret, as [`env_set`] declares one set in the environment.
/// A file that is not a JSON object fails the scenario rather than be
/// recorded with its secrets unknown.
pub(crate) fn credential_file(text: &str) {
    fn walk(value: &serde_json::Value, found: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(members) => {
                for (key, member) in members {
                    match member {
                        serde_json::Value::String(s) if names_a_credential(key) => {
                            found.push(s.clone());
                        }
                        other => walk(other, found),
                    }
                }
            }
            serde_json::Value::Array(items) => items.iter().for_each(|i| walk(i, found)),
            _ => {}
        }
    }
    let parsed: serde_json::Value = serde_json::from_str(text).unwrap_or_else(|e| {
        panic!("a credentials file that is not JSON cannot be kept out of the cast: {e}")
    });
    assert!(
        parsed.is_object(),
        "a credentials file that is not a JSON object cannot be kept out of the cast"
    );
    let mut found = Vec::new();
    walk(&parsed, &mut found);
    for value in found {
        env_set("CREDENTIAL", &value);
    }
}

/// A program ran on a terminal (`terminal::Term`) of `size` (columns,
/// rows): its session, `log` (every read of its output and every key sent,
/// each at its time since `started`), recorded in popcorn-pickle's session
/// mode, so the cast plays it on its real timeline, each pause cut to the
/// recorder's idle limit. Each read and key goes under the step that was
/// running when it happened ([`step_at`]). The scenario's temporary
/// directories are shown as [`command`] shows them, even where a read
/// split one ([`shown_reads`]). Output that is not UTF-8 fails the
/// scenario: the cast would show it changed.
pub(crate) fn session(
    started: Instant,
    log: &[(Duration, Io)],
    size: (u16, u16),
    project_dir: &str,
    home_dir: &str,
) {
    ACTIVE.with(|active| {
        let mut active = active.borrow_mut();
        let Some(active) = active.as_mut() else {
            return;
        };
        let printed: Vec<u8> = log
            .iter()
            .filter_map(|(_, io)| match io {
                Io::Output(bytes) => Some(bytes.as_slice()),
                Io::Input(_) => None,
            })
            .flatten()
            .copied()
            .collect();
        if let Err(e) = std::str::from_utf8(&printed) {
            panic!("the terminal printed bytes that are not UTF-8 ({e}): not recorded");
        }
        // Invariant: real I/O, except redaction of declared secrets and
        // this one approved rewrite of the temp project dir and HOME.
        let rewrites = [(project_dir, SHOWN_PROJECT), (home_dir, SHOWN_HOME)];
        let reads: Vec<(Duration, Vec<u8>)> = log
            .iter()
            .filter_map(|(at, io)| match io {
                Io::Output(bytes) => Some((*at, bytes.clone())),
                Io::Input(_) => None,
            })
            .collect();
        let mut reads = shown_reads(reads, &rewrites).into_iter().peekable();
        let first = active.step;
        let step_of = |at: Duration| {
            step_at(&active.began, started + at)
                .or(first)
                .expect("a terminal ran in a @cast scenario outside any step that named itself (cast::in_step)")
        };
        let mut events: Vec<(Duration, usize, Io)> = Vec::new();
        for (at, io) in log {
            match io {
                Io::Output(_) => {}
                Io::Input(text) => {
                    // The reads before this key, in order.
                    while let Some((read_at, _)) = reads.peek() {
                        if read_at > at {
                            break;
                        }
                        let (read_at, bytes) = reads.next().expect("peeked");
                        events.push((read_at, step_of(read_at), Io::Output(bytes)));
                    }
                    let mut shown = text.clone();
                    for (from, to) in rewrites {
                        shown = shown.replace(from, to);
                    }
                    events.push((*at, step_of(*at), Io::Input(shown)));
                }
            }
        }
        for (read_at, bytes) in reads {
            events.push((read_at, step_of(read_at), Io::Output(bytes)));
        }
        active.recorder.terminal_size(size.0, size.1);
        for (at, step, io) in events {
            let recorded = match io {
                Io::Output(bytes) => active.recorder.session_output(step, at, &bytes),
                Io::Input(text) => active.recorder.session_input(step, at, &text),
            };
            recorded.unwrap_or_else(|e| panic!("the terminal is not recorded: {e:?}"));
        }
    });
}

/// The step running at `at`: the last of `began` to begin at or before it.
fn step_at(began: &[(Instant, usize)], at: Instant) -> Option<usize> {
    began
        .iter()
        .rev()
        .find(|(when, _)| *when <= at)
        .map(|(_, step)| *step)
}

/// The terminal's reads, each `(from, to)` of `rewrites` replaced in turn.
/// A read that ends inside an occurrence of `from` takes the rest of it
/// from the reads after (so it is replaced whole, at the time of the read
/// it began in); a read left empty is dropped.
fn shown_reads(
    mut reads: Vec<(Duration, Vec<u8>)>,
    rewrites: &[(&str, &str)],
) -> Vec<(Duration, Vec<u8>)> {
    for (from, to) in rewrites {
        let from = from.as_bytes();
        if from.is_empty() {
            continue;
        }
        let whole: Vec<u8> = reads.iter().flat_map(|(_, b)| b.iter().copied()).collect();
        let found: Vec<(usize, usize)> = occurrences(&whole, from)
            .into_iter()
            .map(|at| (at, at + from.len()))
            .collect();
        // Each read's end, moved past any occurrence it falls inside.
        let mut ends = Vec::with_capacity(reads.len());
        let mut end = 0;
        for (_, bytes) in &reads {
            end += bytes.len();
            let moved = found
                .iter()
                .find(|(s, e)| *s < end && end < *e)
                .map_or(end, |(_, e)| *e);
            ends.push(moved);
        }
        let mut start = 0;
        let mut next = Vec::with_capacity(reads.len());
        for ((at, _), end) in reads.iter().zip(ends) {
            let end = end.max(start);
            if end > start {
                next.push((*at, replace(&whole[start..end], from, to.as_bytes())));
            }
            start = end;
        }
        reads = next;
    }
    reads
}

/// Where `needle` starts in `hay`, each occurrence after the last's end.
fn occurrences(hay: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + needle.len() <= hay.len() {
        if hay[at..].starts_with(needle) {
            found.push(at);
            at += needle.len();
        } else {
            at += 1;
        }
    }
    found
}

/// `hay` with every occurrence of `from` replaced by `to`.
fn replace(hay: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(hay.len());
    let mut last = 0;
    for at in occurrences(hay, from) {
        out.extend_from_slice(&hay[last..at]);
        out.extend_from_slice(to);
        last = at + from.len();
    }
    out.extend_from_slice(&hay[last..]);
    out
}

/// The scenario ended (or was skipped, said as not passed): write its cast
/// if it passed.
pub(crate) fn end(passed: bool) {
    end_into(&cast_dir(), passed);
}

/// popcorn-pickle builds a cast of a failed run too, marked failed, and
/// returns it in `Error::ScenarioFailed`; it is dropped here, since the
/// casts are the site's and a failed scenario writes none
/// (scripts/record-casts.sh). Every other error fails the scenario, a
/// failed one included: above all `Error::SecretInCast`, a recording that
/// could have shown a secret.
fn end_into(dir: &Path, passed: bool) {
    use popcorn_pickle::capture::Error;
    let Some(active) = ACTIVE.with(|active| active.borrow_mut().take()) else {
        return;
    };
    let outcome = if passed {
        Outcome::Passed
    } else {
        Outcome::Failed
    };
    match active.recorder.finish(outcome) {
        Ok(cast) if passed => {
            cast.write_under(dir).expect("the cast is written");
        }
        Ok(_) => panic!("a failed @cast scenario's recording called it a pass"),
        Err(Error::ScenarioFailed(_)) if !passed => {}
        Err(e) => panic!("the @cast scenario's recording failed: {e:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cucumber::gherkin::GherkinEnv;

    const TAGGED: &str = "@cast
Feature: Init
  Background:
    Given an empty project directory
  Scenario: A first init
    When I run \"ctxloom init --bare\"
    Then the command succeeds
";

    const PROJECT: &str = "/tmp/.tmpAbC123/project";
    const HOME: &str = "/tmp/.tmpAbC123/home";

    fn parse(text: &str) -> Feature {
        Feature::parse(text, GherkinEnv::default()).expect("gherkin parses")
    }

    fn ran() -> Ran {
        Ran {
            code: 0,
            stdout: "initialised\n".into(),
            stderr: String::new(),
        }
    }

    /// A temporary root, and a `casts` directory below it that does not exist
    /// yet; the root is removed when the first is dropped.
    fn casts() -> (impl Sized, PathBuf) {
        let root = files::root();
        let dir = root.root().join("casts");
        (root, dir)
    }

    /// Run the scenario `text` names as the hooks and steps do: begin, the
    /// `I run` step's commands, end.
    fn play(text: &str, dir: &Path, passed: bool) {
        let feature = parse(text);
        let scenario = &feature.scenarios[0];
        begin("cli/init.feature", &feature, None, scenario);
        in_step(&scenario.steps[0]);
        command("ctxloom init --bare", &ran(), PROJECT, HOME);
        end_into(dir, passed);
    }

    /// A passed `@cast` scenario writes its cast at the path its feature and name give, carrying the feature and what the command printed.
    #[test]
    fn test_a_passed_tagged_scenario_writes_its_cast_at_its_own_path() {
        let (_root, dir) = casts();
        play(TAGGED, &dir, true);
        let cast = files::read(dir.join("cli/init/a-first-init.cast")).expect("a cast");
        assert!(cast.contains("\"feature\":\"cli/init.feature\""), "{cast}");
        assert!(cast.contains("initialised"), "{cast}");
    }

    /// The cast carries one marker per step, the Background's steps before the scenario's own, in order.
    #[test]
    fn test_the_cast_marks_each_step_background_first() {
        let (_root, dir) = casts();
        play(TAGGED, &dir, true);
        let cast = files::read(dir.join("cli/init/a-first-init.cast")).unwrap();
        let labels: Vec<&str> = cast.lines().filter(|l| l.contains(",\"m\",")).collect();
        assert_eq!(labels.len(), 3, "{cast}");
        assert!(labels[0].contains("Given an empty project directory"));
        assert!(labels[1].contains("When I run"));
        assert!(labels[2].contains("Then the command succeeds"));
    }

    /// A failed scenario writes no cast, so only runs that passed are ever shown.
    #[test]
    fn test_a_failed_tagged_scenario_writes_no_cast() {
        let (_root, dir) = casts();
        play(TAGGED, &dir, false);
        assert!(!files::exists(&dir), "a failed scenario left {dir:?}");
    }

    /// A recording that printed something token-shaped is refused even when the scenario failed, rather than silently dropped.
    #[test]
    fn test_a_failed_scenario_that_drew_a_secret_is_refused_not_dropped() {
        let (_root, dir) = casts();
        let feature = parse(TAGGED);
        let scenario = &feature.scenarios[0];
        begin("cli/init.feature", &feature, None, scenario);
        in_step(&scenario.steps[0]);
        // Token-shaped, so no declaration is needed for the check to see it.
        let said = Ran {
            code: 1,
            stdout: format!("sk-ant-{}\n", "x".repeat(24)), // gitleaks:allow
            stderr: String::new(),
        };
        command("ctxloom x", &said, PROJECT, HOME);
        let refused = std::panic::catch_unwind(|| end_into(&dir, false));
        assert!(
            refused.is_err(),
            "a recording that could show a secret is an error"
        );
        assert!(!files::exists(&dir));
    }

    /// A scenario with no `@cast` tag anywhere is not recorded.
    #[test]
    fn test_an_untagged_scenario_writes_no_cast() {
        let (_root, dir) = casts();
        play(&TAGGED.replace("@cast\n", ""), &dir, true);
        assert!(!files::exists(&dir));
    }

    /// A `@cast` tag on the scenario alone, with none on the Feature, opts it in.
    #[test]
    fn test_a_tag_on_the_scenario_alone_opts_it_in() {
        let (_root, dir) = casts();
        let text = TAGGED
            .replace("@cast\n", "")
            .replace("  Scenario:", "  @cast\n  Scenario:");
        play(&text, &dir, true);
        assert!(files::exists(dir.join("cli/init/a-first-init.cast")));
    }

    /// A `@cast` tag on a Rule opts in the scenarios under it.
    #[test]
    fn test_a_tag_on_the_rule_opts_its_scenarios_in() {
        let (_root, dir) = casts();
        let text = "Feature: Init
  @cast
  Rule: R
    Scenario: A first init
      When I run \"ctxloom init --bare\"
";
        let feature = parse(text);
        let rule = &feature.rules[0];
        let scenario = &rule.scenarios[0];
        begin("cli/init.feature", &feature, Some(rule), scenario);
        in_step(&scenario.steps[0]);
        command("ctxloom init --bare", &ran(), PROJECT, HOME);
        end_into(&dir, true);
        assert!(files::exists(dir.join("cli/init/a-first-init.cast")));
    }

    /// A command recorded before any step named itself fails the scenario instead of landing under the wrong step.
    #[test]
    fn test_a_command_with_no_step_named_is_refused_not_misplaced() {
        let feature = parse(TAGGED);
        begin("cli/init.feature", &feature, None, &feature.scenarios[0]);
        let refused = std::panic::catch_unwind(|| command("ctxloom init", &ran(), PROJECT, HOME));
        ACTIVE.with(|a| a.borrow_mut().take());
        assert!(refused.is_err());
    }

    /// A passed `@cast` scenario that recorded no command is an error, not an empty cast.
    #[test]
    fn test_a_passed_tagged_scenario_that_ran_no_command_is_refused() {
        let (_root, dir) = casts();
        let feature = parse(TAGGED);
        begin("cli/init.feature", &feature, None, &feature.scenarios[0]);
        let refused = std::panic::catch_unwind(|| end_into(&dir, true));
        assert!(refused.is_err());
        assert!(!files::exists(&dir));
    }

    /// The scenario's random temporary project directory in a command's output is shown as a fixed path, so a regenerated cast does not differ for nothing.
    #[test]
    fn test_the_projects_temporary_directory_is_shown_as_a_stable_path() {
        let (_root, dir) = casts();
        let feature = parse(TAGGED);
        let scenario = &feature.scenarios[0];
        begin("cli/init.feature", &feature, None, scenario);
        in_step(&scenario.steps[0]);
        let said = Ran {
            code: 0,
            stdout: format!("Created {PROJECT}/.ctxloom\n"),
            stderr: String::new(),
        };
        command("ctxloom init", &said, PROJECT, HOME);
        end_into(&dir, true);
        let cast = files::read(dir.join("cli/init/a-first-init.cast")).unwrap();
        assert!(!cast.contains(".tmpAbC123"), "{cast}");
        assert!(
            cast.contains(&format!("{SHOWN_PROJECT}/.ctxloom")),
            "{cast}"
        );
    }

    /// The scenario's random temporary home in a command's output is shown as a fixed home path.
    #[test]
    fn test_the_scenarios_temporary_home_is_shown_as_a_stable_path() {
        let (_root, dir) = casts();
        let feature = parse(TAGGED);
        let scenario = &feature.scenarios[0];
        begin("cli/init.feature", &feature, None, scenario);
        in_step(&scenario.steps[0]);
        let said = Ran {
            code: 0,
            stdout: format!("serving at {HOME}/.ctxloom/daemon/daemon.sock\n"),
            stderr: String::new(),
        };
        command("ctxloom daemon status", &said, PROJECT, HOME);
        end_into(&dir, true);
        let cast = files::read(dir.join("cli/init/a-first-init.cast")).unwrap();
        assert!(!cast.contains(".tmpAbC123"), "{cast}");
        assert!(
            cast.contains(&format!("{SHOWN_HOME}/.ctxloom/daemon")),
            "{cast}"
        );
    }

    /// A fixture credential, as the features set one.
    const FIXTURE_TOKEN: &str = "acceptance-fixture-not-real"; // gitleaks:allow

    /// Begin [`TAGGED`], set `name` to `value` as a step does, print
    /// `value` from `printenv`, and end: the cast written, if any.
    fn printed(dir: &Path, name: &str, value: &str) -> String {
        let feature = parse(TAGGED);
        let scenario = &feature.scenarios[0];
        begin("cli/init.feature", &feature, None, scenario);
        in_step(&scenario.steps[0]);
        env_set(name, value);
        let said = Ran {
            code: 0,
            stdout: format!("{value}\n"),
            stderr: String::new(),
        };
        command(&format!("printenv {name}"), &said, PROJECT, HOME);
        end_into(dir, true);
        files::read(dir.join("cli/init/a-first-init.cast")).expect("a cast")
    }

    /// A credential the scenario sets in its environment is redacted wherever a step prints it, even a fixture's fake one.
    #[test]
    fn test_a_fixture_credential_the_scenario_sets_is_redacted_in_its_cast() {
        let (_root, dir) = casts();
        let cast = printed(&dir, "CLAUDE_CODE_OAUTH_TOKEN", FIXTURE_TOKEN);
        assert!(!cast.contains(FIXTURE_TOKEN), "{cast}");
        assert!(cast.contains(popcorn_pickle::secret::REDACTED), "{cast}");
    }

    /// A variable whose name names no credential is shown as it is, not redacted.
    #[test]
    fn test_a_variable_that_names_no_credential_is_shown_as_set() {
        let (_root, dir) = casts();
        let cast = printed(&dir, "PROXY_HOST", "proxy.internal");
        assert!(cast.contains("proxy.internal"), "{cast}");
    }

    /// Names holding a token, key, secret, password or credential count as credentials, and ordinary names such as `PATH` and `GIT_AUTHOR_NAME` do not.
    #[test]
    fn test_each_credential_shaped_name_is_one() {
        for name in [
            "CLAUDE_CODE_OAUTH_TOKEN",
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "MY_OC_KEY",
            "CHILD_TOKEN",
            "A_SECRET",
            "DB_PASSWORD",
            "GIT_CREDENTIALS",
        ] {
            assert!(names_a_credential(name), "{name}");
        }
        for name in [
            "PATH",
            "REGION",
            "PROXY_HOST",
            "RUSTUP_HOME",
            "GIT_AUTHOR_NAME",
        ] {
            assert!(!names_a_credential(name), "{name}");
        }
    }

    /// Clearing a credential to empty declares no secret, so nothing is redacted for it.
    #[test]
    fn test_an_emptied_credential_declares_nothing() {
        let (_root, dir) = casts();
        let cast = printed(&dir, "CLAUDE_CODE_OAUTH_TOKEN", "");
        assert!(!cast.contains(popcorn_pickle::secret::REDACTED), "{cast}");
    }

    /// A credential too short to redact safely fails the scenario rather than reach the cast.
    #[test]
    fn test_a_credential_too_short_to_redact_is_refused_not_recorded() {
        let feature = parse(TAGGED);
        begin("cli/init.feature", &feature, None, &feature.scenarios[0]);
        let refused = std::panic::catch_unwind(|| env_set("CHILD_TOKEN", "short"));
        ACTIVE.with(|a| a.borrow_mut().take());
        assert!(refused.is_err());
    }

    /// Outside a recording, setting even a too-short credential does not panic: the redaction check applies only while a cast is being recorded.
    #[test]
    fn test_setting_a_credential_outside_a_recording_does_nothing() {
        env_set("CLAUDE_CODE_OAUTH_TOKEN", "short");
    }

    /// The temporary project directory is shown as the fixed path in the command line itself, not only in its output.
    #[test]
    fn test_the_projects_temporary_directory_in_the_command_is_shown_as_a_stable_path() {
        let (_root, dir) = casts();
        let feature = parse(TAGGED);
        let scenario = &feature.scenarios[0];
        begin("cli/init.feature", &feature, None, scenario);
        in_step(&scenario.steps[0]);
        command(
            &format!("ctxloom init {PROJECT}/sub"),
            &ran(),
            PROJECT,
            HOME,
        );
        end_into(&dir, true);
        let cast = files::read(dir.join("cli/init/a-first-init.cast")).unwrap();
        assert!(!cast.contains(".tmpAbC123"), "{cast}");
        // The line is typed a keystroke an event: read the screen whole.
        let screen: String = cast
            .lines()
            .skip(1)
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|e| e[1] == "o")
            .filter_map(|e| e[2].as_str().map(str::to_string))
            .collect();
        assert!(screen.contains(&format!("{SHOWN_PROJECT}/sub")), "{screen}");
    }

    /// Begin [`TAGGED`], its `When` begun at `started` and its `Then` at
    /// `then_at` after it, and record `log` as a terminal's session of
    /// 100 by 40 begun at `started`; the cast, if written.
    fn on_terminal(dir: &Path, then_at: Duration, log: &[(Duration, Io)]) -> Option<String> {
        let feature = parse(TAGGED);
        let scenario = &feature.scenarios[0];
        begin("cli/init.feature", &feature, None, scenario);
        let started = Instant::now();
        let (when, then) = (
            scenario.steps[0].position.line,
            scenario.steps[1].position.line,
        );
        ACTIVE.with(|a| {
            let mut a = a.borrow_mut();
            let a = a.as_mut().expect("recording");
            a.step = Some(when);
            a.began = vec![(started, when), (started + then_at, then)];
        });
        let recorded = std::panic::catch_unwind(|| {
            session(started, log, (100, 40), PROJECT, HOME);
        });
        if recorded.is_err() {
            ACTIVE.with(|a| a.borrow_mut().take());
            return None;
        }
        end_into(dir, true);
        files::read(dir.join("cli/init/a-first-init.cast")).ok()
    }

    fn read(at_ms: u64, text: &str) -> (Duration, Io) {
        (
            Duration::from_millis(at_ms),
            Io::Output(text.as_bytes().to_vec()),
        )
    }

    /// The cast's events: time, kind (`o`, `m`), text.
    fn events(cast: &str) -> Vec<(f64, String, String)> {
        cast.lines()
            .skip(1)
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .map(|e| {
                (
                    e[0].as_f64().unwrap_or_default(),
                    e[1].as_str().unwrap_or_default().to_string(),
                    e[2].as_str().unwrap_or_default().to_string(),
                )
            })
            .collect()
    }

    /// The time of the first output event that holds `text`.
    fn shown_at(events: &[(f64, String, String)], text: &str) -> f64 {
        events
            .iter()
            .find(|(_, kind, t)| kind == "o" && t.contains(text))
            .unwrap_or_else(|| panic!("{text:?} is not in {events:?}"))
            .0
    }

    /// A terminal session's output reaches the cast with its escape sequences intact and the temporary directory shown as the fixed path.
    #[test]
    fn test_a_terminals_output_is_recorded_as_printed_its_dirs_shown_stable() {
        let (_root, dir) = casts();
        let raw = format!("\x1b[1mWhere do outputs go?\x1b[0m [{PROJECT}/ctxloom] ");
        let cast = on_terminal(&dir, Duration::from_secs(60), &[read(10, &raw)]).expect("a cast");
        assert!(cast.contains("Where do outputs go?"), "{cast}");
        assert!(
            cast.contains("\\u001b[1m"),
            "the escapes reach the cast: {cast}"
        );
        assert!(!cast.contains(".tmpAbC123"), "{cast}");
        assert!(cast.contains(SHOWN_PROJECT), "{cast}");
    }

    /// A terminal session's cast header carries the terminal's columns and rows.
    #[test]
    fn test_a_terminals_cast_is_its_size() {
        let (_root, dir) = casts();
        let cast =
            on_terminal(&dir, Duration::from_secs(60), &[read(10, "hello")]).expect("a cast");
        let header: serde_json::Value = serde_json::from_str(cast.lines().next().unwrap()).unwrap();
        assert_eq!(
            (header["width"].as_u64(), header["height"].as_u64()),
            (Some(100), Some(40)),
            "{header}"
        );
    }

    /// A terminal's reads keep their real gaps in the cast, except that a wait longer than the idle limit plays as the limit.
    #[test]
    fn test_a_terminals_reads_keep_their_real_gaps_a_long_wait_cut_short() {
        let (_root, dir) = casts();
        let log = [read(100, "one "), read(600, "two "), read(30_600, "three")];
        let cast = on_terminal(&dir, Duration::from_secs(60), &log).expect("a cast");
        let events = events(&cast);
        let (one, two, three) = (
            shown_at(&events, "one"),
            shown_at(&events, "two"),
            shown_at(&events, "three"),
        );
        assert!(
            ((two - one) - 0.5).abs() < 0.01,
            "a half-second gap is kept: {events:?}"
        );
        let cut = popcorn_pickle::capture::DEFAULT_IDLE_LIMIT.as_secs_f64();
        assert!(
            ((three - two) - cut).abs() < 0.01,
            "a 30 s wait plays as the limit: {events:?}"
        );
    }

    /// Each terminal read goes under the step that was running when it came, not the step that recorded the session.
    #[test]
    fn test_a_terminals_reads_go_under_the_step_running_when_they_came() {
        let (_root, dir) = casts();
        let log = [read(100, "asked "), read(1_500, "answered")];
        let cast = on_terminal(&dir, Duration::from_secs(1), &log).expect("a cast");
        let events = events(&cast);
        let position = |pick: &dyn Fn(&(f64, String, String)) -> bool| {
            events
                .iter()
                .position(pick)
                .unwrap_or_else(|| panic!("{events:?}"))
        };
        let when = position(&|(_, k, t)| k == "m" && t.starts_with("When"));
        let then = position(&|(_, k, t)| k == "m" && t.starts_with("Then"));
        let asked = position(&|(_, k, t)| k == "o" && t.contains("asked"));
        let answered = position(&|(_, k, t)| k == "o" && t.contains("answered"));
        assert!(
            when < asked && asked < then && then < answered,
            "{events:?}"
        );
    }

    /// A temporary directory split across two terminal reads is still replaced by the fixed path.
    #[test]
    fn test_a_directory_split_across_two_reads_is_still_shown_stable() {
        let (_root, dir) = casts();
        let (head, tail) = PROJECT.split_at(8);
        let log = [
            read(10, &format!("at {head}")),
            read(20, &format!("{tail}/x\r\n")),
        ];
        let cast = on_terminal(&dir, Duration::from_secs(60), &log).expect("a cast");
        assert!(!cast.contains("tmpAbC"), "{cast}");
        let screen: String = events(&cast)
            .into_iter()
            .filter(|(_, kind, _)| kind == "o")
            .map(|(_, _, text)| text)
            .collect();
        assert!(screen.contains(&format!("at {SHOWN_PROJECT}/x")), "{cast}");
    }

    /// Keys typed into a terminal session and the program's reply both reach the cast.
    #[test]
    fn test_what_is_typed_and_echoed_reaches_the_cast_with_the_reply() {
        let (_root, dir) = casts();
        let log = [
            read(10, "name? "),
            (Duration::from_millis(500), Io::Input("alice".into())),
            read(510, "alice"),
            (Duration::from_millis(600), Io::Input("\r".into())),
            read(610, "\r\nhi alice\r\n"),
        ];
        let cast = on_terminal(&dir, Duration::from_secs(60), &log).expect("a cast");
        assert!(cast.contains("hi alice"), "{cast}");
    }

    /// Terminal output that is not UTF-8 fails the recording, since the cast could only show it changed.
    #[test]
    fn test_a_terminals_bytes_that_are_not_utf8_are_not_recorded() {
        let (_root, dir) = casts();
        let log = [(
            Duration::from_millis(10),
            Io::Output(b"bad \xff byte".to_vec()),
        )];
        assert!(on_terminal(&dir, Duration::from_secs(60), &log).is_none());
    }

    /// A replaced path spanning three reads is rewritten whole into the first read, keeping that read's time, and the emptied read is dropped.
    #[test]
    fn test_an_occurrence_across_three_reads_goes_whole_into_the_first() {
        let at = |ms| Duration::from_millis(ms);
        let reads = vec![
            (at(1), b"a /tm".to_vec()),
            (at(2), b"p/x".to_vec()),
            (at(3), b"y/z b".to_vec()),
            (at(4), b" c".to_vec()),
        ];
        let shown = shown_reads(reads, &[("/tmp/xy/z", "/home/you")]);
        assert_eq!(
            shown,
            vec![
                (at(1), b"a /home/you".to_vec()),
                (at(3), b" b".to_vec()),
                (at(4), b" c".to_vec())
            ]
        );
    }

    /// The step running at a moment is the last one begun at or before it, and none before the first began.
    #[test]
    fn test_the_step_running_is_the_last_begun() {
        let base = Instant::now();
        let began = [(base, 3), (base + Duration::from_secs(2), 5)];
        assert_eq!(step_at(&began, base - Duration::from_millis(1)), None);
        assert_eq!(step_at(&began, base), Some(3));
        assert_eq!(step_at(&began, base + Duration::from_secs(1)), Some(3));
        assert_eq!(step_at(&began, base + Duration::from_secs(9)), Some(5));
    }

    /// A fixture credentials file, shaped as claude's `.credentials.json`.
    const CREDENTIALS: &str = r#"{"claudeAiOauth":{"accessToken":"fixture-access-not-real","refreshToken":"fixture-refresh-not-real","expiresAt":1,"scopes":["user:inference"]}}"#; // gitleaks:allow

    /// Token values in a credentials file the scenario writes are redacted in the cast while its other values stay visible.
    #[test]
    fn test_the_credentials_a_scenario_writes_to_a_file_are_redacted_in_its_cast() {
        let (_root, dir) = casts();
        let feature = parse(TAGGED);
        let scenario = &feature.scenarios[0];
        begin("cli/init.feature", &feature, None, scenario);
        in_step(&scenario.steps[0]);
        credential_file(CREDENTIALS);
        let said = Ran {
            code: 0,
            stdout: format!("{CREDENTIALS}\n"),
            stderr: String::new(),
        };
        command("cat .claude/.credentials.json", &said, PROJECT, HOME);
        end_into(&dir, true);
        let cast = files::read(dir.join("cli/init/a-first-init.cast")).expect("a cast");
        assert!(!cast.contains("fixture-access-not-real"), "{cast}");
        assert!(!cast.contains("fixture-refresh-not-real"), "{cast}");
        assert!(
            cast.contains("user:inference"),
            "what is no credential is shown: {cast}"
        );
    }

    /// A credentials file that is not JSON fails the scenario, since its secrets cannot be known.
    #[test]
    fn test_a_credentials_file_that_is_not_json_is_refused() {
        let feature = parse(TAGGED);
        begin("cli/init.feature", &feature, None, &feature.scenarios[0]);
        let refused = std::panic::catch_unwind(|| credential_file("token=abc"));
        ACTIVE.with(|a| a.borrow_mut().take());
        assert!(refused.is_err());
    }

    /// A command's stderr is shown after its stdout in the cast.
    #[test]
    fn test_stderr_is_shown_after_stdout() {
        let (_root, dir) = casts();
        let feature = parse(TAGGED);
        let scenario = &feature.scenarios[0];
        begin("cli/init.feature", &feature, None, scenario);
        in_step(&scenario.steps[0]);
        command(
            "ctxloom x",
            &Ran {
                code: 0,
                stdout: "out\n".into(),
                stderr: "warn\n".into(),
            },
            PROJECT,
            HOME,
        );
        end_into(&dir, true);
        let cast = files::read(dir.join("cli/init/a-first-init.cast")).unwrap();
        assert!(cast.find("out").unwrap() < cast.find("warn").unwrap());
    }
}
