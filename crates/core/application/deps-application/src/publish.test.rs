//! `bundle push` and `bundle move` over the fakes.

use coded_diagnostic::Diagnostic;
use deps_ports::Endpoint;
use exit_code::{Exit, ExitClass};

use crate::fakes::Fixture;
use crate::{AppError, MoveRequest, MoveTarget, Outcome, PushRequest};

const URL: &str = "file:///srv/team.git";

fn ok<T>(outcome: Outcome<T>) -> T {
    outcome.result.unwrap_or_else(|e| panic!("{e:?}"))
}

fn authored() -> Fixture {
    let fx = Fixture::new();
    fx.files.author(
        "authored",
        &[
            ("bundle.yaml", "description: acceptance fixture bundle\n"),
            ("fragments/example.md", "# Example Fragment\n"),
        ],
    );
    fx
}

fn push(bundle: &str, remote: &str) -> PushRequest {
    PushRequest {
        bundle: bundle.to_string(),
        remote: remote.to_string(),
        ..PushRequest::default()
    }
}

/// A push to a plain git remote lands the bundle's whole tree as one commit on top of the
/// existing history, keeps the local source, and reports the target path, title and size.
#[test]
fn test_a_push_lands_the_whole_tree_as_one_commit_beside_what_was_there() {
    let fx = authored();
    let before = fx.origin("team", URL);
    let pushed = ok(fx.deps.push(&push("authored", "team")));
    assert_eq!(pushed.status, "pushed");
    assert_eq!(pushed.remote, "team");
    assert_eq!(pushed.target_path, ".ctxloom/content/bundles/v2/authored");
    assert_eq!(pushed.title, "Update bundle: authored");
    assert!(!pushed.create_pr);
    assert_eq!(pushed.size_bytes, 58);
    assert_eq!(
        pushed.path,
        "/p/.ctxloom/content/bundles/v2/authored/bundle.yaml"
    );
    assert_ne!(pushed.commit_sha, before);
    assert_eq!(pushed.commit_sha, fx.remotes.head(URL));
    let held = |path: &str| {
        fx.remotes
            .file(URL, &format!(".ctxloom/content/bundles/v2/{path}"))
    };
    assert_eq!(
        held("authored/bundle.yaml").as_deref(),
        Some("description: acceptance fixture bundle\n")
    );
    assert_eq!(
        held("authored/fragments/example.md").as_deref(),
        Some("# Example Fragment\n")
    );
    assert!(
        held("demo/fragments/demo-frag.md").is_some(),
        "a publish adds to the history"
    );
    assert!(fx.files.has_authored("authored"), "a push keeps the source");
}

/// A push with no remote named goes to the default remote, and its message becomes the title.
#[test]
fn test_a_push_with_a_message_and_to_the_default_remote() {
    let fx = authored();
    fx.origin("team", URL);
    ok(fx.deps.remote_default(Some("team")));
    let pushed = ok(fx.deps.push(&PushRequest {
        message: "ship it".to_string(),
        ..push("authored", "")
    }));
    assert_eq!(
        (pushed.title.as_str(), pushed.remote.as_str()),
        ("ship it", "team")
    );
}

/// A push that changes nothing reports the commit already at the tip rather than making a new
/// one.
#[test]
fn test_a_push_that_changes_nothing_reports_the_commit_already_at_the_tip() {
    let fx = authored();
    fx.origin("team", URL);
    let first = ok(fx.deps.push(&push("authored", "team")));
    let second = ok(fx.deps.push(&push("authored", "team")));
    assert_eq!(first.commit_sha, second.commit_sha);
}

/// A push is refused with its own reason when --pr meets a plain git remote, no remote is given
/// or known, the bundle is missing, or the remote is unreachable.
#[test]
fn test_a_push_that_cannot_go_is_refused_naming_why() {
    let fx = authored();
    fx.origin("team", URL);
    let refuses = |request: PushRequest| fx.deps.push(&request).result.expect_err("refused");
    assert!(matches!(
        refuses(PushRequest {
            pr: true,
            ..push("authored", "team")
        }),
        AppError::PullRequestNeedsForge { .. }
    ));
    assert!(matches!(
        refuses(push("authored", "")),
        AppError::Required { .. }
    ));
    assert!(matches!(
        refuses(push("authored", "nope")),
        AppError::Declined(_)
    ));
    assert!(matches!(
        refuses(push("missing", "team")),
        AppError::BundleNotFound { .. }
    ));
    fx.remotes.set_unreachable(URL, true);
    match refuses(push("authored", "team")) {
        AppError::Publish { remote, cause } => {
            assert_eq!(remote, "team");
            assert!(cause.to_string().contains("could not read"));
        }
        other => panic!("{other:?}"),
    }
}

/// A move to a remote publishes the bundle and leaves removing the source to the caller, once
/// the remote holds it.
#[test]
fn test_a_move_to_a_remote_publishes_and_leaves_the_source_to_the_caller_to_take() {
    let fx = authored();
    fx.origin("team", URL);
    let moved = ok(fx.deps.publish_move(&MoveRequest {
        name: "authored".to_string(),
        to: "team".to_string(),
        message: "relocate".to_string(),
        ..MoveRequest::default()
    }));
    assert_eq!(moved.dest_kind, "remote");
    assert_eq!(moved.remote, "team");
    assert_eq!(moved.dest, ".ctxloom/content/bundles/v2/authored");
    assert_eq!(moved.commit_sha, fx.remotes.head(URL));
    assert!(
        fx.files.has_authored("authored"),
        "the source is the caller's to take away, once the remote holds it"
    );
}

/// A push preview resolves and refuses as the push would, names the target, and publishes
/// nothing: no commit is named and the tip stays put.
#[test]
fn test_a_push_preview_names_where_it_would_go_and_publishes_nothing() {
    let fx = authored();
    let before = fx.origin("team", URL);
    let pushed = ok(fx.deps.push(&PushRequest {
        dry_run: true,
        ..push("authored", "team")
    }));
    assert_eq!(pushed.target_path, ".ctxloom/content/bundles/v2/authored");
    assert_eq!(pushed.title, "Update bundle: authored");
    assert_eq!(pushed.remote, "team");
    assert_eq!(pushed.commit_sha, "");
    assert_eq!(fx.remotes.head(URL), before, "nothing was published");
    let refused = fx
        .deps
        .push(&PushRequest {
            dry_run: true,
            ..push("missing", "team")
        })
        .result
        .expect_err("a preview refuses what the push would");
    assert!(matches!(refused, AppError::BundleNotFound { .. }));
}

/// A move preview names its destination and publishes nothing.
#[test]
fn test_a_move_preview_publishes_nothing() {
    let fx = authored();
    let before = fx.origin("team", URL);
    let moved = ok(fx.deps.publish_move(&MoveRequest {
        name: "authored".to_string(),
        to: "team".to_string(),
        dry_run: true,
        ..MoveRequest::default()
    }));
    assert_eq!(moved.dest, ".ctxloom/content/bundles/v2/authored");
    assert_eq!(moved.commit_sha, "");
    assert_eq!(fx.remotes.head(URL), before);
}

/// A move to a destination that is not a remote, a missing bundle or an unreachable remote is
/// refused, naming the known remotes, and the source stays.
#[test]
fn test_a_move_that_cannot_land_leaves_the_source_alone() {
    let fx = authored();
    let moves = |to: &str| {
        fx.deps
            .publish_move(&MoveRequest {
                name: "authored".to_string(),
                to: to.to_string(),
                ..MoveRequest::default()
            })
            .result
            .expect_err("refused")
    };
    match moves("nowhere") {
        AppError::BadDestination { to, known } => {
            assert_eq!(
                (to.as_str(), known.as_str()),
                ("nowhere", " (no remotes configured)")
            );
        }
        other => panic!("{other:?}"),
    }
    fx.origin("team", URL);
    fx.origin("other", "file:///srv/other.git");
    match moves("nowhere") {
        AppError::BadDestination { known, .. } => {
            assert_eq!(known, " (configured remotes: other, team)")
        }
        other => panic!("{other:?}"),
    }
    // A directory is no destination here: the daemon moves into one.
    fx.files.directory("elsewhere");
    assert!(matches!(
        moves("elsewhere"),
        AppError::BadDestination { .. }
    ));
    assert!(fx.files.has_authored("authored"));
    assert!(matches!(
        fx.deps
            .publish_move(&MoveRequest {
                name: "missing".to_string(),
                to: "elsewhere".to_string(),
                ..MoveRequest::default()
            })
            .result
            .expect_err("refused"),
        AppError::BundleNotFound { .. }
    ));
    fx.remotes.set_unreachable(URL, true);
    assert!(matches!(moves("team"), AppError::Publish { .. }));
    assert!(
        fx.files.has_authored("authored"),
        "a publish that failed took nothing"
    );
}

const HUB: &str = "https://github.com/acme/hub";
const TREE: &str = ".ctxloom/content/bundles/v2/authored";

fn on_github() -> Fixture {
    let fx = authored();
    fx.register_on("hub", HUB, "github");
    fx
}

fn pr(bundle: &str, remote: &str) -> PushRequest {
    PushRequest {
        pr: true,
        ..push(bundle, remote)
    }
}

/// push --pr commits the tree to a new branch through the remote's forge and opens a pull
/// request into the default branch, pushing nothing to the default branch.
#[test]
fn test_push_with_pr_opens_a_pull_request_through_the_remote_s_forge() {
    let fx = on_github();
    let pushed = ok(fx.deps.push(&pr("authored", "hub")));
    assert_eq!(pushed.status, "pr-created");
    assert!(pushed.create_pr);
    assert_eq!(pushed.pr_url, "https://github.com/acme/hub/pull/7");
    assert_eq!(pushed.commit_sha, "c0ffee".repeat(6) + "c0ff");
    assert_eq!(pushed.remote, "hub");
    assert_eq!(pushed.target_path, TREE);
    assert_eq!(pushed.title, "Update bundle: authored");
    assert_eq!(pushed.size_bytes, 58);
    let opened = fx.forge.opened();
    assert_eq!(opened.len(), 1);
    let (endpoint, request) = &opened[0];
    assert_eq!(
        endpoint,
        &Endpoint {
            api_url: "https://api.github.com".to_string(),
            token_vars: vec!["GH_TOKEN".to_string(), "GITHUB_TOKEN".to_string()],
        }
    );
    assert_eq!(
        (request.owner.as_str(), request.repo.as_str()),
        ("acme", "hub")
    );
    assert_eq!(request.branch, "ctxloom/bundle/authored");
    assert_eq!(request.title, "Update bundle: authored");
    assert_eq!(request.message, "Update bundle: authored");
    assert_eq!(
        request.body,
        format!("Publishing bundle `authored` from local repository.\n\nPath: `{TREE}`")
    );
    let paths: Vec<&str> = request.files.keys().map(String::as_str).collect();
    assert_eq!(
        paths,
        vec![
            format!("{TREE}/bundle.yaml"),
            format!("{TREE}/fragments/example.md")
        ]
    );
    assert_eq!(
        request.files[&format!("{TREE}/fragments/example.md")],
        b"# Example Fragment\n"
    );
}

/// A message's first line is the pull request's title and the rest its body, above the standard
/// footer.
#[test]
fn test_the_message_s_first_line_is_the_title_and_the_rest_the_body() {
    let fx = on_github();
    let pushed = ok(fx.deps.push(&PushRequest {
        message: "Add notes\n\nWhy it matters.\n".to_string(),
        ..pr("authored", "hub")
    }));
    assert_eq!(pushed.title, "Add notes");
    let (_, request) = fx.forge.opened().remove(0);
    assert_eq!(request.title, "Add notes");
    assert_eq!(request.message, "Add notes\n\nWhy it matters.");
    assert_eq!(
        request.body,
        format!(
            "Why it matters.\n\n---\n\nPublishing bundle `authored` from local repository.\n\nPath: `{TREE}`"
        )
    );
}

/// A title over 72 characters is cut at a word and kept whole in the body, while the commit
/// keeps the whole subject.
#[test]
fn test_a_title_over_seventy_two_characters_is_cut_and_kept_whole_in_the_body() {
    let fx = on_github();
    let long = "Add the notes bundle with its fragments and prompts so that every project of the team can pull it";
    ok(fx.deps.push(&PushRequest {
        message: long.to_string(),
        ..pr("authored", "hub")
    }));
    let (_, request) = fx.forge.opened().remove(0);
    assert_eq!(
        request.title,
        "Add the notes bundle with its fragments and prompts so that every\u{2026}"
    );
    assert!(request.title.chars().count() <= 73);
    assert!(
        request
            .body
            .starts_with(&format!("**Full title:** {long}\n\n---\n\n")),
        "{}",
        request.body
    );
    assert_eq!(request.message, long, "the commit keeps the whole subject");
}

/// A title of exactly 72 characters is not cut and adds no full-title line.
#[test]
fn test_a_title_of_exactly_seventy_two_characters_is_not_cut() {
    let fx = on_github();
    let exact = "x".repeat(72);
    ok(fx.deps.push(&PushRequest {
        message: exact.clone(),
        ..pr("authored", "hub")
    }));
    let (_, request) = fx.forge.opened().remove(0);
    assert_eq!(request.title, exact);
    assert!(!request.body.contains("Full title"));
}

/// A configured forge's API URL and token variable are the ones used, not the public GitHub's.
#[test]
fn test_a_configured_forge_s_api_and_token_variable_are_the_ones_used() {
    let fx = authored();
    fx.files.set_registry(
        "schema_version: 1\nforges:\n  corp:\n    type: github\n    api_url: https://ghe.corp.test/api/v3\n    token_env: CORP_TOKEN\nremotes:\n  hub:\n    url: https://ghe.corp.test/acme/hub\n    forge: corp\n",
    );
    ok(fx.deps.push(&pr("authored", "hub")));
    let (endpoint, request) = fx.forge.opened().remove(0);
    assert_eq!(endpoint.api_url, "https://ghe.corp.test/api/v3");
    assert_eq!(endpoint.token_vars, vec!["CORP_TOKEN".to_string()]);
    assert_eq!(
        (request.owner.as_str(), request.repo.as_str()),
        ("acme", "hub")
    );
}

/// push --pr to a plain git remote is refused because it has no API for pull requests, and
/// nothing is opened or pushed.
#[test]
fn test_push_with_pr_to_a_plain_git_remote_is_refused_and_opens_nothing() {
    let fx = authored();
    fx.origin("team", URL);
    let head = fx.remotes.head(URL);
    let refused = fx
        .deps
        .push(&pr("authored", "team"))
        .result
        .expect_err("refused");
    match &refused {
        AppError::PullRequestNeedsForge { remote, forge } => {
            assert_eq!((remote.as_str(), forge.as_str()), ("team", "git"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(refused.exit(), Exit::REFUSED);
    assert!(fx.forge.opened().is_empty());
    assert_eq!(fx.remotes.head(URL), head, "nothing was pushed either");
}

/// push --pr to an address that names no owner and repository is refused as a failed publish
/// naming the address.
#[test]
fn test_push_with_pr_to_an_address_with_no_owner_and_repository_is_refused() {
    let fx = authored();
    fx.remotes.serve(URL);
    fx.register_on("team", URL, "github");
    match fx
        .deps
        .push(&pr("authored", "team"))
        .result
        .expect_err("refused")
    {
        AppError::Publish { remote, cause } => {
            assert_eq!(remote, "team");
            assert_eq!(cause.code(), "deps-no-owner-repository");
            assert!(cause.to_string().contains(URL), "{cause}");
        }
        other => panic!("{other:?}"),
    }
    assert!(fx.forge.opened().is_empty());
}

/// A forge failure while opening a pull request is a failed publish carrying the forge's
/// reason.
#[test]
fn test_a_forge_that_fails_is_a_publish_that_failed_naming_why() {
    let fx = on_github();
    fx.forge
        .fail_pull_requests("create blob for x: HTTP 401: Bad credentials");
    match fx
        .deps
        .push(&pr("authored", "hub"))
        .result
        .expect_err("failed")
    {
        AppError::Publish { remote, cause } => {
            assert_eq!(remote, "hub");
            assert_eq!(
                cause.to_string(),
                "forge-github-transport detail=\"create blob for x: HTTP 401: Bad credentials\""
            );
        }
        other => panic!("{other:?}"),
    }
}

/// A zero-byte file would replace the remote's with nothing, so it is refused before any push
/// or pull request.
#[test]
fn test_a_file_with_nothing_in_it_is_refused_before_anything_is_published() {
    let fx = on_github();
    fx.files.author(
        "hollow",
        &[
            ("bundle.yaml", "description: d\n"),
            ("fragments/empty.md", ""),
        ],
    );
    fx.origin("team", URL);
    let head = fx.remotes.head(URL);
    for request in [pr("hollow", "hub"), push("hollow", "team")] {
        match fx.deps.push(&request).result.expect_err("refused") {
            AppError::EmptyFile { path } => assert_eq!(path, "fragments/empty.md"),
            other => panic!("{other:?}"),
        }
    }
    assert!(fx.forge.opened().is_empty());
    assert_eq!(fx.remotes.head(URL), head);
}

/// A move to a GitHub remote publishes by git, never by pull request.
#[test]
fn test_a_move_to_a_github_remote_still_publishes_by_git_not_a_pull_request() {
    let fx = on_github();
    let moved = fx.deps.publish_move(&MoveRequest {
        name: "authored".to_string(),
        to: "hub".to_string(),
        ..MoveRequest::default()
    });
    assert!(
        moved.result.is_err(),
        "no git repository serves the address"
    );
    assert!(fx.forge.opened().is_empty());
}

/// A push and a pull request both commit as executable what the skills' sidecars declare, by
/// path in the repository.
#[test]
fn test_a_push_and_a_pull_request_commit_executable_what_the_sidecars_declare() {
    let tree: &[(&str, &str)] = &[
        ("bundle.yaml", "description: acceptance fixture bundle\n"),
        ("skills/s/SKILL.md", "---\nname: s\n---\n"),
        ("skills/s/run.sh", "#!/bin/sh\n"),
        ("skills/s/.meta.yaml", "executable:\n  - run.sh\n"),
    ];
    let want = std::collections::BTreeSet::from([format!(
        "{}/scripted/skills/s/run.sh",
        deps_ports::BUNDLES_IN_REPOSITORY
    )]);
    let fx = Fixture::new();
    fx.files.author("scripted", tree);
    fx.origin("team", URL);
    ok(fx.deps.push(&push("scripted", "team")));
    assert_eq!(
        fx.remotes.published_executable(),
        std::slice::from_ref(&want)
    );
    let fx = on_github();
    fx.files.author("scripted", tree);
    ok(fx.deps.push(&pr("scripted", "hub")));
    assert_eq!(fx.forge.opened()[0].1.executable, want);
}

/// A move target is told apart before anything moves: a configured remote, a directory (the
/// daemon's local move), or refused.
#[test]
fn test_a_move_target_is_a_remote_a_directory_or_refused() {
    let fx = Fixture::new();
    fx.origin("team", URL);
    fx.files.directory("elsewhere");
    assert_eq!(fx.deps.move_target("team").unwrap(), MoveTarget::Remote);
    assert_eq!(
        fx.deps.move_target("elsewhere").unwrap(),
        MoveTarget::Directory
    );
    assert!(matches!(
        fx.deps.move_target("nowhere"),
        Err(AppError::BadDestination { .. })
    ));
}
