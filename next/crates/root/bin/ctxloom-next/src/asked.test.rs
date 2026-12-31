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

    /// Asks for the companions of the role `dev` as the start-maker does: what the start does not go on with is the answer.
    fn started(dir: &TestDir) -> Result<(), String> {
        let data = dir.path().join("data");
        let fs: Arc<dyn file_system::Fs> =
            Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
        let env = process_env::EnvSnapshot::of([
            ("PATH", "/nonexistent"),
            ("HOME", dir.path().join("account").to_str().unwrap()),
        ]);
        let at = crate::asked::Where::of(&fs, &env, &data);
        let project = dir.path().join("project").display().to_string();
        let home = dir.path().join("account/.ctxloom").display().to_string();
        crate::asked::gather(
            &at,
            &crate::asked::Wants {
                role: "dev",
                folder: &project,
                trusted: false,
                library_home: &home,
            },
        )
        .map(|_| ())
    }

    #[test]
    fn settings_that_cannot_be_read_refuse_the_start_as_a_lost_guard() {
        let dir = TestDir::new("asked-settings");
        put(&dir, "data/config.json", "{ not json");
        let failure = started(&dir).expect_err("the start went on without knowing the companions");
        assert!(failure.contains(worker_ports::GUARD_LOST), "{failure}");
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
        assert!(failure.contains(worker_ports::GUARD_LOST), "{failure}");
    }
}
