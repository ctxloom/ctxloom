//! A served write's message read back is the view it was made from.

use std::collections::BTreeMap;

use deps_application::{
    Change, Compat, ConstraintChangeView, ExecDelta, ExecSpec, FailedItem, FileChange, ItemChange,
    PinChange, PullReport, ReconcileView, SyncItem, UncheckedRemote, UpgradeReport,
};

use super::*;

/// A repository's own diagnostic, as the adapters give one.
fn cause(detail: &str) -> coded_diagnostic::Report {
    coded_diagnostic::Report::new("remote-git-said")
        .arg("label", "fetch")
        .arg("said", detail)
}

fn first_pin() -> PinChange {
    PinChange {
        identity: "ctxloom+file:///r.git//bundles/demo".to_string(),
        url: "file:///r.git".to_string(),
        from_sha: "a".repeat(40),
        to_sha: "b".repeat(40),
        from_version: "v1.0.0".to_string(),
        to_version: "v2.0.0".to_string(),
        compat: Some(Compat::Breaking),
        items: vec![
            ItemChange {
                kind: "mcp",
                name: "tools".to_string(),
                change: Change::Modified,
                exec: Some(ExecDelta {
                    before: Some(ExecSpec {
                        command: "old".to_string(),
                        args: vec!["-x".to_string()],
                        env: BTreeMap::from([("K".to_string(), "sha256:1".to_string())]),
                        url: String::new(),
                        headers: BTreeMap::new(),
                    }),
                    after: None,
                }),
            },
            ItemChange {
                kind: "hook",
                name: "pre".to_string(),
                change: Change::Removed,
                exec: None,
            },
            ItemChange {
                kind: "fragment",
                name: "rules".to_string(),
                change: Change::Added,
                exec: None,
            },
        ],
        files: vec![FileChange {
            path: "scripts/run.sh".to_string(),
            change: Change::Modified,
            diff: "-a\n+b\n".to_string(),
        }],
    }
}

fn sync(reference: &str, status: &'static str) -> SyncItem {
    SyncItem {
        reference: reference.to_string(),
        kind: "bundle",
        status,
    }
}

// Step 10c U4: a pull's answer, made from its report as the CLI always
// printed it in json, reads back as that report line for line (the
// counts and status from its rows; the message, which no text says,
// dropped).
#[test]
fn a_pulls_answer_reads_back_as_its_report() {
    let report = PullReport {
        status: "completed_with_errors",
        total: 4,
        installed: 1,
        reinstalled: 1,
        errors: 1,
        synced: vec![sync("i", "installed"), sync("r", "reinstalled")],
        skipped: vec![sync("k", "skipped")],
        failed: vec![FailedItem {
            reference: "f".to_string(),
            kind: "bundle",
            status: "failed",
            error: cause("gone"),
        }],
        removed: vec!["old".to_string()],
        pruned_checkouts: vec!["/c/old".to_string()],
        incomplete: true,
        unreachable: vec!["parent".to_string()],
        constraint_changes: vec![ConstraintChangeView {
            identity: "k".to_string(),
            pinned: "v1".to_string(),
            declared: "v2".to_string(),
            sha: "c".repeat(40),
        }],
        changes: vec![first_pin()],
        message: String::new(),
        reconcile: Some(ReconcileView {
            gone: vec!["g".to_string()],
            unreachable: vec![UncheckedRemote {
                url: "file:///u.git".to_string(),
                reason: cause("down"),
                refs: vec!["u".to_string()],
            }],
        }),
    };
    let answered = library_api::deps_wire::dependency::pulled("projects/p", &report, None);
    assert_eq!(pulled(&answered), report);
    let empty = PullReport {
        status: "empty",
        total: 0,
        installed: 0,
        reinstalled: 0,
        errors: 0,
        synced: Vec::new(),
        skipped: Vec::new(),
        failed: Vec::new(),
        removed: Vec::new(),
        pruned_checkouts: Vec::new(),
        incomplete: false,
        unreachable: Vec::new(),
        constraint_changes: Vec::new(),
        changes: Vec::new(),
        message: String::new(),
        reconcile: None,
    };
    let answered = library_api::deps_wire::dependency::pulled("projects/p", &empty, None);
    assert_eq!(pulled(&answered), empty);
    let done = PullReport {
        status: "completed",
        total: 1,
        installed: 0,
        reinstalled: 0,
        skipped: vec![sync("k", "skipped")],
        ..empty
    };
    let answered = library_api::deps_wire::dependency::pulled("projects/p", &done, None);
    assert_eq!(pulled(&answered), done);
}

// An upgrade's answer reads back as its report, applied or previewed.
#[test]
fn an_upgrades_answer_reads_back_as_its_report() {
    for applied in [true, false] {
        let report = UpgradeReport {
            applied,
            changes: vec![first_pin()],
            incomplete: !applied,
            nothing_declared: applied,
            removed: vec!["gone".to_string()],
        };
        let answered = library_api::deps_wire::dependency::upgraded(&report, None);
        assert_eq!(upgraded(&answered), report, "applied {applied}");
    }
}

#[test]
fn a_remotes_id_is_the_last_segment_of_its_name() {
    assert_eq!(remote_id("projects/p/remotes/origin"), "origin");
    assert_eq!(remote_id("origin"), "origin");
}

fn update(reference: &str, selector: &str) -> UpdateRow {
    UpdateRow {
        reference: reference.to_string(),
        kind: "bundle",
        current_sha: "a".repeat(40),
        latest_sha: "b".repeat(40),
        selector: selector.to_string(),
        requested: "main".to_string(),
        resolved: "v1.2.0".to_string(),
    }
}

// A whole check read back is the report the daemon made the message from: its
// outdated entries and its unchecked ones with why, the clones it could not
// refresh, and the counts.
#[test]
fn a_whole_check_read_back_is_the_report_it_was_made_from() {
    let report = CheckReport {
        entries: 5,
        updates: vec![
            update("ctxloom+file:///r.git//bundles/a", "branch"),
            update("ctxloom+file:///r.git//bundles/b", "version"),
            update("ctxloom+file:///r.git//bundles/c", "tag"),
            update("ctxloom+file:///r.git//bundles/d", "sha"),
        ],
        unchecked: vec![UncheckedRow {
            reference: "ctxloom+file:///s.git//bundles/e".to_string(),
            url: "file:///s.git".to_string(),
            constraint: "^1".to_string(),
            reason: "not_refreshed",
            error: cause("unreachable"),
        }],
        refresh_failures: vec![RefreshFailure {
            url: "file:///s.git".to_string(),
            error: cause("unreachable"),
        }],
        skipped_empty: 2,
    };
    let message = library_api::deps_wire::dependency::checked("projects/p", &report);
    assert_eq!(checked(&message), report);
}

// One reference's check: current, outdated, or not in the lock; the lock
// identity is the daemon's (a hash in the Dependency's name) and is not read
// back.
#[test]
fn a_check_of_one_reference_read_back_is_its_state() {
    let base = CheckedRef {
        reference: "origin/demo".to_string(),
        identity: String::new(),
        in_lockfile: true,
        current_sha: "a".repeat(40),
        latest_sha: "a".repeat(40),
        up_to_date: true,
        refresh_failures: vec![RefreshFailure {
            url: "file:///r.git".to_string(),
            error: cause("slow"),
        }],
    };
    let outdated = CheckedRef {
        latest_sha: "b".repeat(40),
        up_to_date: false,
        ..base.clone()
    };
    let unpinned = CheckedRef {
        in_lockfile: false,
        current_sha: String::new(),
        latest_sha: "c".repeat(40),
        up_to_date: false,
        ..base.clone()
    };
    for one in [base, outdated, unpinned] {
        let message = library_api::deps_wire::dependency::checked_one("projects/p", &one);
        assert_eq!(checked_one(&message), one);
    }
}

// A search read back is the repositories it found, each by its owner and
// name, its stars and its words.
#[test]
fn a_search_read_back_is_the_repositories_it_found() {
    let found = Discovered {
        repositories: vec![DiscoveredRepo {
            owner: "bob".to_string(),
            name: "ctxloom-golang".to_string(),
            description: "bob's context".to_string(),
            stars: 10,
            url: "https://github.com/bob/ctxloom-golang".to_string(),
            forge: "github",
            add_command:
                "ctxloom remote create ctxloom-golang https://github.com/bob/ctxloom-golang"
                    .to_string(),
        }],
        count: 1,
        errors: Vec::new(),
    };
    let message = library_api::deps_wire::remote::discovered(&found);
    assert_eq!(discovered(&message), found);
}

// A push read back names the remote by its ID, where the bundle landed, and
// the commit or the pull request.
#[test]
fn a_push_read_back_is_where_the_bundle_went() {
    let by_commit = Pushed {
        status: "pushed",
        path: "/p/.ctxloom/content/bundles/v2/demo/bundle.yaml".to_string(),
        remote: "team".to_string(),
        target_path: ".ctxloom/content/bundles/v2/demo".to_string(),
        title: "Update bundle: demo".to_string(),
        create_pr: false,
        size_bytes: 58,
        commit_sha: "abc123".to_string(),
        pr_url: String::new(),
    };
    let by_pull_request = Pushed {
        status: "pr-created",
        create_pr: true,
        pr_url: "https://example.test/pr/1".to_string(),
        ..by_commit.clone()
    };
    for pushed_to in [by_commit, by_pull_request] {
        let message =
            library_api::deps_wire::bundle::pushed("projects/p", "demo", &pushed_to, true);
        assert_eq!(pushed(&message), pushed_to);
    }
}

// A move read back: to a remote, the remote by its ID and the commit; to a
// directory, the path alone, its source the manifest it left.
#[test]
fn a_move_read_back_is_where_the_bundle_went() {
    let to_remote = Moved {
        status: "moved",
        name: "demo".to_string(),
        source: "/p/.ctxloom/content/bundles/v2/demo/bundle.yaml".to_string(),
        dest_kind: "remote",
        dest: ".ctxloom/content/bundles/v2/demo".to_string(),
        remote: "team".to_string(),
        commit_sha: "abc123".to_string(),
    };
    let message = library_api::deps_wire::bundle::moved("projects/p", &to_remote, true);
    assert_eq!(moved("demo", &message), to_remote);
    let to_directory = Moved {
        dest_kind: "path",
        dest: "other/.ctxloom/content/bundles/v2/demo".to_string(),
        remote: String::new(),
        commit_sha: String::new(),
        ..to_remote
    };
    let message = library_api::deps_wire::bundle::moved("projects/p", &to_directory, true);
    assert_eq!(moved("demo", &message), to_directory);
}
