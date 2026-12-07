//! `@cast`: a scenario so tagged (on itself, its Rule or its Feature) has its
//! real run recorded as an asciicast by popcorn-pickle, and the cast is
//! written only if the scenario passed. Nothing is re-run and no text is
//! made up: each command a step ran gives its line and what it printed
//! (`Common::run_lines_at`), as does each check a Given or Then step makes
//! in the terminal (`Common::run_shell`: `ls`, `cat`, `printenv`, `ctxloom
//! daemon status`), and the step that ran it is named by the step itself
//! (`in_step`).
//!
//! The recording is per thread: a scenario's hooks and its steps run on one
//! thread (a cucumber run blocks its one executor thread), and a run of
//! scenarios that could interleave on one thread refuses to record.
//!
//! `GHERKIN_CASTS=<absolute dir>` is where the casts go, else `target/casts`
//! under the workspace. A cast's path is its scenario's own
//! (`popcorn_pickle::cast::Scenario::cast_path`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use cucumber::gherkin::{Feature, Rule, Scenario, Step};
use popcorn_pickle::capture::{Outcome, Recorder, Step as CastStep};
use popcorn_pickle::cast::Scenario as CastScenario;

use super::Ran;
use crate::tests::files;

/// The tag that opts a scenario in.
pub(crate) const TAG: &str = "cast";

thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

struct Active {
    recorder: Recorder,
    /// The step now running, by line (its key in the recorder).
    step: Option<usize>,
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
        });
    });
}

/// The step `step` is about to run commands.
pub(crate) fn in_step(step: &Step) {
    ACTIVE.with(|active| {
        if let Some(active) = active.borrow_mut().as_mut() {
            active.step = Some(step.position.line);
        }
    });
}

/// A command ran: `line` as the scenario wrote it, and what it did (stdout,
/// then stderr), the scenario's temporary `project_dir` shown as
/// [`SHOWN_PROJECT`] and its `home_dir` as [`SHOWN_HOME`].
pub(crate) fn command(line: &str, ran: &Ran, project_dir: &str, home_dir: &str) {
    ACTIVE.with(|active| {
        let mut active = active.borrow_mut();
        let Some(active) = active.as_mut() else {
            return;
        };
        let step = active.step.expect(
            "a command ran in a @cast scenario outside any step that named itself (cast::in_step)",
        );
        let output = format!("{}{}", ran.stdout, ran.stderr)
            .replace(project_dir, SHOWN_PROJECT)
            .replace(home_dir, SHOWN_HOME);
        active
            .recorder
            .exchange(step, line, &output)
            .unwrap_or_else(|e| panic!("the command is not recorded: {e:?}"));
    });
}

/// The scenario ended: write its cast if it passed.
pub(crate) fn end(passed: bool) {
    end_into(&cast_dir(), passed);
}

fn end_into(dir: &Path, passed: bool) {
    let Some(active) = ACTIVE.with(|active| active.borrow_mut().take()) else {
        return;
    };
    let outcome = if passed {
        Outcome::Passed
    } else {
        Outcome::Failed
    };
    match active.recorder.finish(outcome) {
        Ok(Some(cast)) => {
            cast.write_under(dir).expect("the cast is written");
        }
        Ok(None) => {}
        Err(e) => panic!("a passed @cast scenario has no cast: {e:?}"),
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

    #[test]
    fn test_a_passed_tagged_scenario_writes_its_cast_at_its_own_path() {
        let (_root, dir) = casts();
        play(TAGGED, &dir, true);
        let cast = files::read(dir.join("cli/init/a-first-init.cast")).expect("a cast");
        assert!(cast.contains("\"feature\":\"cli/init.feature\""), "{cast}");
        assert!(cast.contains("initialised"), "{cast}");
    }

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

    #[test]
    fn test_a_failed_tagged_scenario_writes_no_cast() {
        let (_root, dir) = casts();
        play(TAGGED, &dir, false);
        assert!(!files::exists(&dir), "a failed scenario left {dir:?}");
    }

    #[test]
    fn test_an_untagged_scenario_writes_no_cast() {
        let (_root, dir) = casts();
        play(&TAGGED.replace("@cast\n", ""), &dir, true);
        assert!(!files::exists(&dir));
    }

    #[test]
    fn test_a_tag_on_the_scenario_alone_opts_it_in() {
        let (_root, dir) = casts();
        let text = TAGGED
            .replace("@cast\n", "")
            .replace("  Scenario:", "  @cast\n  Scenario:");
        play(&text, &dir, true);
        assert!(files::exists(dir.join("cli/init/a-first-init.cast")));
    }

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

    #[test]
    fn test_a_command_with_no_step_named_is_refused_not_misplaced() {
        let feature = parse(TAGGED);
        begin("cli/init.feature", &feature, None, &feature.scenarios[0]);
        let refused = std::panic::catch_unwind(|| command("ctxloom init", &ran(), PROJECT, HOME));
        ACTIVE.with(|a| a.borrow_mut().take());
        assert!(refused.is_err());
    }

    #[test]
    fn test_a_passed_tagged_scenario_that_ran_no_command_is_refused() {
        let (_root, dir) = casts();
        let feature = parse(TAGGED);
        begin("cli/init.feature", &feature, None, &feature.scenarios[0]);
        let refused = std::panic::catch_unwind(|| end_into(&dir, true));
        assert!(refused.is_err());
        assert!(!files::exists(&dir));
    }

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
