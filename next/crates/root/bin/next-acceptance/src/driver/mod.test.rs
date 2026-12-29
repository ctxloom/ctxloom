use super::*;

#[path = "../../../ctxloom-next/src/claude_mode.rs"]
mod claude_mode;
use claude_mode::claude_mode;

#[test]
fn a_command_of_a_program_that_is_not_built_says_so_and_starts_nothing() {
    let mut driver = Driver::new();
    driver.program = None;
    let failure = driver
        .run(&["worker".into(), "list".into()])
        .expect_err("no program");
    assert_eq!(failure.why, Why::NoDaemon);
    assert!(failure.text.contains("is not built"));
}

#[test]
fn a_home_in_which_nothing_runs_has_nothing_to_wait_for() {
    let driver = Driver::new();
    assert!(driver.live().is_empty());
    assert_eq!(
        driver
            .assert_something_runs("an agent")
            .expect_err("nothing")
            .why,
        Why::NoDaemon
    );
    assert!(!driver.daemon_serves());
}

#[test]
fn a_process_with_the_home_of_the_test_is_found_and_ended_by_the_driver() {
    let mut driver = Driver::new();
    let mut child = Command::new("sleep")
        .arg("60")
        .env("HOME", &driver.home)
        .stdin(Stdio::null())
        .spawn()
        .expect("sleep");
    let pid = child.id();
    assert!(
        driver.live().iter().any(|p| p.pid == pid),
        "found by its HOME"
    );
    driver.kill_everything();
    child.wait().expect("ended");
    assert!(!driver.is_alive(pid));
}

#[test]
fn the_files_a_scenario_sets_are_where_the_program_reads_them() {
    let mut driver = Driver::new();
    driver.names = vec!["brisk-copper-moth".into()];
    driver
        .settings
        .insert(worker_config::ASK_WAIT.into(), "120".into());
    driver
        .settings
        .insert(layout::PROMPTS_OFF_ON_HOST.into(), "true".into());
    let mut role = RoleSpec::new("reviewer", &driver.agent_program_for("reviewer"));
    role.guidance = vec!["be kind".into()];
    driver.roles.push(role);
    driver.write_files();
    assert_eq!(
        std::fs::read_to_string(driver.test.join("names")).expect("names"),
        "brisk-copper-moth"
    );
    // The program's own reader reads what the harness wrote, strictly: the same keys, one definition.
    let os = file_system_for_test();
    let settings = worker_config::read_settings(&os, &driver.data)
        .expect("the settings read as the program reads them");
    assert_eq!(settings.ask_wait, Duration::from_secs(120));
    assert!(settings.allow_prompts_off_on_host);
    // A role is an entry of the person's `agents:`, and its guidance the fragments of a bundle that its profile names.
    let config =
        std::fs::read_to_string(driver.home.join(".ctxloom/library/config.yaml")).expect("config");
    assert!(
        config.contains(
            "  reviewer:\n    engine: claude-code\n    profiles: [reviewer]\n    runtime: host\n"
        ),
        "{config}"
    );
    assert!(!layout::role_file(&driver.data, "reviewer").exists());
    assert_eq!(
        std::fs::read_to_string(
            driver
                .project
                .join(".ctxloom/content/bundles/v2/guidance-reviewer/fragments/g00.md")
        )
        .expect("guidance"),
        "be kind\n"
    );
}

/// A role that says "same folder" is the one that is still a file of the data directory, read by the program's own reader.
#[test]
fn a_role_that_says_same_folder_is_still_a_file_that_the_programs_reader_reads() {
    let mut driver = Driver::new();
    let mut role = RoleSpec::new("worker", &driver.agent_program_for("worker"));
    role.same_folder = true;
    driver.roles.push(role);
    driver.write_files();
    let read =
        worker_config::read_role(&file_system_for_test(), &driver.data, "worker", claude_mode)
            .expect("the role reads as the program reads it")
            .expect("it is there");
    assert!(read.role.same_folder);
    let config =
        std::fs::read_to_string(driver.home.join(".ctxloom/library/config.yaml")).expect("config");
    assert!(!config.contains("worker:"), "{config}");
}

/// The role the scenarios write for "its prompts are off" is read as prompts off by the program's own reader: the stand-in carries
/// the mode in the form that takes effect in the file the program is given, not in one that the program's reader ignores.
#[test]
fn a_role_with_its_prompts_off_says_the_mode_in_the_form_that_takes_effect() {
    let mut driver = Driver::new();
    let mut role = RoleSpec::new("developer", &driver.agent_program_for("developer"));
    role.prompts_off = true;
    // The permissions are written as the permission words themselves, which the program's own reader calls prompts off.
    assert!(role
        .agents_entry()
        .contains("        permissions: {\"defaultMode\":\"bypassPermissions\"}\n"));
    assert_eq!(
        claude_mode(Some(&role.settings().to_string())),
        worker_ports::Mode::NoPrompts
    );
    driver.roles.push(role);
    driver.write_files();
    let config =
        std::fs::read_to_string(driver.home.join(".ctxloom/library/config.yaml")).expect("config");
    assert!(config.contains("bypassPermissions"), "{config}");
}

#[test]
fn a_role_that_says_no_place_writes_no_runtime_and_one_in_a_container_says_so() {
    let driver = Driver::new();
    let mut role = RoleSpec::new("reviewer", &driver.agent_program_for("reviewer"));
    role.no_place = true;
    assert!(!role.agents_entry().contains("runtime"));
    role.no_place = false;
    role.container = true;
    assert!(role
        .agents_entry()
        .contains("runtime:\n      use: container-rootless\n"));
}

#[test]
fn only_a_daemon_serve_is_a_daemon() {
    let argv = |words: &[&str]| words.iter().map(|w| (*w).to_string()).collect::<Vec<_>>();
    assert!(serves(&argv(&[
        "/b/ctxloom-next",
        "--data",
        "/d",
        "daemon",
        "serve"
    ])));
    assert!(!serves(&argv(&["/b/ctxloom-next", "daemon", "status"])));
    assert!(!serves(&argv(&[
        "/b/ctxloom-next",
        "daemon",
        "stop",
        "--with-agents"
    ])));
    assert!(!serves(&argv(&["/b/ctxloom-next", "supervise"])));
}

fn file_system_for_test() -> impl file_system::Fs {
    file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system")
}

// --- the homes of tests that are gone -----------------------------------------------------------------------------------------------

/// A home as a test leaves it, named by the number of the test process and made by hand: with a process of its own in it, which
/// carries the home in its environment and works in its folder.
#[allow(
    clippy::disallowed_methods,
    reason = "a test crate: the home and its process are the test's own"
)]
fn left_home(owner: u32, n: u32) -> (std::path::PathBuf, std::process::Child) {
    let root = std::env::temp_dir().join(format!("next-acceptance-{owner}-{n}"));
    for dir in ["home", "test", "data"] {
        std::fs::create_dir_all(root.join(dir)).expect("a folder of the home");
    }
    let child = std::process::Command::new("sleep")
        .arg("600")
        .env("HOME", root.join("home"))
        .current_dir(&root)
        .spawn()
        .expect("a process left in the home");
    (root, child)
}

/// The number of a process that has ended and been waited for: no test is that now.
fn dead_number() -> u32 {
    let mut child = std::process::Command::new("true").spawn().expect("true");
    let pid = child.id();
    child.wait().expect("ended");
    pid
}

fn gone(child: &mut std::process::Child) -> bool {
    // Waited for here, so that it is not a zombie of this test.
    std::thread::sleep(Duration::ZERO);
    child.try_wait().expect("waitable").is_some()
}

/// A home of a test process that is gone is ended and removed when a `Driver` is made; the home of a test that lives is not touched,
/// and a number that was given out again (a living process that began after the home was last touched) does not keep a home.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test crate: the homes are the test's own"
)]
fn a_driver_ends_and_removes_the_homes_of_tests_that_are_gone_and_no_other() {
    let (dead, mut left) = left_home(dead_number(), 0);
    let (living, mut kept) = left_home(std::process::id(), 900_001);
    // A number given out again: this very process, but the home was last touched before it began.
    let (reused, mut stale) = left_home(std::process::id(), 900_002);
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(10 * 365 * 86_400);
    std::fs::File::open(&reused)
        .and_then(|f| f.set_modified(long_ago))
        .expect("the home's time is set back");
    let _driver = Driver::new();
    assert!(!dead.exists(), "the home of a gone test was left");
    assert!(gone(&mut left), "its process runs still");
    assert!(
        !reused.exists(),
        "a home whose number was given out again was kept"
    );
    assert!(gone(&mut stale), "its process runs still");
    assert!(living.exists(), "the home of a living test was removed");
    assert!(
        !gone(&mut kept),
        "the process of a living test's home was ended"
    );
    kept.kill().expect("ended");
    kept.wait().expect("waited");
    std::fs::remove_dir_all(&living).expect("removed");
}

/// The moments of one worker that the scenarios name are the ones the program reaches: one spelling, in the program's `of_worker`.
#[test]
fn the_scenarios_name_the_moments_of_a_worker_as_the_program_does() {
    use super::layout::moments;
    use worker_ports::Moment;
    let worker = "brisk-copper-moth";
    for (named, what) in [
        (moments::handover_recorded(worker), "handover-recorded"),
        (moments::handover_made(worker), "handover-made"),
        (
            moments::agent_receives(worker, "guidance"),
            "agent-receives-guidance",
        ),
        (
            moments::agent_receives(worker, "message"),
            "agent-receives-message",
        ),
        (moments::runner_busy(worker), "held"),
        (moments::end_recorded(worker), "end-recorded"),
        (moments::before_launch(worker), "before-launch"),
    ] {
        assert_eq!(named, Moment::of_worker(worker, what).name());
    }
}

#[test]
fn a_program_that_a_test_gives_a_role_of_agents_is_passed_on_by_the_claude_of_the_path_by_the_model_of_the_role(
) {
    let mut driver = Driver::new();
    let mine = driver.bin.join("my-program");
    let mut quick = RoleSpec::new("quick", &mine);
    quick.model = "model-of-quick".into();
    driver.roles.push(quick);
    driver
        .roles
        .push(RoleSpec::new("plain", &driver.agent_program_for("plain")));
    driver.write_files();
    let script =
        std::fs::read_to_string(driver.bin.join("claude")).expect("the claude of the path");
    assert!(script.contains("'model-of-quick') exec '"), "{script}");
    assert!(
        script.contains(&format!("exec '{}' \"$@\"", mine.display())),
        "{script}"
    );
    assert!(
        !script.contains("model-of-plain"),
        "a role with its own stand-in is not picked: {script}"
    );
}

#[test]
fn a_program_that_is_not_there_takes_claude_off_the_path_of_the_command_that_starts_that_role() {
    let mut driver = Driver::new();
    let mut gone = RoleSpec::new("gone", &driver.bin.join("not-yet"));
    gone.program = Some(driver.bin.join("not-yet"));
    driver.roles.push(gone);
    driver
        .roles
        .push(RoleSpec::new("plain", &driver.agent_program_for("plain")));
    let path_of = |driver: &Driver, args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        driver
            .env_for(&args)
            .into_iter()
            .find(|(k, _)| k == "PATH")
            .expect("PATH")
            .1
    };
    let bin = driver.bin.display().to_string();
    assert!(!path_of(&driver, &["run", "gone"]).contains(&bin));
    assert!(path_of(&driver, &["run", "plain"]).contains(&bin));
    assert!(path_of(&driver, &["worker", "resume", "x"]).contains(&bin));
}

#[test]
#[should_panic(expected = "cannot tell them apart")]
fn two_roles_with_one_model_and_two_programs_fail_loudly_and_are_not_dropped() {
    let mut driver = Driver::new();
    for (name, program) in [("a", "one"), ("b", "two")] {
        let mut role = RoleSpec::new(name, &driver.bin.join(program));
        role.model = "same".into();
        driver.roles.push(role);
    }
    driver.write_files();
}
