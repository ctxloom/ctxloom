//! `bundle push` and `bundle move` as the messages the daemon answers.

use super::*;

const PARENT: &str = "projects/calm-otter";

fn pushed_by_commit() -> Pushed {
    Pushed {
        status: "pushed",
        path: "/p/.ctxloom/content/bundles/v2/demo/bundle.yaml".to_string(),
        remote: "team".to_string(),
        target_path: ".ctxloom/content/bundles/v2/demo".to_string(),
        title: "Update bundle: demo".to_string(),
        create_pr: false,
        size_bytes: 58,
        commit_sha: "abc123".to_string(),
        pr_url: String::new(),
    }
}

/// An applied push names the bundle and the remote as resources, with the commit it made and where it landed.
#[test]
fn a_push_is_the_bundle_the_remote_and_the_commit() {
    let message = pushed(PARENT, "demo", &pushed_by_commit(), true);
    assert_eq!(message.bundle, "projects/calm-otter/bundles/demo");
    assert_eq!(message.remote, "projects/calm-otter/remotes/team");
    assert_eq!(
        message.state,
        v1::push_bundle_response::State::Committed as i32
    );
    assert_eq!(message.commit, "abc123");
    assert_eq!(message.target_path, ".ctxloom/content/bundles/v2/demo");
    assert_eq!(message.size_bytes, 58);
    assert_eq!(message.applied, Some(true));
    assert!(message.detail.is_empty() && message.apply_command.is_empty());
}

/// A push that opened a pull request is its own state and carries the page's URL.
#[test]
fn a_push_that_opened_a_pull_request_says_so() {
    let opened = Pushed {
        status: "pr-created",
        create_pr: true,
        pr_url: "https://example.test/pr/1".to_string(),
        ..pushed_by_commit()
    };
    let message = pushed(PARENT, "demo", &opened, true);
    assert_eq!(
        message.state,
        v1::push_bundle_response::State::PullRequestOpened as i32
    );
    assert_eq!(message.pull_request_url, "https://example.test/pr/1");
}

/// A push preview publishes nothing: it is unapplied, says where the bundle would go, and names the command that applies it.
#[test]
fn a_push_preview_is_not_applied_and_names_the_command_that_applies_it() {
    let previewed = Pushed {
        commit_sha: String::new(),
        ..pushed_by_commit()
    };
    let message = pushed(PARENT, "demo", &previewed, false);
    assert_eq!(message.applied, Some(false));
    assert_eq!(message.commit, "");
    assert_eq!(
        message.detail,
        ["Would push demo to team at .ctxloom/content/bundles/v2/demo"]
    );
    assert_eq!(message.apply_command, "ctxloom bundle push demo team");
}

fn published() -> Moved {
    Moved {
        status: "moved",
        name: "demo".to_string(),
        source: "/p/.ctxloom/content/bundles/v2/demo/bundle.yaml".to_string(),
        dest_kind: "remote",
        dest: ".ctxloom/content/bundles/v2/demo".to_string(),
        remote: "team".to_string(),
        commit_sha: "abc123".to_string(),
    }
}

/// A move to a remote answers with the bundle under its new remote name, the commit it landed in, and its path in the remote.
#[test]
fn a_move_to_a_remote_is_the_bundle_there_with_its_commit() {
    let message = moved(PARENT, &published(), true);
    let bundle = message.bundle.expect("the bundle there");
    assert_eq!(bundle.name, "projects/calm-otter/remotes/team/bundles/demo");
    assert_eq!(bundle.origin, v1::bundle::Origin::Remote as i32);
    assert_eq!(bundle.commit, "abc123");
    assert_eq!(message.path, ".ctxloom/content/bundles/v2/demo");
    assert_eq!(
        message.source,
        "/p/.ctxloom/content/bundles/v2/demo/bundle.yaml"
    );
    assert_eq!(message.applied, Some(true));
}

/// A move preview is unapplied and says what it would do and the command that applies it.
#[test]
fn a_move_preview_is_not_applied_and_names_the_command_that_applies_it() {
    let message = moved(PARENT, &published(), false);
    assert_eq!(message.applied, Some(false));
    assert_eq!(
        message.detail,
        ["Would move demo to team at .ctxloom/content/bundles/v2/demo"]
    );
    assert_eq!(message.apply_command, "ctxloom bundle move demo --to team");
}
