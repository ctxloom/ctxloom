//! The deps noun's messages, from views made by hand.

use std::collections::BTreeMap;

use deps_application::{DepRow, ExecDelta, FileChange, ItemChange};

use super::*;

/// A repository's own diagnostic, as the adapters give one.
fn cause(detail: &str) -> Report {
    Report::new("remote-git-said")
        .arg("label", "fetch")
        .arg("said", detail)
}

fn spec(command: &str, env: &[(&str, &str)]) -> ExecSpec {
    ExecSpec {
        command: command.to_string(),
        args: vec!["--serve".to_string()],
        env: env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
        url: "https://mcp.example.test".to_string(),
        headers: [("Authorization".to_string(), "<0badf00d>".to_string())]
            .into_iter()
            .collect(),
    }
}

fn change(compat: Option<Compat>) -> PinChange {
    PinChange {
        identity: "ctxloom+git://h/r//bundles/kit".to_string(),
        url: "https://h/r".to_string(),
        from_sha: "a".repeat(40),
        to_sha: "b".repeat(40),
        from_version: "v1.0.0".to_string(),
        to_version: "v2.0.0".to_string(),
        compat,
        items: vec![
            ItemChange {
                kind: "mcp",
                name: "srv".to_string(),
                change: Change::Modified,
                exec: Some(ExecDelta {
                    before: Some(spec("one", &[("K", "<11111111>")])),
                    after: Some(spec("two", &[("K", "<22222222>")])),
                }),
            },
            ItemChange {
                kind: "hook",
                name: "guard".to_string(),
                change: Change::Removed,
                exec: Some(ExecDelta {
                    before: Some(spec("guard.sh", &[])),
                    after: None,
                }),
            },
        ],
        files: vec![FileChange {
            path: "scripts/guard.sh".to_string(),
            change: Change::Added,
            diff: "+echo\n".to_string(),
        }],
    }
}

// OD-40, B4: `PinChange`, `old_`/`new_` (AIP-140), the spec of what a hook
// or server runs before and after, its values the view's fingerprints.
#[test]
fn test_a_pin_change_is_its_message_old_and_new() {
    let message = pin_change(&change(Some(Compat::Breaking)));
    assert_eq!(message.reference, "ctxloom+git://h/r//bundles/kit");
    assert_eq!(message.url, "https://h/r");
    assert_eq!(
        (message.old_commit.as_str(), message.new_commit.as_str()),
        ("a".repeat(40).as_str(), "b".repeat(40).as_str())
    );
    assert_eq!(
        (message.old_version.as_str(), message.new_version.as_str()),
        ("v1.0.0", "v2.0.0")
    );
    assert_eq!(
        message.compatibility,
        v1::pin_change::Compatibility::Breaking as i32
    );
    let server = &message.items[0];
    assert_eq!(server.kind, v1::ItemKind::McpServer as i32);
    assert_eq!(server.item, "srv");
    assert_eq!(server.change, v1::ChangeKind::Modified as i32);
    let exec = server.exec.as_ref().expect("what it runs");
    let old = exec.old_spec.as_ref().expect("old");
    let new = exec.new_spec.as_ref().expect("new");
    assert_eq!((old.command.as_str(), new.command.as_str()), ("one", "two"));
    assert_eq!(old.args, ["--serve"]);
    assert_eq!(old.env["K"], "<11111111>");
    assert_eq!(new.env["K"], "<22222222>");
    assert_eq!(new.url, "https://mcp.example.test");
    assert_eq!(new.headers["Authorization"], "<0badf00d>");
    let hook = &message.items[1];
    assert_eq!(hook.kind, v1::ItemKind::Hook as i32);
    assert_eq!(hook.change, v1::ChangeKind::Removed as i32);
    assert!(hook.exec.as_ref().expect("exec").new_spec.is_none());
    let file = &message.files[0];
    assert_eq!(file.path, "scripts/guard.sh");
    assert_eq!(file.change, v1::ChangeKind::Added as i32);
    assert_eq!(file.diff, "+echo\n");
}

#[test]
fn test_each_classification_is_its_value_and_a_first_pin_none() {
    use v1::pin_change::Compatibility;
    let cases = [
        (None, Compatibility::Unspecified),
        (Some(Compat::Breaking), Compatibility::Breaking),
        (Some(Compat::Compatible), Compatibility::Compatible),
        (Some(Compat::Unknown), Compatibility::Unknown),
    ];
    for (compat, want) in cases {
        assert_eq!(pin_change(&change(compat)).compatibility, want as i32);
    }
}

#[test]
fn test_each_pull_status_is_its_state() {
    use v1::pull_result::State;
    for (status, state) in [
        ("installed", State::Installed),
        ("reinstalled", State::Reinstalled),
        ("skipped", State::Kept),
        ("failed", State::Failed),
        ("other", State::Unspecified),
    ] {
        assert_eq!(pull_state(status), state as i32, "{status}");
    }
}

#[test]
fn test_each_selector_and_reason_word_is_its_value() {
    use v1::dependency_check::{Selector, UncheckedReason};
    for (word, want) in [
        ("sha", Selector::Sha),
        ("tag", Selector::Tag),
        ("version", Selector::Version),
        ("branch", Selector::Branch),
        ("other", Selector::Unspecified),
    ] {
        assert_eq!(selector(word), want as i32, "{word}");
    }
    for (word, want) in [
        ("unparseable", UncheckedReason::Unparseable),
        ("unresolvable", UncheckedReason::Unresolvable),
        ("not_refreshed", UncheckedReason::NotRefreshed),
        ("other", UncheckedReason::Unspecified),
    ] {
        assert_eq!(unchecked_reason(word), want as i32, "{word}");
    }
}

// The counts of a whole check: its entries and those with no commit.
#[test]
fn test_a_whole_check_counts_its_entries_and_the_skipped() {
    let report = CheckReport {
        entries: 3,
        updates: Vec::new(),
        unchecked: Vec::new(),
        refresh_failures: Vec::new(),
        skipped_empty: 2,
    };
    let message = checked("projects/p", &report);
    assert_eq!((message.dependency_count, message.skipped_count), (3, 2));
    assert!(message.checks.is_empty());
}

// An upgrade that applied its moves has nothing left to apply.
#[test]
fn test_an_applied_upgrade_names_no_apply_command() {
    let report = UpgradeReport {
        applied: true,
        changes: vec![change(None)],
        incomplete: false,
        nothing_declared: false,
        removed: vec!["gone".to_string()],
    };
    let message = upgraded(&report, None);
    assert_eq!(message.applied, Some(true));
    assert_eq!(message.apply_command, "");
    assert_eq!(message.changes.len(), 1);
    assert_eq!(message.removed_references, ["gone"]);
    let preview = UpgradeReport {
        applied: false,
        ..report
    };
    assert_eq!(
        upgraded(&preview, Some("origin/kit")).apply_command,
        "ctxloom deps upgrade origin/kit --yes"
    );
}

fn row(reference: &str) -> DepRow {
    DepRow {
        name: reference.to_string(),
        reference: reference.to_string(),
        sha: "abc".to_string(),
        constraint: String::new(),
        held: true,
        origin: String::new(),
        url: String::new(),
    }
}

// A hold answers the Dependency the write named, never another row.
#[test]
fn test_a_hold_answers_the_dependency_it_named() {
    let listing = DepsListing {
        deps: vec![row("first"), row("second")],
        count: 2,
    };
    let held_one = |identity: &str| {
        held(
            "projects/p",
            &HoldResult {
                status: "held",
                name: identity.to_string(),
                identity: identity.to_string(),
            },
            &listing,
        )
    };
    assert_eq!(held_one("second").reference, "second");
    assert_eq!(held_one("absent"), v1::Dependency::default());
}

// A check lists the outdated entries with what was asked and resolved, then
// the unchecked ones with why; every refresh that failed is said.
#[test]
fn test_a_check_carries_each_entrys_fields_and_the_failed_refreshes() {
    use deps_application::{RefreshFailure, UncheckedRow, UpdateRow};
    use v1::dependency_check::State;
    let failures = vec![RefreshFailure {
        url: "file:///r.git".to_string(),
        error: cause("unreachable"),
    }];
    let report = CheckReport {
        entries: 2,
        updates: vec![UpdateRow {
            reference: "old".to_string(),
            kind: "fragment",
            current_sha: "a".to_string(),
            latest_sha: "b".to_string(),
            selector: "tag".to_string(),
            requested: "v1".to_string(),
            resolved: "v1.2".to_string(),
        }],
        unchecked: vec![UncheckedRow {
            reference: "lost".to_string(),
            url: "file:///l.git".to_string(),
            constraint: "v2".to_string(),
            reason: "unresolvable",
            error: cause("no such tag"),
        }],
        refresh_failures: failures.clone(),
        skipped_empty: 0,
    };
    let message = checked("projects/p", &report);
    let [outdated, unchecked] = &message.checks[..] else {
        panic!("two checks: {message:?}");
    };
    assert_eq!(outdated.state, State::Outdated as i32);
    assert_eq!(outdated.constraint, "v1");
    assert_eq!(outdated.resolved_version, "v1.2");
    assert_eq!(unchecked.state, State::Unchecked as i32);
    assert_eq!(unchecked.dependency, dependency_name("projects/p", "lost"));
    assert!(!unchecked.dependency.is_empty());
    assert_eq!(unchecked.reference, "lost");
    assert_eq!(unchecked.kind, v1::ItemKind::Bundle as i32);
    assert_eq!(
        unchecked.error.as_ref().map(|e| e.code.as_str()),
        Some("remote-git-said")
    );
    assert!(unchecked.error.as_ref().is_some_and(|e| e
        .args
        .iter()
        .any(|a| a.name == "said" && a.value == "no such tag")));
    assert_eq!(message.refresh_failures.len(), 1);
    assert_eq!(message.refresh_failures[0].url, "file:///r.git");
    let one = checked_one(
        "projects/p",
        &CheckedRef {
            reference: "old".to_string(),
            identity: "old".to_string(),
            in_lockfile: true,
            current_sha: "a".to_string(),
            latest_sha: "a".to_string(),
            up_to_date: true,
            refresh_failures: failures,
        },
    );
    assert_eq!(one.refresh_failures.len(), 1);
    assert_eq!(
        one.refresh_failures[0]
            .error
            .as_ref()
            .map(|e| e.code.as_str()),
        Some("remote-git-said")
    );
}

fn report() -> deps_application::CheckReport {
    deps_application::CheckReport {
        entries: 3,
        updates: Vec::new(),
        unchecked: vec![
            deps_application::UncheckedRow {
                reference: "demo".to_string(),
                url: "file:///srv/r.git".to_string(),
                constraint: "^1".to_string(),
                reason: "unresolvable",
                error: cause("no such tag"),
            },
            deps_application::UncheckedRow {
                reference: "odd".to_string(),
                url: String::new(),
                constraint: String::new(),
                reason: "unparseable",
                error: cause("bad reference"),
            },
            deps_application::UncheckedRow {
                reference: "stale".to_string(),
                url: "file:///srv/s.git".to_string(),
                constraint: String::new(),
                reason: "not_refreshed",
                error: cause("unreachable"),
            },
        ],
        refresh_failures: vec![deps_application::RefreshFailure {
            url: "file:///srv/s.git".to_string(),
            error: cause("unreachable"),
        }],
        skipped_empty: 0,
    }
}

// `deps check` says each clone it could not refresh and each entry it could not
// resolve or parse as a warning in the response's own notices; an entry that
// was not checked because its clone was not refreshed is the refresh failure's
// to say, so it is not said twice.
#[test]
fn a_check_warns_of_each_failed_refresh_and_each_entry_it_could_not_check() {
    let said: Vec<String> = check_warnings(&report())
        .into_iter()
        .map(|notice| notice.to_string())
        .collect();
    // Each is its own code and args, the repository's diagnostic its cause:
    // the catalog renders both.
    assert_eq!(
        said,
        [
            "deps-application-notice-fetch-failed url=file:///srv/s.git cause=remote-git-said cause.label=fetch cause.said=unreachable",
            "deps-application-notice-check-unresolvable reference=demo constraint=^1 cause=remote-git-said cause.label=fetch cause.said=\"no such tag\"",
            "deps-application-notice-check-unparseable reference=odd cause=remote-git-said cause.label=fetch cause.said=\"bad reference\"",
        ]
    );
}
