use super::*;

#[test]
fn a_command_of_a_program_that_is_not_built_says_so_and_starts_nothing() {
    let mut driver = Driver::new();
    driver.program = None;
    let failure = driver
        .run(&["seat".into(), "list".into()])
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
        .insert(seat_config::ASK_WAIT.into(), "120".into());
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
    let settings = seat_config::read_settings(&os, &driver.data)
        .expect("the settings read as the program reads them");
    assert_eq!(settings.ask_wait, Duration::from_secs(120));
    assert!(settings.allow_prompts_off_on_host);
    let read = seat_config::read_role(&os, &driver.data, "reviewer")
        .expect("the role reads as the program reads it")
        .expect("it is there");
    assert_eq!(read.role.name, "reviewer");
    let role: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(layout::role_file(&driver.data, "reviewer")).expect("role"),
    )
    .expect("json");
    assert_eq!(role["place"], "host");
    let guidance = role["guidance"][0].as_str().expect("path");
    assert_eq!(
        std::fs::read_to_string(guidance).expect("guidance"),
        "be kind"
    );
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
