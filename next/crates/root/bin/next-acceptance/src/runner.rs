//! Runs the feature files with cucumber, and says what each scenario came to: passed, or failed and for which reason.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cucumber::event::{ScenarioFinished, StepError};
use cucumber::gherkin::Step;
use cucumber::{given, then, when, World as _};
use futures::FutureExt;

use crate::groups::{group_of, Group};
use crate::reasons::{Failure, Why};
use crate::sentences;
use crate::world::World;

#[derive(cucumber::World, Debug)]
#[world(init = Cw::new)]
pub struct Cw {
    world: Box<World>,
    began: std::time::Instant,
}

impl Cw {
    fn new() -> Cw {
        Cw {
            world: Box::new(World::new()),
            began: std::time::Instant::now(),
        }
    }
}

impl std::fmt::Debug for World {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("World")
    }
}

fn run_step(cw: &mut Cw, step: &Step) {
    if let Err(failure) = sentences::dispatch(&mut cw.world, &step.value) {
        // A sentence that no step has, in a part of the plan that is not written yet, says so: it is not a missing step of the first groups.
        let later = matches!(
            cw.world.group,
            Some(Group::G4 | Group::G5 | Group::Out | Group::Workers | Group::Library)
        );
        if failure.why == Why::NoStep && later {
            panic!(
                "{}",
                Failure::new(
                    Why::OutOfSlice,
                    format!("step not written yet: {}", failure.text)
                )
            );
        }
        panic!("{failure}");
    }
}

#[given(regex = r"(?s)^(.*)$")]
fn given_any(cw: &mut Cw, step: &Step) {
    run_step(cw, step);
}

#[when(regex = r"(?s)^(.*)$")]
fn when_any(cw: &mut Cw, step: &Step) {
    run_step(cw, step);
}

#[then(regex = r"(?s)^(.*)$")]
fn then_any(cw: &mut Cw, step: &Step) {
    run_step(cw, step);
}

/// Which scenarios to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    /// Those that are expected to pass: not tagged `@pending`.
    Ready,
    /// Those tagged `@pending`: each must be red, for a reason that is no missing step.
    Pending,
    /// Every scenario, pending or not: for a program that is no ctxloom-next at all, against which each must be red.
    All,
}

/// What one scenario came to.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub feature: String,
    pub rule: String,
    pub scenario: String,
    pub line: usize,
    pub group: Group,
    pub passed: bool,
    /// The reason of the first failed step, and what it said.
    pub why: Option<Why>,
    pub message: String,
    pub step: String,
}

impl Outcome {
    pub fn id(&self) -> String {
        format!(
            "{}:{} ({}:{})",
            self.rule, self.scenario, self.feature, self.line
        )
    }
}

pub fn features_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../features")
}

fn rule_tag(rule: Option<&cucumber::gherkin::Rule>) -> String {
    rule.and_then(|r| {
        r.tags
            .iter()
            .find(|t| t.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
            .cloned()
    })
    .unwrap_or_default()
}

fn message_of(error: &StepError) -> String {
    match error {
        StepError::Panic(info) => info
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| info.downcast_ref::<&str>().map(|s| (*s).to_string()))
            .unwrap_or_else(|| "a step panicked".into()),
        other => other.to_string(),
    }
}

/// A writer that says nothing: the outcomes are collected by the `after` hook.
struct Silent;

impl<W: cucumber::World> cucumber::Writer<W> for Silent {
    type Cli = cucumber::cli::Empty;

    async fn handle_event(
        &mut self,
        _: cucumber::parser::Result<cucumber::Event<cucumber::event::Cucumber<W>>>,
        _: &Self::Cli,
    ) {
    }
}

impl cucumber::writer::Normalized for Silent {}

/// Runs the scenarios of every feature file in `dir` that `selection` picks, and returns what each came to.
pub fn run(dir: &Path, selection: Selection) -> Vec<Outcome> {
    run_groups(dir, selection, &Group::ALL)
}

/// As [`run`], for the scenarios of `groups` alone.
pub fn run_groups(dir: &Path, selection: Selection, groups: &[Group]) -> Vec<Outcome> {
    let outcomes: Arc<Mutex<Vec<Outcome>>> = Arc::default();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "feature"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    for file in &files {
        run_file(file, selection, groups, &outcomes);
    }
    std::panic::set_hook(previous);
    let mut outcomes = std::mem::take(&mut *outcomes.lock().expect("not poisoned"));
    outcomes.sort_by(|a, b| (a.feature.as_str(), a.line).cmp(&(b.feature.as_str(), b.line)));
    outcomes
}

fn run_file(
    file: &Path,
    selection: Selection,
    groups: &[Group],
    outcomes: &Arc<Mutex<Vec<Outcome>>>,
) {
    let sink = Arc::clone(outcomes);
    let groups = groups.to_vec();
    futures::executor::block_on(
        Cw::cucumber::<&Path>()
            .with_writer(Silent)
            .with_parser(crate::parser::SpacedPlaceholders)
            .with_cli(cucumber::cli::Opts::<_, _, _, cucumber::cli::Empty>::default())
            .max_concurrent_scenarios(4)
            .before(|_, rule, scenario, cw| {
                cw.world.group = Some(group_of(&rule_tag(rule), &scenario.name));
                cw.world
                    .prime(scenario.steps.iter().map(|s| s.value.as_str()));
                cw.began = std::time::Instant::now();
                async {}.boxed_local()
            })
            .after(move |feature, rule, scenario, finished, world| {
                if std::env::var_os("NEXT_ACCEPTANCE_TIMES").is_some() {
                    if let Some(cw) = world {
                        eprintln!(
                            "{:>6.1}s {}:{}",
                            cw.began.elapsed().as_secs_f32(),
                            scenario.position.line,
                            scenario.name
                        );
                    }
                }
                let (passed, why, message) = match finished {
                    ScenarioFinished::StepPassed => (true, None, String::new()),
                    ScenarioFinished::StepSkipped => {
                        (false, Some(Why::Wrong), "a step was skipped".into())
                    }
                    ScenarioFinished::BeforeHookFailed(_) => {
                        (false, Some(Why::Wrong), "a hook failed".into())
                    }
                    ScenarioFinished::StepFailed(_, _, error) => {
                        let message = message_of(error);
                        (
                            false,
                            Why::of_message(&message).or(Some(Why::Wrong)),
                            message,
                        )
                    }
                };
                let rule_name = rule_tag(rule);
                sink.lock().expect("not poisoned").push(Outcome {
                    feature: feature.name.clone(),
                    group: group_of(&rule_name, &scenario.name),
                    rule: rule_name,
                    scenario: scenario.name.clone(),
                    line: scenario.position.line,
                    passed,
                    why,
                    message,
                    step: String::new(),
                });
                async {}.boxed_local()
            })
            .filter_run(file, move |feature, rule, scenario| {
                if !groups.contains(&group_of(&rule_tag(rule), &scenario.name)) {
                    return false;
                }
                // [inferred] `NEXT_ACCEPTANCE_ONLY=RULE-TAG,...` (or a part of a scenario's name; a comma between several) runs those scenarios alone, so that one
                // rule can be looked at without the whole run.
                // [inferred] `NEXT_ACCEPTANCE_GROUPS=G1,G2` keeps the scenarios of those groups.
                if let Ok(only) = std::env::var("NEXT_ACCEPTANCE_GROUPS") {
                    let group = group_of(&rule_tag(rule), &scenario.name);
                    if !only.split(',').any(|g| g == format!("{group:?}")) {
                        return false;
                    }
                }
                // [inferred] `NEXT_ACCEPTANCE_LINE=N,...` keeps the scenarios (the rows of an outline) that stand on those lines of the file.
                if let Ok(lines) = std::env::var("NEXT_ACCEPTANCE_LINE") {
                    if !lines
                        .split(',')
                        .any(|l| l.trim() == scenario.position.line.to_string())
                    {
                        return false;
                    }
                }
                let wanted = std::env::var("NEXT_ACCEPTANCE_ONLY")
                    .ok()
                    .filter(|w| !w.is_empty());
                if let Some(wanted) = wanted {
                    let wanted: Vec<&str> = wanted.split(',').collect();
                    let tagged =
                        rule.is_some_and(|r| r.tags.iter().any(|t| wanted.contains(&t.as_str())));
                    if !tagged && !wanted.iter().any(|w| scenario.name.contains(w)) {
                        return false;
                    }
                }
                let pending = [&feature.tags, &scenario.tags]
                    .into_iter()
                    .chain(rule.map(|r| &r.tags))
                    .any(|tags| tags.iter().any(|t| t == "pending"));
                selection == Selection::All || pending == (selection == Selection::Pending)
            }),
    );
}

/// For each group, how many scenarios came to each reason (and how many passed).
pub fn tally(outcomes: &[Outcome]) -> BTreeMap<Group, BTreeMap<&'static str, usize>> {
    let mut table: BTreeMap<Group, BTreeMap<&'static str, usize>> = BTreeMap::new();
    for outcome in outcomes {
        let key = if outcome.passed {
            "passed"
        } else {
            outcome.why.map_or("wrong", Why::tag)
        };
        *table
            .entry(outcome.group)
            .or_default()
            .entry(key)
            .or_default() += 1;
    }
    table
}

/// The report of a run: a line for each group with its scenarios and the reasons they are red, and what is wrong with the run.
pub fn report(outcomes: &[Outcome], selection: Selection) -> (String, Vec<String>) {
    let table = tally(outcomes);
    let mut text = String::new();
    let mut problems = Vec::new();
    text.push_str(&format!(
        "{:<30} {:>5}  reasons (a row is a scenario, or one example of an outline)\n",
        "group", "rows"
    ));
    for group in Group::ALL {
        let Some(reasons) = table.get(&group) else {
            continue;
        };
        let total: usize = reasons.values().sum();
        let said: Vec<String> = reasons
            .iter()
            .map(|(why, n)| format!("{n} {why}"))
            .collect();
        text.push_str(&format!(
            "{:<30} {:>5}  {}\n",
            group.title(),
            total,
            said.join(", ")
        ));
    }
    for outcome in outcomes {
        match (selection, outcome.passed, outcome.why) {
            (Selection::Pending, true, _) => problems.push(format!(
                "PASSES while @pending, so lift the tag: {}",
                outcome.id()
            )),
            (Selection::All, true, _) => problems.push(format!(
                "PASSES against a program that is not ctxloom-next: {}",
                outcome.id()
            )),
            (_, false, Some(Why::NoStep)) if selection == Selection::Pending => problems.push(
                format!("has no step: {} ({})", outcome.id(), outcome.message),
            ),
            (Selection::Ready, false, _) => problems.push(format!(
                "FAILS though it is not @pending: {} ({})",
                outcome.id(),
                outcome.message
            )),
            _ => {}
        }
    }
    (text, problems)
}

/// Every step of every scenario of the feature files in `dir`, outlines expanded, as `(scenario, step text)`.
pub fn all_steps(dir: &Path) -> Vec<(String, String)> {
    use cucumber::feature::Ext as _;
    use cucumber::gherkin::{Feature, GherkinEnv};
    let mut found = Vec::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "feature"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    for file in files {
        let Ok(feature) = Feature::parse_path(&file, GherkinEnv::default()) else {
            continue;
        };
        let Ok(feature) = crate::parser::join_spaced_placeholders(feature).expand_examples() else {
            continue;
        };
        let background: Vec<String> = feature
            .background
            .iter()
            .flat_map(|b| b.steps.iter().map(|s| s.value.clone()))
            .collect();
        let rules = feature.rules.iter().map(|r| (Some(r), &r.scenarios));
        let loose = std::iter::once((None, &feature.scenarios));
        for (rule, scenarios) in loose.chain(rules) {
            for scenario in scenarios {
                let group = group_of(&rule_tag(rule), &scenario.name);
                let name = format!(
                    "{}:{}",
                    file.file_name()
                        .map_or(String::new(), |n| n.to_string_lossy().into_owned()),
                    scenario.position.line
                );
                for step in background
                    .iter()
                    .chain(scenario.steps.iter().map(|s| &s.value))
                {
                    found.push((format!("{group:?} {name} {}", scenario.name), step.clone()));
                }
            }
        }
    }
    found
}

/// The steps that no sentence matches or whose words are not in its grammar, each once, with the scenarios that have it.
pub fn steps_without_a_step(dir: &Path) -> BTreeMap<String, Vec<String>> {
    let mut missing: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (scenario, text) in all_steps(dir) {
        if let Err(failure) = sentences::validate(&text) {
            missing
                .entry(failure.to_string())
                .or_default()
                .push(scenario);
        }
    }
    missing
}
