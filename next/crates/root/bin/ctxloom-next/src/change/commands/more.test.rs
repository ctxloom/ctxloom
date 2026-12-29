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
