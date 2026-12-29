use super::splice;

#[test]
fn the_blocks_that_the_daemon_put_in_are_replaced_by_those_with_the_companions_among_them() {
    assert_eq!(
        splice("A\n\nB", "A\n\nB", "A\n\nC\n\nB"),
        Some("A\n\nC\n\nB".to_owned())
    );
}

#[test]
fn what_stands_before_the_blocks_stays_and_a_blank_line_stays_between() {
    let told = "You are x, a child of y.";
    assert_eq!(
        splice(&format!("{told}\n\nA"), "A", "A\n\nC"),
        Some(format!("{told}\n\nA\n\nC"))
    );
}

#[test]
fn a_role_without_fragments_is_given_the_companions_after_what_it_is_told() {
    assert_eq!(splice("told", "", "C"), Some("told\n\nC".to_owned()));
    assert_eq!(splice("", "", "C"), Some("C".to_owned()));
    // And nothing to add adds nothing, not even a blank line.
    assert_eq!(splice("told", "", ""), Some("told".to_owned()));
}

#[test]
fn guidance_that_does_not_end_with_what_the_daemon_gave_is_left_as_it_is() {
    assert_eq!(splice("other", "A", "A\n\nC"), None);
}

#[test]
fn a_start_that_a_lost_guard_of_a_companion_ended_is_known_for_what_it_is_and_another_is_not() {
    let lost = super::refused(&format!(
        "{}: the hook acme/no-push cannot be carried by claude-code",
        worker_ports::GUARD_LOST
    ));
    assert_eq!(
        super::guard_lost(&lost).as_deref(),
        Some("the hook acme/no-push cannot be carried by claude-code")
    );
    assert_eq!(super::guard_lost(&super::refused("it was not asked")), None);
}

/// A run whose settings or library cannot be read when the companions are to be asked has no companion's guard to go on with: it is
/// refused as a lost guard is, so that the inbox says it, and not left to the standard error of the process.
mod unreadable {
    use std::sync::Arc;

    use test_dir::TestDir;

    #[allow(
        clippy::disallowed_methods,
        reason = "a test writes to its own directory"
    )]
    fn put(dir: &TestDir, path: &str, text: &str) {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a test makes its own data directory"
    )]
    fn started(dir: &TestDir) -> Result<(), crate::error::Failure> {
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).expect("a data directory");
        let places = worker_host::Places::at(&data).expect("places");
        let fs: Arc<dyn file_system::Fs> =
            Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
        let env = process_env::EnvSnapshot::of([
            ("PATH", "/nonexistent"),
            ("HOME", dir.path().join("account").to_str().unwrap()),
        ]);
        let seams = crate::seams::Seams::real();
        let host = crate::runner::life::Host {
            env: &env,
            fs,
            places: &places,
            seams: &seams,
            agent_env: std::collections::BTreeMap::new(),
        };
        let mut order = runner_wire::wire::Order {
            loadout: Some(words::wire::Loadout {
                role: "dev".into(),
                folder: "/work".into(),
                library_folder: dir.path().join("project").display().to_string(),
                library_home: dir.path().join("account/.ctxloom").display().to_string(),
                guidance: "g".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime")
            .block_on(super::super::start(&host, &mut order))
            .map(|_| ())
    }

    #[test]
    fn settings_that_cannot_be_read_refuse_the_start_as_a_lost_guard() {
        let dir = TestDir::new("asked-settings");
        put(&dir, "data/config.json", "{ not json");
        let failure = started(&dir).expect_err("the start went on without knowing the companions");
        assert!(super::super::guard_lost(&failure).is_some());
    }

    #[test]
    fn a_library_that_cannot_give_the_role_refuses_the_start_when_a_companion_is_registered() {
        let dir = TestDir::new("asked-library");
        put(
            &dir,
            "account/.ctxloom/library/config.yaml",
            "schema_version: 10\ncompanions:\n  acme: {}\n",
        );
        put(
            &dir,
            "project/.ctxloom/config.yaml",
            "schema_version: 10\nagents:\n  dev:\n    engine: claude-code\n    profiles: [nosuch]\n    runtime: host\n",
        );
        let failure = started(&dir).expect_err("the start went on without the companions' guards");
        assert!(super::super::guard_lost(&failure).is_some());
    }
}
