//! `deps list`, `deps hold` and `deps hold --undo` over the fakes.

use coded_diagnostic::Diagnostic;

use crate::fakes::{demo, Fixture};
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

/// A project with nothing installed lists an empty closure.
#[test]
fn test_nothing_installed_lists_empty() {
    let fx = Fixture::new();
    let listing = ok(fx.deps.list());
    assert_eq!((listing.count, listing.deps.len()), (0, 0));
}

/// The listing names each dependency with its reference, locked commit, origin remote and URL,
/// unconstrained and not held.
#[test]
fn test_the_listing_names_each_dependency_its_commit_and_its_origin() {
    let (fx, sha) = pulled();
    let listing = ok(fx.deps.list());
    assert_eq!(listing.count, 1);
    let row = &listing.deps[0];
    assert_eq!(row.name, "demo");
    assert_eq!(row.reference, demo_ref());
    assert_eq!(
        (row.sha.as_str(), row.origin.as_str(), row.url.as_str()),
        (sha.as_str(), "origin", URL)
    );
    assert_eq!((row.constraint.as_str(), row.held), ("", false));
}

/// Rows are sorted by name then reference, carry the requested constraint, and show no origin
/// where no remote is registered for the URL.
#[test]
fn test_rows_are_sorted_by_name_then_reference_and_carry_the_constraint() {
    let (fx, sha) = pulled();
    fx.files.set_lock(&format!(
        "schema_version: 3\nbundles:\n  {b2}:\n    sha: {sha}\n    url: {URL}\n  {a}:\n    sha: {sha}\n    url: {URL}\n    requested_version: main\n  {b1}:\n    sha: {sha}\n    url: file:///srv/other.git\n",
        a = Fixture::reference(URL, "a"),
        b1 = Fixture::reference("file:///srv/other.git", "b"),
        b2 = Fixture::reference(URL, "b"),
    ));
    let rows = ok(fx.deps.list()).deps;
    let order: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| (r.name.as_str(), r.url.as_str()))
        .collect();
    assert_eq!(
        order,
        vec![("a", URL), ("b", URL), ("b", "file:///srv/other.git")]
    );
    assert_eq!(rows[0].constraint, "main");
    assert_eq!(rows[2].origin, "", "no remote is registered for it");
}

/// The listing is offline: an unreadable registry and an unreachable remote do not stop it, and
/// it touches no remote.
#[test]
fn test_the_listing_needs_no_registry_and_no_remote() {
    let (fx, _) = pulled();
    fx.files.set_registry("not: [yaml");
    fx.remotes.set_unreachable(URL, true);
    let before = fx.remotes.calls().len();
    let rows = ok(fx.deps.list()).deps;
    assert_eq!(rows[0].origin, "");
    assert_eq!(fx.remotes.calls().len(), before);
}

/// A read migrates in memory only: an older-generation lock is listed as current and its file
/// is neither rewritten nor touched.
#[test]
fn test_listing_a_generation_two_lock_reads_it_as_current_and_leaves_its_bytes() {
    let (fx, sha) = pulled();
    let v2 = format!(
        "schema_version: 2\nlocked_at: 2026-10-01T12:00:00Z\nbundles:\n  {}:\n    sha: {sha}\n    url: {URL}\n    fetched_at: 2026-09-30T08:00:00Z\n    held: true\n",
        demo_ref()
    );
    fx.files.set_lock(&v2);
    let writes = fx.files.lock_writes();
    let rows = ok(fx.deps.list()).deps;
    assert_eq!((rows[0].sha.as_str(), rows[0].held), (sha.as_str(), true));
    assert_eq!(fx.files.lock_text().as_deref(), Some(v2.as_str()));
    assert_eq!(fx.files.lock_writes(), writes, "a read writes nothing");
}

/// A lock from a newer generation is refused as too new, with the code a client matches.
#[test]
fn test_a_newer_lock_is_refused_by_the_listing_as_too_new() {
    let (fx, _) = pulled();
    fx.files.set_lock("schema_version: 4\nbundles: {}\n");
    let refused = fx.deps.list().result.expect_err("refused");
    assert_eq!(refused.code(), "deps-too-new");
}

/// A corrupt lock is refused by the listing as unreadable.
#[test]
fn test_a_corrupt_lock_is_refused_by_the_listing() {
    let (fx, _) = pulled();
    fx.files.set_lock("not: [yaml");
    assert_eq!(
        fx.deps.list().result.expect_err("refused").code(),
        "deps-unreadable"
    );
}

/// A hold by short or canonical name is recorded once (a repeat writes nothing) and shows in
/// the listing, and releasing it removes the mark while keeping the lock entry.
#[test]
fn test_a_hold_is_recorded_once_by_short_or_canonical_name_and_released() {
    let (fx, sha) = pulled();
    let writes = fx.files.lock_writes();
    let held = ok(fx.deps.hold("origin/demo", true));
    assert_eq!((held.status, held.name.as_str()), ("held", "origin/demo"));
    // The identity the short name expands to (OD-40: its Dependency's name).
    assert_eq!(held.identity, demo_ref());
    assert!(ok(fx.deps.list()).deps[0].held);
    assert_eq!(fx.files.lock_writes(), writes + 1);
    ok(fx.deps.hold(&demo_ref(), true));
    assert_eq!(
        fx.files.lock_writes(),
        writes + 1,
        "a hold already held writes nothing"
    );
    let released = ok(fx.deps.hold("origin/demo", false));
    assert_eq!(released.status, "released");
    assert!(!ok(fx.deps.list()).deps[0].held);
    assert!(fx.files.lock_text().expect("a lock").contains(&sha));
    assert!(!fx.files.lock_text().expect("a lock").contains("held"));
}

/// Holding or releasing a local bundle holds nothing: it reports not-tracked with a notice,
/// because the lockfile does not track it.
#[test]
fn test_holding_a_bundle_of_this_project_holds_nothing_and_says_so() {
    let (fx, _) = pulled();
    fx.files.author("mine", &[("bundle.yaml", "version: 1\n")]);
    for held in [true, false] {
        let outcome = fx.deps.hold("mine", held);
        let notices = outcome.notices.clone();
        let result = ok(outcome);
        assert_eq!(
            (result.status, result.name.as_str()),
            ("not_tracked", "mine")
        );
        assert_eq!(result.identity, "");
        let verb = if held { "hold" } else { "release" };
        assert!(
            matches!(&notices[..], [Notice::LocalNotTracked { verb: said, .. }] if said == verb),
            "{notices:?}"
        );
    }
}

/// A name that is neither a dependency nor a local bundle is refused, never reported held or
/// released.
#[test]
fn test_a_name_that_is_nothing_is_refused_never_reported_held() {
    let (fx, _) = pulled();
    match fx.deps.hold("typo", true).result.expect_err("refused") {
        AppError::NothingToHold { name, verb } => {
            assert_eq!((name.as_str(), verb.as_str()), ("typo", "hold"))
        }
        other => panic!("{other:?}"),
    }
    match fx.deps.hold("typo", false).result.expect_err("refused") {
        AppError::NothingToHold { verb, .. } => assert_eq!(verb, "release"),
        other => panic!("{other:?}"),
    }
}

/// A hold never overwrites a lock it cannot read: it is refused and the file stands.
#[test]
fn test_a_hold_over_a_corrupt_lock_is_refused_and_the_file_stands() {
    let (fx, _) = pulled();
    fx.files.set_lock("not: [yaml");
    assert!(fx.deps.hold("origin/demo", true).result.is_err());
    assert_eq!(fx.files.lock_text().as_deref(), Some("not: [yaml"));
}

/// A dependency of a second remote is held by its own remote's name, leaving the other remote's
/// entry unheld.
#[test]
fn test_a_lock_entry_of_another_remote_is_held_by_its_own_name() {
    let (fx, _) = pulled();
    fx.origin("other", "file:///srv/other.git");
    fx.profile(
        "dev",
        &[
            &demo_ref(),
            &Fixture::reference("file:///srv/other.git", "demo"),
        ],
    );
    ok(fx.deps.pull(false, true));
    ok(fx.deps.hold("other/demo", true));
    let rows = ok(fx.deps.list()).deps;
    let held: Vec<(&str, bool)> = rows.iter().map(|r| (r.origin.as_str(), r.held)).collect();
    assert_eq!(held, vec![("origin", false), ("other", true)]);
    let _ = demo("1.0.0", "x");
}
