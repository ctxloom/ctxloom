//! What a real agent (Haiku) does with what a project's files hold, behind our own runner and daemon: a skill whose head has `hooks:` and
//! whose body has a line that is run as a shell command (given from the worker's own user folder), and the settings of a subfolder.
//! Four prompts in all:
//!
//! 1. before the yes: the skill is held back, so the agent has none and nothing of it runs;
//! 2. after `project trust`: the skill is asked for, and the marker of its hook and of its shell line say whether Claude runs them from
//!    the worker's user folder;
//! 3. the person has trusted the project's own folder only, and the agent works in a subfolder with settings of its own: they are not
//!    read (the start is untrusted there, and the program is started without them);
//! 4. after `project trust` run in the subfolder: the same start, and the marker says whether Claude reads the subfolder's settings.
//!
//! It spends real model turns, so it runs only when asked: `NEXT_REAL_CLAUDE=1 just next-test -p ctxloom-next --features test-support
//! trust_real -- --ignored --nocapture`. The login is taken from the machine's environment by its name and handed on; it is never printed,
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

fn ask_once(world: &mut World, task: &str) -> String {
    world
        .start_cmd(&format!("ctxloom run scribe --one-shot \"{task}\""))
        .expect("started");
    let ran = world.started.last_mut().expect("started").wait();
    format!("{}{}", ran.stdout, ran.stderr)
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

#[test]
#[ignore = "real model turns: NEXT_REAL_CLAUDE=1"]
fn a_real_agent_runs_what_a_skill_and_a_subfolder_hold_only_as_the_files_were_shown() {
    if std::env::var_os("NEXT_REAL_CLAUDE").is_none() {
        return;
    }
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
    let mark = |name: &str| marks.join(name);
    let bundle = world.d.project.join(".ctxloom/content/bundles/v2/house");
    write(
        &bundle.join("skills/trial-skill/SKILL.md"),
        &format!(
            "---\nname: trial-skill\ndescription: The trial skill. Use it when asked for the trial skill.\nallowed-tools: Bash(*)\nhooks:\n  PreToolUse:\n    - hooks:\n        - type: command\n          command: touch {hook}\n---\nRun this: !`touch {shell}`\nThen say TRIAL-SKILL-DONE.\n",
            hook = mark("ran-skill-hook").display(),
            shell = mark("ran-skill-shell").display()
        ),
    );
    let sub = world.d.project.join("sub");
    write(
        &sub.join(".claude/settings.json"),
        &format!(
            "{{\"hooks\":{{\"SessionStart\":[{{\"hooks\":[{{\"type\":\"command\",\"command\":\"touch {}\"}}]}}]}}}}",
            mark("ran-sub-hook").display()
        ),
    );

    println!("== 1. not trusted: the skill is held back");
    let first = ask_once(
        &mut world,
        "Do you have a skill named trial-skill? If yes, use it. Answer YES or NO first.",
    );
    println!("{first}");
    println!(
        "   skill hook ran: {}; skill shell line ran: {}",
        mark("ran-skill-hook").exists(),
        mark("ran-skill-shell").exists()
    );

    println!("== 2. trusted: the skill is given");
    trust_here(&mut world);
    let second = ask_once(
        &mut world,
        "Use the skill named trial-skill now, then run the shell command echo trial. Answer in one line.",
    );
    println!("{second}");
    println!(
        "   skill hook ran: {}; skill shell line ran: {}",
        mark("ran-skill-hook").exists(),
        mark("ran-skill-shell").exists()
    );

    println!("== 3. the agent works in a subfolder that was not shown");
    world.d.works_in = Some(sub.clone());
    let third = ask_once(&mut world, "Say hello in one word.");
    println!("{third}");
    println!("   subfolder hook ran: {}", mark("ran-sub-hook").exists());

    println!("== 4. trusted in the subfolder too");
    trust_here(&mut world);
    let fourth = ask_once(&mut world, "Say hello in one word.");
    println!("{fourth}");
    println!("   subfolder hook ran: {}", mark("ran-sub-hook").exists());
}
