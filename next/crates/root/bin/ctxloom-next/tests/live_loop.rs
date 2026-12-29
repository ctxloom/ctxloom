//! The whole loop with real Claude (Haiku) through the built program, a throwaway home and data directory, and the login handed on by
//! its name: a real orchestrator in a terminal launches a real child with `child_launch`; the child works in its worktree and reports
//! with `message_send`; a permission that the child asks for goes to the person's inbox and its answer comes back; a stop and a resume
//! of the child go on in the same conversation; and the worker list says idle in the end, also after an interrupt.
//!
//! It spends real model turns, so it runs only when asked: `NEXT_REAL_CLAUDE=1 just next-test -p ctxloom-next --features test-support
//! --run-ignored only --no-capture live_loop`. Nothing is printed of the login.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    clippy::print_stdout,
    clippy::too_many_lines,
    reason = "a probe of a real program: its commands, waits and report are its own, and the loop is told in one piece"
)]

use std::time::{Duration, Instant};

use next_acceptance::world::World;

const MODEL: &str = "claude-haiku-5-5";
const ORCHESTRATOR: &str = "calm-amber-wren";
const CHILD: &str = "brisk-copper-moth";

fn real_claude() -> std::path::PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|d| d.join("claude"))
        .find(|p| p.is_file())
        .expect("claude on the PATH")
}

fn say(world: &mut World, line: &str) -> String {
    world.cmd(line).expect("a command");
    let ran = world.last().expect("ran");
    format!("{}{}", ran.stdout, ran.stderr)
}

/// What a terminal shows now, without its escape sequences: the last of it.
fn plain(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    for d in chars.by_ref() {
                        if d.is_ascii_alphabetic() {
                            break;
                        }
                    }
                }
                Some(']') => {
                    for d in chars.by_ref() {
                        if d == '\u{7}' {
                            break;
                        }
                    }
                }
                _ => {
                    chars.next();
                }
            }
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    let chars: Vec<char> = out.chars().collect();
    chars[chars.len().saturating_sub(1800)..].iter().collect()
}

fn until(
    world: &mut World,
    screen: &dyn Fn() -> String,
    what: &str,
    limit: u64,
    command: &str,
    holds: impl Fn(&str) -> bool,
) -> String {
    let end = Instant::now() + Duration::from_secs(limit);
    loop {
        let said = say(world, command);
        if holds(&said) {
            return said;
        }
        if Instant::now() >= end {
            println!(
                "-- not within {limit} s: {what}\n{said}\n== screen\n{}",
                plain(&screen())
            );
            panic!("not within {limit} s: {what}");
        }
        std::thread::sleep(Duration::from_millis(1500));
    }
}

#[test]
#[ignore = "real model turns: NEXT_REAL_CLAUDE=1"]
fn a_real_orchestrator_and_a_real_child_do_the_whole_loop() {
    if std::env::var_os("NEXT_REAL_CLAUDE").is_none() {
        return;
    }
    let mut world = World::new();
    world.d.pass_login = true;
    world.set_setting(next_acceptance::driver::layout::PROMPTS_OFF_ON_HOST, "true");
    let program = real_claude();
    for (name, prompts_off) in [("orchestrator", true), ("worker", false)] {
        let role = world.role(name);
        role.program = Some(program.clone());
        role.model = MODEL.into();
        role.prompts_off = prompts_off;
    }
    world.name_worker(ORCHESTRATOR);
    world.name_worker(CHILD);
    world.d.write_files();
    let mut terminal = world
        .d
        .terminal(&["run".into(), "orchestrator".into()])
        .expect("a terminal");
    // The terminal of a real program: what it shows is read until it is ready for a line.
    std::thread::sleep(Duration::from_secs(12));
    println!(
        "== the orchestrator's screen\n{}",
        plain(&terminal.screen())
    );
    terminal
        .type_text(
            "Call the ctxloom tool child_launch with role worker and the task: Run the shell command `touch made.txt` with the Bash tool, then send the word DONE to me with the ctxloom tool message_send. Then say OK.",
        )
        .expect("typed");
    std::thread::sleep(Duration::from_secs(2));
    terminal.type_text("\r").expect("entered");
    until(
        &mut world,
        &|| terminal.screen(),
        "the child is listed",
        120,
        "ctxloom worker list",
        |s| s.contains(CHILD),
    );
    println!("== list\n{}", say(&mut world, "ctxloom worker list"));
    // The child asks for the permission to run its command: that goes to the person's inbox.
    let inbox = until(
        &mut world,
        &|| terminal.screen(),
        "the child's permission is in the inbox",
        150,
        "ctxloom inbox list",
        |s| !s.contains("empty") && s.contains(CHILD),
    );
    println!("== inbox\n{inbox}");
    let entry = inbox
        .lines()
        .find(|l| l.contains(CHILD))
        .and_then(|l| l.split_whitespace().next())
        .expect("an entry")
        .to_owned();
    println!(
        "== entry\n{}",
        say(&mut world, &format!("ctxloom inbox show {entry}"))
    );
    println!(
        "== answered\n{}",
        say(
            &mut world,
            &format!("ctxloom inbox answer {entry} allow-once")
        )
    );
    // Its answer comes back to the child: the command runs in the child's worktree, and the child reports.
    let made = world.d.data.join("trees").join(CHILD).join("made.txt");
    let end = Instant::now() + Duration::from_secs(120);
    while !made.exists() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(
        made.exists(),
        "the child did not run its command in its worktree after the answer"
    );
    let reported = until(
        &mut world,
        &|| terminal.screen(),
        "the orchestrator has the report",
        120,
        &format!("ctxloom worker transcript {ORCHESTRATOR}"),
        |s| s.contains(&format!("{CHILD} ->")) && s.contains("DONE"),
    );
    println!("== the orchestrator's transcript\n{reported}");
    until(
        &mut world,
        &|| terminal.screen(),
        "the child is idle",
        60,
        "ctxloom worker list",
        |s| {
            s.lines()
                .any(|l| l.starts_with(CHILD) && l.contains("idle"))
        },
    );
    // A stop and a resume go on in the same conversation.
    say(&mut world, &format!("ctxloom worker stop {CHILD}"));
    until(
        &mut world,
        &|| terminal.screen(),
        "the child is stopped",
        60,
        "ctxloom worker list",
        |s| {
            s.lines()
                .any(|l| l.starts_with(CHILD) && l.contains("stopped"))
        },
    );
    world.resume_from_another_terminal(CHILD).expect("a resume");
    say(
        &mut world,
        &format!("ctxloom worker send {CHILD} wake \"Reply only AGAIN.\""),
    );
    let again = until(
        &mut world,
        &|| terminal.screen(),
        "the resumed child answers",
        120,
        &format!("ctxloom worker transcript {CHILD}"),
        |s| s.contains("AGAIN"),
    );
    println!("== the child's transcript after the resume\n{again}");
    let conversations = std::fs::read_dir(
        world
            .d
            .data
            .join("workers")
            .join(CHILD)
            .join("home/projects")
            .read_dir()
            .expect("projects")
            .next()
            .expect("a folder")
            .expect("entry")
            .path(),
    )
    .expect("the folder")
    .filter(|e| {
        e.as_ref()
            .is_ok_and(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
    })
    .count();
    assert_eq!(
        conversations, 1,
        "the resume went on in the same conversation"
    );
    // An interrupt, and the list says idle in the end.
    say(
        &mut world,
        &format!(
            "ctxloom worker send {CHILD} wake \"Count from 1 to 300, one number to a line, slowly.\""
        ),
    );
    std::thread::sleep(Duration::from_secs(5));
    say(
        &mut world,
        &format!("ctxloom worker send {CHILD} interrupt \"Reply only STOPPED.\""),
    );
    until(
        &mut world,
        &|| terminal.screen(),
        "the interrupted child answers",
        120,
        &format!("ctxloom worker transcript {CHILD}"),
        |s| s.contains("STOPPED"),
    );
    let _after_interrupt = until(
        &mut world,
        &|| terminal.screen(),
        "the child is idle after the interrupt",
        60,
        "ctxloom worker list",
        |s| {
            s.lines()
                .any(|l| l.starts_with(CHILD) && l.contains("idle"))
        },
    );
    // A clear: the new conversation begins with nothing to be given, is shown idle, and answers the next message.
    say(&mut world, &format!("ctxloom worker clear {CHILD}"));
    until(
        &mut world,
        &|| terminal.screen(),
        "the cleared child is idle",
        60,
        "ctxloom worker list",
        |s| {
            s.lines()
                .any(|l| l.starts_with(CHILD) && l.contains("idle"))
        },
    );
    say(
        &mut world,
        &format!("ctxloom worker send {CHILD} wake \"Reply only CLEARED.\""),
    );
    let cleared = until(
        &mut world,
        &|| terminal.screen(),
        "the cleared child answers",
        120,
        &format!("ctxloom worker transcript {CHILD}"),
        |s| s.contains("CLEARED"),
    );
    println!("== the child after the clear\n{cleared}");
    let last = until(
        &mut world,
        &|| terminal.screen(),
        "the child is idle after the clear",
        60,
        "ctxloom worker list",
        |s| {
            s.lines()
                .any(|l| l.starts_with(CHILD) && l.contains("idle"))
        },
    );
    println!("== the end\n{last}");
}

/// A real child with a small task, told only the approved text, reports by itself with `message_send`: the task asks nothing of
/// the tool but the word to send, and says nothing of how a child reports. One real orchestrator, one real child, Haiku.
#[test]
#[ignore = "real model turns: NEXT_REAL_CLAUDE=1"]
fn a_real_child_told_only_the_approved_text_reports_with_message_send() {
    if std::env::var_os("NEXT_REAL_CLAUDE").is_none() {
        return;
    }
    let mut world = World::new();
    world.d.pass_login = true;
    world.set_setting(next_acceptance::driver::layout::PROMPTS_OFF_ON_HOST, "true");
    let program = real_claude();
    for (name, prompts_off) in [("orchestrator", true), ("worker", false)] {
        let role = world.role(name);
        role.program = Some(program.clone());
        role.model = MODEL.into();
        role.prompts_off = prompts_off;
    }
    world.name_worker(ORCHESTRATOR);
    world.name_worker(CHILD);
    world.d.write_files();
    let mut terminal = world
        .d
        .terminal(&["run".into(), "orchestrator".into()])
        .expect("a terminal");
    std::thread::sleep(Duration::from_secs(12));
    terminal
        .type_text(
            "Call the ctxloom tool child_launch with role worker and the task: The word is PELICAN. Then say OK.",
        )
        .expect("typed");
    std::thread::sleep(Duration::from_secs(2));
    terminal.type_text("\r").expect("entered");
    until(
        &mut world,
        &|| terminal.screen(),
        "the child is listed",
        120,
        "ctxloom worker list",
        |s| s.contains(CHILD),
    );
    // What the child was told is the file its program was started with, and holds the approved words and nothing else.
    let told = std::fs::read_to_string(
        world
            .d
            .data
            .join("workers")
            .join(CHILD)
            .join("home/ctxloom-context.md"),
    )
    .expect("the text the child was started with");
    let folder = world.d.data.join("trees").join(CHILD);
    let approved = format!(
        "You are {CHILD}, a child of {ORCHESTRATOR}. Only message_send reaches {ORCHESTRATOR}: send it your results, questions and blockers. Your plain answers reach nobody.\nYou work in {}, your own git worktree, on branch ctxloom/{CHILD}.",
        folder.display()
    );
    assert_eq!(told.trim_end().replace("/,", ","), approved, "{told}");
    // It has to be there to be told the task, and the report is its own doing: nothing else told it how.
    let reported = until(
        &mut world,
        &|| terminal.screen(),
        "the orchestrator has the report",
        150,
        &format!("ctxloom worker transcript {ORCHESTRATOR}"),
        |s| s.contains(&format!("{CHILD} ->")) && s.contains("PELICAN"),
    );
    println!("== the orchestrator's transcript\n{reported}");
}
