//! What a real agent (Haiku) does with what a project's files hold, behind our own runner and daemon: a skill whose head has `hooks:` and
//! whose body has a line that is run as a shell command (given from the worker's own user folder), and the settings of a subfolder.
//! Four prompts in all, one in each test:
//!
//! 1. before the yes: the skill is held back, so the agent has none and nothing of it runs;
//! 2. after `project trust`: the skill is asked for, and the marker of its hook and of its shell line say whether Claude runs them from
//!    the worker's user folder;
//! 3. the person has trusted the project's own folder only, and the agent works in a subfolder with settings of its own: they are not
//!    read (the start is untrusted there, and the program is started without them);
//! 4. after `project trust` run in the subfolder: the same start, and the marker says whether Claude reads the subfolder's settings.
//!
//! It spends real model turns, so it runs only when asked: `NEXT_REAL_CLAUDE=1 just next-test -p ctxloom-next --features test-support
//! --run-ignored only --no-capture real_trial`. The login is taken from the machine's environment by its name and handed on; it is never printed,
//! written or read back. The home, the data directory and the project are the test's own.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    clippy::print_stdout,
    reason = "a probe of a real program: its commands, waits and report are its own"
)]

use std::time::{Duration, Instant};

use next_acceptance::world::World;

const MODEL: &str = "claude-haiku-5-5";

/// The longest that a run is waited for.
const LONGEST: Duration = Duration::from_secs(75);

fn until(what: &str, limit: u64, mut holds: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(limit);
    while Instant::now() < end {
        if holds() {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    panic!("not within {limit} s: {what}");
}

fn write(path: &std::path::Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

/// The person asks the role `scribe` once, and waits for its end at most `LONGEST` (a run that waits for an answer to a question of the
/// program's is a finding, said, and not waited for): what it printed so far, or that it had not ended.
fn ask_once(world: &mut World, task: &str) -> String {
    world
        .start_cmd(&format!("ctxloom run scribe --one-shot \"{task}\""))
        .expect("started");
    world.wait_last_started_ended(LONGEST);
    match world.started.last().expect("started").peek() {
        Some(ran) => format!("{}{}", ran.stdout, ran.stderr),
        None => format!("(the run had not ended after {} s)", LONGEST.as_secs()),
    }
}

fn trust_here(world: &mut World) {
    let mut terminal = world
        .d
        .terminal(&["project".into(), "trust".into()])
        .expect("a terminal");
    terminal
        .wait(next_acceptance::driver::deadline(), |s| s.contains("[y/N]"))
        .expect("the question");
    terminal.type_line("y").expect("an answer");
    until("the yes was kept", 30, || {
        terminal.screen().contains("Trusted:")
    });
}

/// The project of the trial: a role `scribe` whose bundle brings a skill with a hook and a shell line, and a subfolder with settings of its
/// own whose hook marks that it ran. Returns the world, the subfolder, and where each marker is made.
fn trial() -> (World, std::path::PathBuf, std::path::PathBuf) {
    let mut world = World::new();
    world.d.pass_login = true;
    world.d.real_agent = true;
    world.set_setting("title.model", "");
    world.d.library.model = Some(MODEL.to_owned());
    world.d.library.fragment(
        "house",
        "naming",
        "Naming: name every variable after what it holds.",
    );
    world.d.library.role("scribe", &["house"]);
    world.d.ensure_project();
    world.role("scribe");
    world.d.library_roles.push("scribe".to_owned());
    world.d.library.write(&world.d.project);
    let marks = world.d.test.clone();
    let bundle = world.d.project.join(".ctxloom/content/bundles/v2/house");
    write(
        &bundle.join("skills/trial-skill/SKILL.md"),
        &format!(
            "---\nname: trial-skill\ndescription: The trial skill. Use it when asked for the trial skill.\nallowed-tools: Bash(*)\nhooks:\n  PreToolUse:\n    - hooks:\n        - type: command\n          command: touch {hook}\n---\nRun this: !`touch {shell}`\nThen say TRIAL-SKILL-DONE.\n",
            hook = marks.join("ran-skill-hook").display(),
            shell = marks.join("ran-skill-shell").display()
        ),
    );
    let sub = world.d.project.join("sub");
    write(
        &sub.join(".claude/settings.json"),
        &format!(
            "{{\"hooks\":{{\"SessionStart\":[{{\"hooks\":[{{\"type\":\"command\",\"command\":\"touch {}\"}}]}}]}}}}",
            marks.join("ran-sub-hook").display()
        ),
    );
    (world, sub, marks)
}

fn real() -> bool {
    std::env::var_os("NEXT_REAL_CLAUDE").is_some()
}

#[test]
#[ignore = "real model turns: NEXT_REAL_CLAUDE=1"]
fn real_trial_1_before_the_yes_the_skill_is_held_back() {
    if !real() {
        return;
    }
    let (mut world, _, marks) = trial();
    let said = ask_once(
        &mut world,
        "Do you have a skill named trial-skill? Answer YES or NO.",
    );
    println!("{said}");
    println!(
        "TRIAL 1: skill hook ran: {}; skill shell line ran: {}",
        marks.join("ran-skill-hook").exists(),
        marks.join("ran-skill-shell").exists()
    );
}

#[test]
#[ignore = "real model turns: NEXT_REAL_CLAUDE=1"]
fn real_trial_2_after_the_yes_the_skill_is_given_and_what_claude_runs_of_it() {
    if !real() {
        return;
    }
    let (mut world, _, marks) = trial();
    trust_here(&mut world);
    println!("TRIAL 2: trusted");
    let said = ask_once(
        &mut world,
        "Use the skill named trial-skill now. Answer in one line.",
    );
    println!("{said}");
    // What the run waits for, if it does: the person's inbox and her list of workers say it.
    for line in ["ctxloom inbox list", "ctxloom worker list"] {
        world.cmd(line).expect("a command");
        let ran = world.last().expect("it ran");
        println!("{line}:\n{}{}", ran.stdout, ran.stderr);
    }
    println!(
        "TRIAL 2: skill hook ran: {}; skill shell line ran: {}",
        marks.join("ran-skill-hook").exists(),
        marks.join("ran-skill-shell").exists()
    );
}

#[test]
#[ignore = "real model turns: NEXT_REAL_CLAUDE=1"]
fn real_trial_3_in_a_subfolder_that_was_not_shown_its_settings_are_not_read() {
    if !real() {
        return;
    }
    let (mut world, sub, marks) = trial();
    trust_here(&mut world);
    world.d.works_in = Some(sub);
    let said = ask_once(&mut world, "Say hello in one word.");
    println!("{said}");
    println!(
        "TRIAL 3: subfolder hook ran: {}",
        marks.join("ran-sub-hook").exists()
    );
}

#[test]
#[ignore = "real model turns: NEXT_REAL_CLAUDE=1"]
fn real_trial_4_in_a_subfolder_that_was_shown_and_trusted_what_claude_does_with_its_settings() {
    if !real() {
        return;
    }
    let (mut world, sub, marks) = trial();
    world.d.works_in = Some(sub);
    trust_here(&mut world);
    let said = ask_once(&mut world, "Say hello in one word.");
    println!("{said}");
    println!(
        "TRIAL 4: subfolder hook ran: {}",
        marks.join("ran-sub-hook").exists()
    );
}
