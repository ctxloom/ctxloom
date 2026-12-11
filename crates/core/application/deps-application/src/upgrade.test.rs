//! `deps upgrade` over the fakes: the one command that moves a pin, and shows
//! the move first.

use coded_diagnostic::Diagnostic;

use deps::version::Compat;

use crate::fakes::{demo, Fixture, BUNDLES};
use crate::{AppError, Notice, Outcome};

const URL: &str = "file:///srv/origin.git";

fn ok<T>(outcome: Outcome<T>) -> T {
    outcome.result.unwrap_or_else(|e| panic!("{e:?}"))
}

fn demo_ref() -> String {
    Fixture::reference(URL, "demo")
}

fn pulled() -> (Fixture, String) {
    let fx = Fixture::new();
    let sha = fx.origin("origin", URL);
    fx.profile("dev", &[&demo_ref()]);
    ok(fx.deps.pull(false, true));
    (fx, sha)
}

fn mcp(version: &str, command: &str, secret: &str) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = demo(version, "Demo fragment content.")
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    files.push((
        format!("{BUNDLES}/demo/mcp/srv.yaml"),
        format!("command: {command}\nenv:\n  API_KEY: secret-{secret}\n"),
    ));
    files
}

fn commit(fx: &Fixture, files: &[(String, String)]) -> String {
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    fx.remotes.commit(URL, &refs)
}

/// An upgrade without --yes shows each pin's move with its changed items and writes nothing:
/// the lock and installed tree stay.
#[test]
fn test_a_preview_shows_the_move_and_writes_nothing() {
    let (fx, sha) = pulled();
    let later = commit(&fx, &mcp("1.1.0", "fixture-mcp-one", "ONE"));
    let (lock, writes) = (fx.files.lock_text(), fx.files.lock_writes());
    let report = ok(fx.deps.upgrade(false));
    assert!(!report.applied && !report.incomplete && !report.nothing_declared);
    assert_eq!(report.changes.len(), 1);
    let change = &report.changes[0];
    assert_eq!(
        (change.from_sha.as_str(), change.to_sha.as_str()),
        (sha.as_str(), later.as_str())
    );
    assert!(change
        .items
        .iter()
        .any(|i| i.kind == "mcp" && i.name == "srv"));
    assert_eq!(fx.files.lock_text(), lock);
    assert_eq!(fx.files.lock_writes(), writes);
    assert!(
        fx.files.installed_at(&demo_ref(), &sha).is_some(),
        "the installed tree stays"
    );
}

/// An upgrade with --yes moves the pin and its installed tree, drops the old commit's tree, and
/// a second upgrade finds nothing to move.
#[test]
fn test_an_applied_upgrade_moves_the_pin_and_its_tree() {
    let (fx, sha) = pulled();
    let later = commit(&fx, &mcp("1.1.0", "fixture-mcp-one", "ONE"));
    let report = ok(fx.deps.upgrade(true));
    assert!(report.applied);
    assert_eq!(report.changes.len(), 1);
    assert!(fx.files.lock_text().expect("a lock").contains(&later));
    assert!(fx.files.installed_at(&demo_ref(), &later).is_some());
    assert!(
        fx.files.installed_at(&demo_ref(), &sha).is_none(),
        "the old commit's tree went"
    );
    let again = ok(fx.deps.upgrade(false));
    assert!(again.changes.is_empty() && !again.incomplete && !again.nothing_declared);
}

/// An upgrade shows what an MCP server runs before and after, with secret values fingerprinted
/// and never printed.
#[test]
fn test_a_second_move_shows_before_and_after_with_fingerprinted_values() {
    let (fx, _) = pulled();
    commit(&fx, &mcp("1.1.0", "fixture-mcp-one", "ONE"));
    ok(fx.deps.upgrade(true));
    commit(&fx, &mcp("1.2.0", "fixture-mcp-two", "TWO"));
    let report = ok(fx.deps.upgrade(false));
    let item = report.changes[0]
        .items
        .iter()
        .find(|i| i.name == "srv")
        .expect("the server");
    let exec = item.exec.as_ref().expect("what it runs");
    assert_eq!(
        exec.before.as_ref().expect("before").command,
        "fixture-mcp-one"
    );
    assert_eq!(
        exec.after.as_ref().expect("after").command,
        "fixture-mcp-two"
    );
    let json = serde_json::to_string(&report).expect("json");
    assert!(
        !json.contains("secret-ONE") && !json.contains("secret-TWO"),
        "{json}"
    );
}

/// Upgrading one reference moves that pin and no other, both in the preview and when applied.
#[test]
fn test_an_upgrade_of_one_reference_moves_its_pin_alone() {
    let (fx, _) = pulled();
    let other_url = "file:///srv/other.git";
    let first = fx.origin("other", other_url);
    let other = Fixture::reference(other_url, "demo");
    fx.profile("dev", &[&demo_ref(), &other]);
    ok(fx.deps.pull(false, true));
    let later = commit(&fx, &mcp("1.1.0", "fixture-mcp-one", "ONE"));
    let refs: Vec<(String, String)> = mcp("1.1.0", "fixture-mcp-two", "TWO");
    let refs: Vec<(&str, &str)> = refs.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    let other_later = fx.remotes.commit(other_url, &refs);
    let preview = ok(fx.deps.upgrade_only("origin/demo", false));
    assert!(!preview.applied);
    assert_eq!(preview.changes.len(), 1, "only origin/demo is shown moving");
    let report = ok(fx.deps.upgrade_only("origin/demo", true));
    assert!(report.applied);
    assert_eq!(report.changes.len(), 1);
    assert_eq!(report.changes[0].to_sha, later);
    let lock = fx.files.lock_text().expect("a lock");
    let pinned =
        |reference: &str, sha: &str| lock.contains(&format!("{reference}:\n    sha: {sha}\n"));
    assert!(pinned(&demo_ref(), &later), "{lock}");
    assert!(
        pinned(&other, &first),
        "the other pin stays where it was: {lock}"
    );
    assert_ne!(first, other_later, "the other remote did move upstream");
}

/// A held dependency is not upgraded and keeps its locked commit.
#[test]
fn test_a_held_dependency_is_frozen() {
    let (fx, sha) = pulled();
    ok(fx.deps.hold("origin/demo", true));
    commit(&fx, &mcp("1.1.0", "fixture-mcp-one", "ONE"));
    let report = ok(fx.deps.upgrade(true));
    assert!(report.changes.is_empty());
    assert!(fx.files.lock_text().expect("a lock").contains(&sha));
}

/// An upgrade names each dependency no profile asks for any more and drops it with its tree; a
/// preview drops nothing.
#[test]
fn test_a_dependency_no_profile_names_any_more_is_named_and_dropped() {
    let (fx, _) = pulled();
    fx.origin("other", "file:///srv/other.git");
    let other = Fixture::reference("file:///srv/other.git", "demo");
    fx.profile("dev", &[&demo_ref(), &other]);
    ok(fx.deps.pull(false, true));
    fx.profile("dev", &[&demo_ref()]);
    let preview = ok(fx.deps.upgrade(false));
    assert_eq!(preview.removed, vec![other.clone()]);
    assert!(
        fx.files.lock_text().expect("a lock").contains(&other),
        "a preview drops nothing"
    );
    let applied = ok(fx.deps.upgrade(true));
    assert_eq!(applied.removed, vec![other.clone()]);
    assert!(!fx.files.lock_text().expect("a lock").contains(&other));
    assert!(
        fx.files
            .installed_identities()
            .iter()
            .all(|(i, _)| *i != other),
        "its tree went with it"
    );
}

/// upgrade <ref> moves the named dependency, by its short or its canonical reference, and
/// leaves the other at its commit.
#[test]
fn test_an_upgrade_by_short_or_canonical_reference_moves_that_dependency_alone() {
    let (fx, _) = pulled();
    let other_url = "file:///srv/other.git";
    let other_sha = fx.origin("other", other_url);
    let other = Fixture::reference(other_url, "demo");
    fx.profile("dev", &[&demo_ref(), &other]);
    ok(fx.deps.pull(false, true));
    let later = commit(&fx, &mcp("1.1.0", "fixture-mcp-one", "ONE"));
    let other_later = fx
        .remotes
        .commit(other_url, &crate::fakes::demo("1.1.0", "Other content."));
    let preview = ok(fx.deps.upgrade_only("origin/demo", false));
    assert!(!preview.applied);
    assert_eq!(preview.changes.len(), 1, "{:?}", preview.changes);
    let applied = ok(fx.deps.upgrade_only("origin/demo", true));
    assert!(applied.applied && applied.removed.is_empty());
    let lock = fx.files.lock_text().expect("a lock");
    assert_eq!(locked_sha(&lock, &demo_ref()), later, "{lock}");
    assert_eq!(locked_sha(&lock, &other), other_sha, "{lock}");
    assert!(fx.files.installed_at(&demo_ref(), &later).is_some());
    // By its canonical reference too; the other then moves.
    ok(fx.deps.upgrade_only(&other, true));
    let lock = fx.files.lock_text().expect("a lock");
    assert_eq!(locked_sha(&lock, &other), other_later, "{lock}");
}

/// The commit the lock's text pins `identity` at.
fn locked_sha(lock: &str, identity: &str) -> String {
    let at = lock.find(&format!("{identity}:")).expect("the entry");
    let line = lock[at..]
        .lines()
        .find_map(|l| l.trim().strip_prefix("sha: "))
        .expect("its sha");
    line.to_string()
}

/// A name the lock does not hold has nothing to upgrade: it is refused naming the upgrade verb
/// and nothing is written.
#[test]
fn test_an_upgrade_of_a_reference_the_lock_does_not_hold_is_refused() {
    let (fx, _) = pulled();
    let writes = fx.files.lock_writes();
    for name in ["origin/nothing", "typo"] {
        let refused = fx.deps.upgrade_only(name, true).result.unwrap_err();
        assert!(
            matches!(&refused, AppError::NothingToHold { name: n, verb } if n == name && verb == "upgrade"),
            "{refused:?}"
        );
        assert_eq!(refused.code(), "deps-application-nothing-to-hold");
        assert!(refused.to_string().contains("verb=upgrade"), "{refused}");
    }
    assert_eq!(fx.files.lock_writes(), writes);
}

/// An upgrade that could not reach a remote does not call everything up to date: it says the
/// fetch failed and reports the round incomplete.
#[test]
fn test_an_unreachable_remote_makes_the_round_incomplete() {
    let (fx, _) = pulled();
    fx.remotes.set_unreachable(URL, true);
    let outcome = fx.deps.upgrade(true);
    assert!(outcome
        .notices
        .iter()
        .any(|n| matches!(n, Notice::FetchFailed { url, .. } if url == URL)));
    let report = ok(outcome);
    assert!(report.incomplete && report.changes.is_empty());
}

/// A part of the closure that cannot be read keeps its lock entries, is said, and leaves the
/// round incomplete.
#[test]
fn test_a_part_of_the_closure_that_cannot_be_read_keeps_its_entries_and_is_said() {
    let (fx, sha) = pulled();
    fx.register("gone", "file:///nonexistent/gone");
    let kit = Fixture::reference("file:///nonexistent/gone", "kit");
    fx.content.bundle(
        "project",
        &[
            crate::fakes::ENVELOPE,
            (
                "profiles/orphan.yaml",
                &format!("parents:\n  - {kit}#profiles/p\n"),
            ),
        ],
    );
    let outcome = fx.deps.upgrade(true);
    assert!(
        outcome
            .notices
            .iter()
            .any(|n| matches!(n, Notice::ClosureIncompleteUpgrade { unreachable: 1 })),
        "{:?}",
        outcome.notices
    );
    let report = ok(outcome);
    assert!(report.incomplete && report.removed.is_empty());
    assert!(fx.files.lock_text().expect("a lock").contains(&sha));
}

/// With nothing declared and nothing locked, upgrade says so and writes no lock.
#[test]
fn test_nothing_declared_and_nothing_locked_is_said_and_writes_no_lock() {
    let fx = Fixture::new();
    let report = ok(fx.deps.upgrade(true));
    assert!(report.nothing_declared && report.changes.is_empty());
    assert!(fx.files.lock_text().is_none());
}

/// An empty closure never erases a populated lock: the upgrade is refused, and a preview
/// refuses exactly what applying would.
#[test]
fn test_a_closure_that_resolves_to_nothing_never_erases_the_lock() {
    let (fx, _) = pulled();
    let lock = fx.files.lock_text();
    fx.profile("dev", &["local-only"]);
    let refused = fx.deps.upgrade(true).result.expect_err("refused");
    assert_eq!(refused.code(), "deps-lock-would-erase");
    assert_eq!(fx.files.lock_text(), lock);
    // A preview refuses exactly what applying it would.
    assert_eq!(
        fx.deps.upgrade(false).result.expect_err("refused").code(),
        "deps-lock-would-erase"
    );
}

/// A profile naming a repository no remote is registered for refuses the upgrade and writes
/// nothing.
#[test]
fn test_an_unregistered_repository_is_refused_and_nothing_is_written() {
    let (fx, _) = pulled();
    let lock = fx.files.lock_text();
    fx.profile(
        "dev",
        &[
            &demo_ref(),
            &Fixture::reference("file:///srv/stranger.git", "x"),
        ],
    );
    let refused = fx.deps.upgrade(true).result.expect_err("refused");
    assert!(matches!(refused, AppError::NotRegistered { .. }));
    assert_eq!(fx.files.lock_text(), lock);
}

/// A corrupt lock is refused by upgrade and left untouched.
#[test]
fn test_a_corrupt_lock_is_refused_and_stands() {
    let (fx, _) = pulled();
    fx.files.set_lock("not: [yaml");
    assert_eq!(
        fx.deps.upgrade(true).result.expect_err("refused").code(),
        "deps-unreadable"
    );
    assert_eq!(fx.files.lock_text().as_deref(), Some("not: [yaml"));
}

/// Two profiles pinning one item at different commits is a conflict, refused.
#[test]
fn test_two_commits_for_one_item_are_a_conflict() {
    let (fx, sha) = pulled();
    let later = fx.remotes.commit(URL, &demo("1.1.0", "two"));
    fx.content.bundle(
        "project",
        &[
            crate::fakes::ENVELOPE,
            (
                "profiles/one.yaml",
                &format!("bundles:\n  - {}@{sha}\n", demo_ref()),
            ),
            (
                "profiles/two.yaml",
                &format!("bundles:\n  - {}@{later}\n", demo_ref()),
            ),
        ],
    );
    assert!(matches!(
        fx.deps.upgrade(true).result.expect_err("refused"),
        AppError::Conflict { .. }
    ));
}

/// A move to a tree that is no bundle is listed by its header with the reason said, with
/// everything the old tree had shown as removed.
#[test]
fn test_a_move_to_something_that_is_not_a_bundle_is_listed_by_its_header_with_the_reason() {
    let (fx, sha) = pulled();
    fx.remotes
        .delete(URL, &[&format!("{BUNDLES}/demo/bundle.yaml")]);
    fx.remotes
        .commit(URL, &[(&format!("{BUNDLES}/demo/note.txt"), "x")]);
    let outcome = fx.deps.upgrade(false);
    assert!(
        outcome
            .notices
            .iter()
            .any(|n| matches!(n, Notice::Unlisted { .. })),
        "{:?}",
        outcome.notices
    );
    let report = ok(outcome);
    assert_eq!(report.changes.len(), 1);
    assert_eq!(report.changes[0].from_sha, sha);
    // The new side reads as no bundle at all: everything the old one had is
    // shown as gone, and the files say what actually differs.
    assert!(report.changes[0]
        .items
        .iter()
        .all(|i| i.change == pin_changes::Change::Removed));
    assert!(!report.changes[0].files.is_empty());
}

/// A tree that cannot be moved is said and the new lock stands, since moving the worktree is
/// best effort.
#[test]
fn test_a_tree_that_cannot_be_moved_is_said_and_the_lock_stands() {
    let (fx, _) = pulled();
    let later = commit(&fx, &mcp("1.1.0", "fixture-mcp-one", "ONE"));
    fx.files.fail_installs(true);
    let outcome = fx.deps.upgrade(true);
    assert!(outcome.notices.iter().any(|n| matches!(n, Notice::TreeNotMoved { cause, .. } if cause.code() == "deps-files-write")), "{:?}", outcome.notices);
    ok(outcome);
    assert!(fx.files.lock_text().expect("a lock").contains(&later));
}

/// A tag pin never moves on an upgrade, while a branch does.
#[test]
fn test_a_tag_pin_stays_where_the_tag_is() {
    let fx = Fixture::new();
    let sha = fx.origin("origin", URL);
    fx.remotes.tag(URL, "v1", &sha);
    fx.profile("dev", &[&format!("{}@tag:v1", demo_ref())]);
    ok(fx.deps.pull(false, true));
    assert!(fx.files.lock_text().expect("a lock").contains("kind: tag"));
    commit(&fx, &mcp("1.1.0", "x", "Y"));
    assert!(ok(fx.deps.upgrade(false)).changes.is_empty());
}

/// A closure that was fully read says nothing of preserving entries.
#[test]
fn test_a_complete_closure_says_nothing_of_preserving_entries() {
    let (fx, _) = pulled();
    fx.remotes.commit(URL, &demo("1.1.0", "two"));
    let outcome = fx.deps.upgrade(false);
    assert!(
        !outcome
            .notices
            .iter()
            .any(|n| matches!(n, Notice::ClosureIncompleteUpgrade { .. })),
        "{:?}",
        outcome.notices
    );
}

/// A pulled `demo` whose profile asks for `selector`, the first commit tagged
/// `v1.0.0`.
fn pulled_at(selector: &str) -> (Fixture, String) {
    let fx = Fixture::new();
    let sha = fx.origin("origin", URL);
    fx.remotes.tag(URL, "v1.0.0", &sha);
    fx.profile("dev", &[&format!("{}@{selector}", demo_ref())]);
    ok(fx.deps.pull(false, true));
    (fx, sha)
}

/// A semver range upgrades to the newest matching tag, never past what the range allows.
#[test]
fn test_a_ranged_dependency_upgrades_to_the_newest_tag_its_range_allows() {
    let (fx, sha) = pulled_at("^1.0");
    assert!(fx.files.lock_text().expect("a lock").contains("v1.0.0"));
    let minor = commit(&fx, &mcp("1.1.0", "fixture-mcp-one", "ONE"));
    fx.remotes.tag(URL, "v1.1.0", &minor);
    let major = commit(&fx, &mcp("2.0.0", "fixture-mcp-one", "ONE"));
    fx.remotes.tag(URL, "v2.0.0", &major);
    let report = ok(fx.deps.upgrade(true));
    assert_eq!(report.changes.len(), 1);
    let change = &report.changes[0];
    assert_eq!(
        (change.from_version.as_str(), change.to_version.as_str()),
        ("v1.0.0", "v1.1.0")
    );
    assert_eq!(
        (change.from_sha.as_str(), change.to_sha.as_str()),
        (sha.as_str(), minor.as_str())
    );
    assert!(fx.files.lock_text().expect("a lock").contains(&minor));
}

/// A move within a semver line is disclosed as compatible.
#[test]
fn test_an_upgrade_discloses_a_move_within_a_line_as_compatible() {
    let (fx, _) = pulled_at("^1.0");
    let minor = commit(&fx, &mcp("1.1.0", "fixture-mcp-one", "ONE"));
    fx.remotes.tag(URL, "v1.1.0", &minor);
    let report = ok(fx.deps.upgrade(false));
    assert_eq!(report.changes[0].compat, Some(Compat::Compatible));
}

/// A move across a major version is disclosed as breaking.
#[test]
fn test_an_upgrade_discloses_a_move_across_a_major_as_breaking() {
    let (fx, _) = pulled_at(">=1.0");
    let major = commit(&fx, &mcp("2.0.0", "fixture-mcp-one", "ONE"));
    fx.remotes.tag(URL, "v2.0.0", &major);
    let report = ok(fx.deps.upgrade(false));
    assert_eq!(report.changes[0].to_version, "v2.0.0");
    assert_eq!(report.changes[0].compat, Some(Compat::Breaking));
}

/// Below 1.0.0 a minor bump is the breaking one, and is disclosed as such.
#[test]
fn test_an_upgrade_discloses_a_zero_point_minor_bump_as_breaking() {
    let fx = Fixture::new();
    let sha = fx.origin("origin", URL);
    fx.remotes.tag(URL, "v0.3.0", &sha);
    fx.profile("dev", &[&format!("{}@>=0.3", demo_ref())]);
    ok(fx.deps.pull(false, true));
    let later = commit(&fx, &mcp("0.4.0", "fixture-mcp-one", "ONE"));
    fx.remotes.tag(URL, "v0.4.0", &later);
    let report = ok(fx.deps.upgrade(false));
    assert_eq!(report.changes[0].compat, Some(Compat::Breaking));
}

/// A dependency that follows a branch has no tag, so the bundle's own version classifies the
/// move.
#[test]
fn test_a_branch_tracked_move_is_classified_by_the_bundle_s_own_version() {
    let (fx, _) = pulled();
    commit(&fx, &mcp("1.1.0", "fixture-mcp-one", "ONE"));
    let report = ok(fx.deps.upgrade(false));
    assert_eq!(report.changes[0].compat, Some(Compat::Compatible));
}

/// Where the version says nothing, a change is classified unknown: it is shown as a possible
/// break, never refused.
#[test]
fn test_a_move_that_leaves_the_version_alone_is_unknown() {
    let (fx, _) = pulled();
    commit(&fx, &mcp("1.0.0", "fixture-mcp-two", "TWO"));
    let report = ok(fx.deps.upgrade(false));
    assert_eq!(report.changes.len(), 1);
    assert_eq!(report.changes[0].compat, Some(Compat::Unknown));
}
