//! The commands of a bundle, the skills and the servers, and the names that are kept.

use super::*;
use crate::change::apply::Quiet;
use crate::change::work::tests::{put, read, rig, Rig};

fn fs() -> std::sync::Arc<dyn file_system::Fs> {
    std::sync::Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).unwrap())
}

fn run_it(rig: &Rig, command: Command) -> Result<Report, ChangeError> {
    run(&rig.writing(|t| t.to_string(), &Quiet), command, None)
}

fn house(rig: &Rig) -> std::path::PathBuf {
    rig.app.join("content/bundles/v2/house")
}

#[test]
fn test_a_command_of_a_bundle_is_created_edited_copied_and_removed_like_a_fragment() {
    let rig = rig("change-more-command");
    let file = house(&rig).join("prompts/review.md");

    run_it(
        &rig,
        Command::Item(FragmentChange::Create {
            bundle: "house".into(),
            name: Some("review".into()),
        }),
    )
    .unwrap();
    assert!(read(&file).is_some());
    run_it(
        &rig,
        Command::Item(FragmentChange::Copy {
            from: "house#commands/review".into(),
            to: "house#commands/review-too".into(),
        }),
    )
    .unwrap();
    assert_eq!(
        read(&house(&rig).join("prompts/review-too.md")),
        read(&file)
    );
    let refused = run_it(
        &rig,
        Command::Item(FragmentChange::Remove {
            reference: "house#commands/review".into(),
            yes: false,
        }),
    )
    .unwrap();
    assert!(refused.refused.is_some() && read(&file).is_some());
    run_it(
        &rig,
        Command::Item(FragmentChange::Remove {
            reference: "house#commands/review".into(),
            yes: true,
        }),
    )
    .unwrap();
    assert_eq!(read(&file), None);
}

#[test]
fn test_a_skill_is_copied_whole_with_its_script_and_the_script_still_runs() {
    let rig = rig("change-more-skill");
    run_it(
        &rig,
        Command::Skill(SkillChange::Create {
            bundle: "house".into(),
            name: "plum".into(),
            description: "plums".into(),
        }),
    )
    .unwrap();
    let script = house(&rig).join("skills/plum/run.sh");
    put(&script, "#!/bin/sh\necho plum\n");
    fs().set_permissions(&script, os::Mode::from_bits(0o755))
        .unwrap();

    run_it(
        &rig,
        Command::Skill(SkillChange::Copy {
            from: "house#skills/plum".into(),
            to: "house#skills/plum-too".into(),
        }),
    )
    .unwrap();

    let copy = house(&rig).join("skills/plum-too/run.sh");
    assert_eq!(read(&copy), read(&script));
    assert_ne!(
        fs().metadata(&copy).unwrap().mode.unwrap().bits() & 0o111,
        0,
        "the script can be run"
    );
    let listed = run_it(
        &rig,
        Command::Skill(SkillChange::Remove {
            reference: "house#skills/plum".into(),
            yes: false,
        }),
    )
    .unwrap();
    assert!(
        listed.would_go.iter().any(|f| f.ends_with("run.sh")),
        "{:?}",
        listed.would_go
    );
}

fn set(rig: &Rig, values: &[&str]) -> Result<Report, ChangeError> {
    run_it(
        rig,
        Command::Server(
            ServerChange::Set {
                reference: "house#mcp/files".into(),
                command: Some("files-server".into()),
                args: None,
                env: vec!["MODE=read".into()],
                secret_env: vec!["TOKEN".into()],
                secret_header: vec!["Authorization".into()],
                url: None,
            },
            values.iter().map(ToString::to_string).collect(),
        ),
    )
}

#[test]
fn test_a_secret_goes_to_the_servers_secrets_file_and_only_a_reference_to_its_own_file() {
    let rig = rig("change-more-secret");

    let said = set(&rig, &["S3CR3T-TOKEN", "S3CR3T-HEADER"]).unwrap();

    let server = read(&house(&rig).join("mcp/files.yaml")).unwrap();
    assert!(
        server.contains("${secret:env.TOKEN}") && server.contains("MODE: read"),
        "{server}"
    );
    assert!(!server.contains("S3CR3T"), "{server}");
    let overlay = rig.app.join("secrets/house/files.yaml");
    let text = read(&overlay).unwrap();
    assert!(
        text.contains("S3CR3T-TOKEN") && text.contains("S3CR3T-HEADER"),
        "{text}"
    );
    assert_eq!(
        fs().metadata(&overlay).unwrap().mode.unwrap().bits() & 0o777,
        0o600
    );
    assert_eq!(
        said.changed.len(),
        1,
        "only the server's own file is a change of the library"
    );
    assert!(!format!("{:?}", said.changed).contains("S3CR3T"));
}

#[test]
fn test_a_server_set_again_keeps_the_secrets_it_was_not_given_again() {
    let rig = rig("change-more-secret-merge");
    set(&rig, &["ONE", "TWO"]).unwrap();

    run_it(
        &rig,
        Command::Server(
            ServerChange::Set {
                reference: "house#mcp/files".into(),
                command: None,
                args: None,
                env: Vec::new(),
                secret_env: vec!["TOKEN".into()],
                secret_header: Vec::new(),
                url: None,
            },
            vec!["THREE".into()],
        ),
    )
    .unwrap();

    let text = read(&rig.app.join("secrets/house/files.yaml")).unwrap();
    assert!(
        text.contains("THREE") && text.contains("TWO") && !text.contains("ONE"),
        "{text}"
    );
}

fn set_only(
    rig: &Rig,
    env: &[&str],
    secret_env: &[&str],
    secret_header: &[&str],
    values: &[&str],
) -> Result<Report, ChangeError> {
    run_it(
        rig,
        Command::Server(
            ServerChange::Set {
                reference: "house#mcp/files".into(),
                command: None,
                args: None,
                env: env.iter().map(ToString::to_string).collect(),
                secret_env: secret_env.iter().map(ToString::to_string).collect(),
                secret_header: secret_header.iter().map(ToString::to_string).collect(),
                url: None,
            },
            values.iter().map(ToString::to_string).collect(),
        ),
    )
}

#[test]
fn test_a_name_in_env_or_a_secret_changes_that_name_alone_and_the_others_stay() {
    let rig = rig("change-more-set-joins");
    set(&rig, &["ONE", "TWO"]).unwrap();
    let file = house(&rig).join("mcp/files.yaml");

    set_only(&rig, &["DEBUG=1"], &[], &[], &[]).unwrap();
    let server = read(&file).unwrap();
    assert!(
        server.contains("DEBUG")
            && server.contains("MODE: read")
            && server.contains("${secret:env.TOKEN}"),
        "an env name that was not named is gone: {server}"
    );
    set_only(&rig, &[], &["EXTRA"], &[], &["THREE"]).unwrap();
    let server = read(&file).unwrap();
    assert!(
        server.contains("DEBUG")
            && server.contains("MODE: read")
            && server.contains("${secret:env.TOKEN}")
            && server.contains("${secret:env.EXTRA}"),
        "{server}"
    );
    set_only(&rig, &[], &[], &["X-Key"], &["FOUR"]).unwrap();
    let server = read(&file).unwrap();
    assert!(
        server.contains("${secret:headers.Authorization}")
            && server.contains("${secret:headers.X-Key}"),
        "a header that was not named is gone: {server}"
    );
}

#[test]
fn test_an_env_without_an_equals_sign_is_refused_and_nothing_is_written() {
    let rig = rig("change-more-set-noequals");
    set(&rig, &["ONE", "TWO"]).unwrap();
    let file = house(&rig).join("mcp/files.yaml");
    let overlay = rig.app.join("secrets/house/files.yaml");
    let (before, secrets) = (read(&file), read(&overlay));

    let refused = set_only(&rig, &["NOEQUALS"], &["MORE"], &[], &["X"]);

    assert!(
        matches!(&refused, Err(ChangeError::Refused { why }) if why.contains("NOEQUALS")),
        "{:?}",
        refused.map(|_| ())
    );
    assert_eq!((read(&file), read(&overlay)), (before, secrets));
}

#[test]
fn test_a_secrets_file_that_is_not_empty_and_cannot_be_read_is_refused_and_left_as_it_is() {
    let rig = rig("change-more-secrets-slip");
    set(&rig, &["ONE", "TWO"]).unwrap();
    let overlay = rig.app.join("secrets/house/files.yaml");
    let slip = "env:\n  TOKEN: \"not closed\n  OTHER: x\n";
    put(&overlay, slip);

    let refused = set_only(&rig, &[], &["NEW"], &[], &["V"]);

    assert!(
        refused.is_err(),
        "a secrets file that does not read was written over"
    );
    assert_eq!(read(&overlay).as_deref(), Some(slip));
}

/// Says, at the moment the secrets file is written, whether the tree's write lock is held by somebody: a second `server set` at the same
/// time is then kept out of the read-then-write of that file.
struct LockSeen {
    tree: std::path::PathBuf,
    held: std::sync::atomic::AtomicBool,
}

impl crate::change::apply::Moments for LockSeen {
    fn at(&self, moment: crate::change::apply::Moment) {
        if moment == crate::change::apply::Moment::Secrets {
            let lock = self.tree.join("state/locks/write.lock");
            let taken = file_lock::lock_within(&*fs(), &lock, std::time::Duration::from_millis(30));
            self.held
                .store(taken.is_err(), std::sync::atomic::Ordering::SeqCst);
        }
    }
}

#[test]
fn test_the_secrets_file_is_changed_under_the_trees_write_lock() {
    let rig = rig("change-more-secrets-lock");
    let seen = LockSeen {
        tree: rig.app.clone(),
        held: std::sync::atomic::AtomicBool::new(false),
    };

    run(
        &rig.writing(|t| t.to_string(), &seen),
        Command::Server(
            ServerChange::Set {
                reference: "house#mcp/files".into(),
                command: Some("files-server".into()),
                args: None,
                env: Vec::new(),
                secret_env: vec!["TOKEN".into()],
                secret_header: Vec::new(),
                url: None,
            },
            vec!["V".into()],
        ),
        None,
    )
    .unwrap();

    assert!(
        seen.held.load(std::sync::atomic::Ordering::SeqCst),
        "the secrets file was written while nobody held the write lock"
    );
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test makes a link in its own directory, and looks at what is below it"
)]
fn test_a_link_on_the_way_to_the_secrets_file_is_refused_and_nothing_is_written_through_it() {
    let rig = rig("change-more-secrets-link");
    let elsewhere = rig.dir.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, rig.app.join("secrets")).unwrap();

    let refused = set(&rig, &["ONE", "TWO"]);

    assert!(refused.is_err(), "a secret was written through a link");
    assert_eq!(
        std::fs::read_dir(&elsewhere).unwrap().count(),
        0,
        "something was written where the link leads"
    );
    assert_eq!(read(&house(&rig).join("mcp/files.yaml")), None);
}

#[test]
fn test_a_server_is_listed_before_it_goes_and_its_secrets_file_goes_with_it() {
    let rig = rig("change-more-server-remove");
    set(&rig, &["A", "B"]).unwrap();
    let file = house(&rig).join("mcp/files.yaml");
    let overlay = rig.app.join("secrets/house/files.yaml");

    let refused = run_it(
        &rig,
        Command::Server(
            ServerChange::Remove {
                reference: "house#mcp/files".into(),
                yes: false,
            },
            Vec::new(),
        ),
    )
    .unwrap();
    assert!(refused.refused.is_some() && read(&file).is_some() && read(&overlay).is_some());
    assert!(
        refused.would_go[0].ends_with("mcp/files.yaml"),
        "{:?}",
        refused.would_go
    );

    run_it(
        &rig,
        Command::Server(
            ServerChange::Remove {
                reference: "house#mcp/files".into(),
                yes: true,
            },
            Vec::new(),
        ),
    )
    .unwrap();

    assert_eq!(read(&file), None);
    assert_eq!(read(&overlay), None);
}

#[test]
fn test_a_name_that_is_kept_for_companions_is_refused_and_nothing_is_written() {
    let rig = rig("change-more-kept");

    let refused = run_it(
        &rig,
        Command::Bundle(BundleChange::Create {
            name: "bin-companion-acme".into(),
            description: String::new(),
        }),
    )
    .err()
    .unwrap();
    let copy = run_it(
        &rig,
        Command::Bundle(BundleChange::Copy {
            from: "house".into(),
            to: Some("bin-companion-acme".into()),
        }),
    )
    .err()
    .unwrap();

    assert!(
        matches!(refused, ChangeError::KeptName { .. }),
        "{refused:?}"
    );
    assert!(matches!(copy, ChangeError::KeptName { .. }), "{copy:?}");
    assert_eq!(
        read(
            &rig.app
                .join("content/bundles/v2/bin-companion-acme/bundle.yaml")
        ),
        None
    );
}

#[test]
fn test_ctxloom_s_own_bundle_is_copied_into_the_project_and_the_copy_is_what_counts() {
    let rig = rig("change-more-builtin");

    run_it(
        &rig,
        Command::Bundle(BundleChange::Copy {
            from: "ctxloom".into(),
            to: None,
        }),
    )
    .unwrap();

    let there = rig.app.join("content/bundles/v2/ctxloom");
    assert!(read(&there.join("bundle.yaml")).is_some());
    let again = run_it(
        &rig,
        Command::Bundle(BundleChange::Copy {
            from: "ctxloom".into(),
            to: None,
        }),
    );
    // The copy is the project's own bundle now: it is copied like any other, and a bundle of that name is there already.
    assert!(
        matches!(again, Err(ChangeError::Exists { .. })),
        "{:?}",
        again.err()
    );
}

#[test]
fn test_a_bundle_of_the_project_is_copied_whole_under_a_new_name() {
    let rig = rig("change-more-bundle-copy");

    run_it(
        &rig,
        Command::Bundle(BundleChange::Copy {
            from: "house".into(),
            to: Some("home".into()),
        }),
    )
    .unwrap();

    let copy = rig.app.join("content/bundles/v2/home");
    assert_eq!(read(&copy.join("fragments/rules.md")), read(&rig.rules()));
    assert_eq!(
        read(&copy.join("profiles/writing.yaml")),
        read(&house(&rig).join("profiles/writing.yaml"))
    );
}

#[test]
fn test_removing_a_server_does_not_take_a_secrets_file_away_through_a_link_a_project_brought() {
    let rig = rig("change-more-server-link");
    put(
        &house(&rig).join("mcp/search.yaml"),
        "command: search-tool\n",
    );
    let hers = rig.dir.path().join("hers");
    put(&hers.join("search.yaml"), "env:\n  TOKEN: HERS\n");
    fs().create_dir_all(&rig.app.join("secrets"), os::Mode::DIR)
        .unwrap();
    fs().symlink_dir(&hers, &rig.app.join("secrets/house"))
        .unwrap();

    let refused = run_it(
        &rig,
        Command::Server(
            ServerChange::Remove {
                reference: "house#mcp/search".into(),
                yes: true,
            },
            Vec::new(),
        ),
    );

    assert!(refused.is_err());
    assert!(
        fs().exists(&hers.join("search.yaml")).unwrap(),
        "her file is where it was"
    );
    assert!(
        fs().exists(&house(&rig).join("mcp/search.yaml")).unwrap(),
        "nothing was removed"
    );
}
