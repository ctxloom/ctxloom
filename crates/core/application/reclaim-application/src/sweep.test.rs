//! The sweep's table of rows, over a fake of what a removal takes. Go:
//! j001300_closeout.feature's sweep scenarios and `operations.DecideSweep`
//! (release/0.7), minus the worktree rows (S11).

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use isolation_application::{IsolationError, Report, Row, Verdict as Worktree};
use session_index::{Captured, SessionRecord, View};
use sessions_application::{AppError, FilePlan, Refusal, Removal, RemoveRequest, State, Timestamp};

use crate::{Removals, SweepAction, SweepReport, SweepRequest, Verdict};

/// The sweep of the fake's own sessions.
async fn sweep(
    fake: &mut Fake,
    request: &SweepRequest,
) -> Result<SweepReport, crate::ReclaimError> {
    let views = fake.views.clone();
    crate::sweep(fake, &views, request).await
}

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 86_400;

fn ready<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("a fake never waits"),
    }
}

fn at(seconds: i64) -> Timestamp {
    Timestamp { seconds, nanos: 0 }
}

fn view(harp: &str, state: State, ended_days_ago: i64, kept: bool) -> View {
    View {
        record: SessionRecord {
            id: String::new(),
            harp: harp.to_string(),
            project_id: "calm-otter-id".to_string(),
            project_dir: String::new(),
            output_dir: String::new(),
            engine: String::new(),
            origin: None,
            native_id: String::new(),
            transcript_path: String::new(),
            engine_version: String::new(),
            rotations: Vec::new(),
            kept,
            started_at: at(NOW - (ended_days_ago + 1) * DAY),
            ended_at: Some(at(NOW - ended_days_ago * DAY)),
            incarnation: 1,
            last_captured: None,
            owner: None,
            closed: false,
            children: Vec::new(),
            title: String::new(),
            title_failure: String::new(),
            name: String::new(),
            loadout: None,
            context: None,
            outbox: None,
            context_epoch: 0,
            last_location: None,
        },
        state,
        title: None,
        captured: Some(Captured { bytes: 10 }),
        pending: Vec::new(),
    }
}

/// Lists its views; a purge answers what `refusal` says, and records what it
/// was asked.
#[derive(Default)]
struct Fake {
    views: Vec<View>,
    refusal: Option<Refusal>,
    asked: Vec<(String, bool)>,
    /// Files a person wrote in every session's plan.
    authored: Vec<String>,
    /// The scratch checkouts the sessions left, with their verdicts.
    scratch: Vec<Row>,
    /// What `worktrees` was asked: the session and whether to apply.
    worktrees_asked: Vec<(Option<String>, bool)>,
    /// The sessions' directories hold no file: each is its stream alone.
    no_files: bool,
}

fn scratch(harp: &str, name: &str, verdict: Worktree, reason: &str) -> Row {
    Row {
        harp: harp.to_string(),
        worktree: format!("ctxloom-wt-{name}"),
        path: format!("/home/.ctxloom/sessions/{harp}/work/ctxloom-wt-{name}"),
        owner_state: "dead",
        verdict,
        reason: reason.to_string(),
    }
}

impl Removals for Fake {
    fn worktrees(
        &mut self,
        project: Option<&str>,
        harp: &str,
        apply: bool,
    ) -> Result<Report, IsolationError> {
        assert_eq!(project, Some("calm-otter-id"));
        self.worktrees_asked.push((Some(harp.to_string()), apply));
        // As the leaf does: `apply` removes exactly the reapable ones.
        let rows: Vec<Row> = self
            .scratch
            .iter()
            .filter(|r| r.harp == harp)
            .cloned()
            .map(|mut r| {
                if apply && r.verdict == Worktree::Reapable {
                    r.verdict = Worktree::Reaped;
                }
                r
            })
            .collect();
        let count = |v: Worktree| rows.iter().filter(|r| r.verdict == v).count() as u64;
        Ok(Report {
            reaped: count(Worktree::Reaped),
            spared: count(Worktree::Spared),
            skipped: count(Worktree::Skipped),
            worktrees: rows,
            applied: apply,
        })
    }

    async fn remove(&mut self, request: RemoveRequest) -> Result<Removal, AppError> {
        self.asked.push((request.harp.clone(), request.yes));
        let mut files = FilePlan::default();
        if !self.no_files {
            files.destroy.push(sessions_application::PlanItem {
                path: String::new(),
                rel: "transcripts/transcript.jsonl".to_string(),
                class: sessions_application::Class::Machine,
                bytes: 10,
            });
        }
        for rel in &self.authored {
            files.destroy.push(sessions_application::PlanItem {
                path: String::new(),
                rel: rel.clone(),
                class: sessions_application::Class::Authored,
                bytes: 1,
            });
        }
        files.bytes_freed = if request.yes { 10 } else { 0 };
        Ok(Removal {
            harp: request.harp,
            applied: request.yes && self.refusal.is_none(),
            files,
            events_destroyed: 0,
            refusal: self.refusal.clone(),
            dead_letters: Vec::new(),
        })
    }
}

fn request(yes: bool) -> SweepRequest {
    SweepRequest {
        purge_cutoff: Some(at(NOW - 90 * DAY)),
        yes,
    }
}

fn verdict_of(report: &crate::SweepReport, harp: &str) -> Verdict {
    report
        .rows
        .iter()
        .find(|r| r.harp == harp)
        .unwrap_or_else(|| panic!("no row for {harp}"))
        .verdict
}

/// A report-only sweep marks each old session as planned with the command that would remove it, and purges nothing.
#[test]
fn a_report_plans_each_old_session_and_purges_none() {
    let mut fake = Fake {
        views: vec![
            view("amber-quiet-heron", State::Ended, 120, false),
            view("brisk-copper-moth", State::Ended, 120, false),
        ],
        ..Fake::default()
    };
    let report = ready(sweep(&mut fake, &request(false))).unwrap();
    assert_eq!(verdict_of(&report, "amber-quiet-heron"), Verdict::Planned);
    assert_eq!(verdict_of(&report, "brisk-copper-moth"), Verdict::Planned);
    assert!(fake.asked.iter().all(|(_, yes)| !yes));
    assert_eq!(report.counts["planned"], 2);
    assert_eq!(
        report.rows[0].command,
        "ctxloom session remove --session amber-quiet-heron --yes"
    );
}

/// Running sessions and ones whose liveness cannot be proven are skipped with a reason, are never offered to the removal, and an unproven one names the --even-if-live override.
#[test]
fn running_and_unproven_sessions_are_skipped_and_never_asked_about() {
    let mut fake = Fake {
        views: vec![
            view("teal-running-wren", State::Live, 120, false),
            view("slate-unproven-vole", State::Unknown, 120, false),
        ],
        ..Fake::default()
    };
    let report = ready(sweep(&mut fake, &request(true))).unwrap();
    assert!(fake.asked.is_empty());
    let running = &report.rows[0];
    assert_eq!(
        (running.verdict, running.reason.as_str()),
        (Verdict::Skipped, "it is running")
    );
    let unproven = &report.rows[1];
    assert_eq!(unproven.reason, "its liveness cannot be proven");
    assert_eq!(
        unproven.command,
        "ctxloom session remove --session slate-unproven-vole --even-if-live"
    );
}

/// A session marked keep is held, the row names the command that releases the keep, and no removal is asked.
#[test]
fn a_kept_session_is_held_and_the_release_is_named() {
    let mut fake = Fake {
        views: vec![view("brisk-copper-moth", State::Ended, 120, true)],
        ..Fake::default()
    };
    let report = ready(sweep(&mut fake, &request(true))).unwrap();
    assert_eq!(report.rows[0].verdict, Verdict::Held);
    assert_eq!(
        report.rows[0].command,
        "ctxloom session keep brisk-copper-moth --undo"
    );
    assert!(fake.asked.is_empty());
}

/// A session whose directory holds no files is still planned for purge and purged on confirmation.
#[test]
fn a_session_whose_directory_holds_nothing_is_still_purged() {
    for yes in [false, true] {
        let mut fake = Fake {
            views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
            no_files: true,
            ..Fake::default()
        };
        let report = ready(sweep(&mut fake, &request(yes))).unwrap();
        let want = if yes { Verdict::Done } else { Verdict::Planned };
        assert_eq!(report.rows[0].verdict, want, "yes={yes}: {report:?}");
        assert_eq!(
            fake.asked.last(),
            Some(&("amber-quiet-heron".to_string(), yes))
        );
    }
}

/// With no purge age configured every would-be purge is held and none is asked.
#[test]
fn without_a_purge_age_every_purge_is_held() {
    let mut fake = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 400, false)],
        ..Fake::default()
    };
    let none = SweepRequest {
        purge_cutoff: None,
        yes: true,
    };
    let report = ready(sweep(&mut fake, &none)).unwrap();
    assert_eq!(report.rows[0].verdict, Verdict::Held);
    assert!(fake.asked.is_empty());
    assert_eq!(report.purge_cutoff, None);
}

/// A session active more recently than the purge age is left alone.
#[test]
fn a_session_active_after_the_purge_age_is_left() {
    let mut fake = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 10, false)],
        ..Fake::default()
    };
    let report = ready(sweep(&mut fake, &request(true))).unwrap();
    assert_eq!(report.rows[0].verdict, Verdict::Left);
    assert!(fake.asked.is_empty());
}

/// When the removal refuses a purge for retention the session is held with a retention reason and nothing is applied.
#[test]
fn a_refusal_of_the_purge_holds_the_session() {
    let mut fake = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
        refusal: Some(Refusal::Retained {
            harp: "amber-quiet-heron".to_string(),
            detail: "it ended an hour ago".to_string(),
        }),
        ..Fake::default()
    };
    let report = ready(sweep(&mut fake, &request(true))).unwrap();
    assert_eq!(report.rows[0].verdict, Verdict::Held);
    assert!(report.rows[0].reason.contains("retention"));
    assert!(fake.asked.iter().all(|(_, yes)| !yes));
}

/// A purge row lists the authored files it would destroy, both planned and applied, and lists none when the removal is refused.
#[test]
fn a_purge_row_names_the_authored_files_it_destroys() {
    for yes in [false, true] {
        let mut fake = Fake {
            views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
            authored: vec!["design-notes.md".to_string()],
            ..Fake::default()
        };
        let report = ready(sweep(&mut fake, &request(yes))).unwrap();
        assert_eq!(report.rows[0].authored, ["design-notes.md"], "yes={yes}");
    }
    let mut held = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
        authored: vec!["design-notes.md".to_string()],
        refusal: Some(Refusal::Kept {
            harp: "amber-quiet-heron".to_string(),
        }),
        ..Fake::default()
    };
    let report = ready(sweep(&mut held, &request(true))).unwrap();
    assert!(report.rows[0].authored.is_empty());
}

/// Confirming purges the planned session, marks it done and counts the bytes reclaimed.
#[test]
fn yes_purges_the_planned_session() {
    let mut fake = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
        ..Fake::default()
    };
    let report = ready(sweep(&mut fake, &request(true))).unwrap();
    assert_eq!(report.rows[0].verdict, Verdict::Done);
    assert_eq!(report.rows[0].bytes, 10);
    assert_eq!(fake.asked.last().map(|a| a.1), Some(true));
}

/// The sweep asks the worktree step about each session separately, classifying with a plan first and never applying on its own classification.
#[test]
fn the_sweep_asks_the_worktree_leaf_for_each_session_with_its_own_decision() {
    let mut fake = Fake {
        views: vec![
            view("olive-dirty-finch", State::Ended, 120, false),
            view("teal-running-wren", State::Live, 0, false),
        ],
        ..Fake::default()
    };
    // Each session's first ask is the sweep's own classification; a purge
    // then classifies again, through `session remove`'s order.
    let first = |asked: &[(Option<String>, bool)]| {
        let mut seen: Vec<(Option<String>, bool)> = Vec::new();
        for ask in asked {
            if !seen.iter().any(|(harp, _)| *harp == ask.0) {
                seen.push(ask.clone());
            }
        }
        seen
    };
    ready(sweep(&mut fake, &request(false))).unwrap();
    assert_eq!(
        first(&fake.worktrees_asked),
        vec![
            (Some("olive-dirty-finch".to_string()), false),
            (Some("teal-running-wren".to_string()), false)
        ]
    );
    fake.worktrees_asked.clear();
    ready(sweep(&mut fake, &request(true))).unwrap();
    assert!(first(&fake.worktrees_asked)
        .iter()
        .all(|(_, apply)| !*apply));
}

/// A planned purge row carries its removal plan, listing what would be destroyed, unapplied.
#[test]
fn a_planned_purge_carries_its_removal() {
    let mut fake = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
        ..Fake::default()
    };
    let report = ready(sweep(&mut fake, &request(false))).unwrap();
    let removal = report.rows[0].removal.as_ref().expect("the removal");
    assert_eq!(removal.files.destroy.len(), 1);
    assert!(!removal.applied);
}

/// Each scratch checkout becomes its own row with the worktree verdict and reason it was classified under.
#[test]
fn each_scratch_checkout_is_a_row_with_its_verdict_and_reason() {
    let mut fake = Fake {
        views: vec![
            view("amber-quiet-heron", State::Ended, 120, false),
            view("olive-dirty-finch", State::Ended, 120, false),
            view("teal-running-wren", State::Live, 0, false),
        ],
        scratch: vec![
            scratch("amber-quiet-heron", "clean", Worktree::Reapable, ""),
            scratch(
                "olive-dirty-finch",
                "wip",
                Worktree::Spared,
                "session olive-dirty-finch has ended, but the worktree has uncommitted changes (or unknown state)",
            ),
            scratch(
                "teal-running-wren",
                "own",
                Worktree::Skipped,
                "its session is running: its lock is held",
            ),
        ],
        ..Fake::default()
    };
    let report = ready(sweep(&mut fake, &request(true))).unwrap();
    let rows: Vec<_> = report
        .rows
        .iter()
        .filter(|r| r.action == SweepAction::Worktree)
        .collect();
    assert_eq!(rows.len(), 3);
    let by = |name: &str| {
        rows.iter()
            .find(|r| r.reason.contains(name) || r.command.contains(name))
    };
    assert_eq!(rows[0].verdict, Verdict::Done);
    assert_eq!(rows[1].verdict, Verdict::Held);
    assert!(rows[1].reason.contains("uncommitted changes"));
    assert_eq!(rows[2].verdict, Verdict::Skipped);
    assert!(by("running").is_some());
}

/// A session with a spared or skipped worktree is itself spared from purge, with one spare row naming the preserved checkout, and is never offered to the removal.
#[test]
fn a_session_with_a_preserved_worktree_is_spared_from_purge() {
    for verdict in [Worktree::Spared, Worktree::Skipped] {
        let mut fake = Fake {
            views: vec![
                view("olive-dirty-finch", State::Ended, 120, false),
                view("amber-quiet-heron", State::Ended, 120, false),
            ],
            scratch: vec![
                scratch("olive-dirty-finch", "clean", Worktree::Reapable, ""),
                scratch("olive-dirty-finch", "wip", verdict, "uncommitted changes"),
            ],
            ..Fake::default()
        };
        let report = ready(sweep(&mut fake, &request(true))).unwrap();
        assert_eq!(
            fake.asked,
            vec![
                ("amber-quiet-heron".to_string(), false),
                ("amber-quiet-heron".to_string(), false),
                ("amber-quiet-heron".to_string(), true)
            ],
            "{verdict:?}: only the session without a preserved worktree is purged"
        );
        let spare: Vec<_> = report
            .rows
            .iter()
            .filter(|r| r.harp == "olive-dirty-finch" && r.action == SweepAction::Spare)
            .collect();
        assert_eq!(spare.len(), 1);
        assert_eq!(spare[0].verdict, Verdict::Left);
        assert!(spare[0].reason.contains("ctxloom-wt-wip"));
        assert!(spare[0].reason.contains("spared from reclaim and purge"));
        assert!(report
            .rows
            .iter()
            .all(|r| !(r.harp == "olive-dirty-finch" && r.action == SweepAction::Purge)));
    }
}

/// A worktree that is reaped or reapable does not spare its session, which is still planned for purge.
#[test]
fn a_reaped_or_reapable_worktree_does_not_spare_its_session() {
    for verdict in [Worktree::Reaped, Worktree::Reapable] {
        let mut fake = Fake {
            views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
            scratch: vec![scratch("amber-quiet-heron", "clean", verdict, "")],
            ..Fake::default()
        };
        let report = ready(sweep(&mut fake, &request(false))).unwrap();
        assert!(report.rows.iter().any(|r| r.action == SweepAction::Purge));
        assert!(report.rows.iter().all(|r| r.action != SweepAction::Spare));
    }
}

/// A reapable checkout is planned with the removal command that would remove it.
#[test]
fn a_reapable_checkout_is_planned_naming_the_leaf_that_removes_it() {
    let mut fake = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
        scratch: vec![scratch(
            "amber-quiet-heron",
            "clean",
            Worktree::Reapable,
            "",
        )],
        ..Fake::default()
    };
    let report = ready(sweep(&mut fake, &request(false))).unwrap();
    let row = report
        .rows
        .iter()
        .find(|r| r.action == SweepAction::Worktree)
        .unwrap();
    assert_eq!(row.verdict, Verdict::Planned);
    assert_eq!(
        row.command,
        "ctxloom session remove --session amber-quiet-heron --yes"
    );
}

/// A purge asks the removal for the named session twice as a preview and once applied, in that order.
#[test]
fn the_purge_names_the_session_and_its_scope() {
    let mut fake = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
        ..Fake::default()
    };
    ready(sweep(&mut fake, &request(true))).unwrap();
    assert_eq!(
        fake.asked,
        vec![
            ("amber-quiet-heron".to_string(), false),
            ("amber-quiet-heron".to_string(), false),
            ("amber-quiet-heron".to_string(), true),
        ]
    );
}

/// A session with nothing captured is still decided on like any other.
#[test]
fn a_session_with_nothing_captured_is_still_decided() {
    let mut uncaptured = view("amber-quiet-heron", State::Ended, 120, false);
    uncaptured.captured = None;
    let mut fake = Fake {
        views: vec![uncaptured],
        ..Fake::default()
    };
    let report = ready(sweep(&mut fake, &request(false))).unwrap();
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].action, SweepAction::Purge);
}

/// A session active exactly at the purge age counts as old enough and is purged.
#[test]
fn a_session_active_exactly_at_the_purge_age_is_purged() {
    let mut fake = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 90, false)],
        ..Fake::default()
    };
    let report = ready(sweep(&mut fake, &request(false))).unwrap();
    assert_eq!(report.rows[0].verdict, Verdict::Planned);
}

/// The bytes field is omitted from output only when zero.
#[test]
fn zero_bytes_are_skipped_and_others_are_not() {
    assert!(crate::sweep::is_zero(&0));
    assert!(!crate::sweep::is_zero(&1));
    assert!(!crate::sweep::is_zero(&10));
}

/// When a session is spared, its clean checkouts are held too, never applied, with a reason naming the preserved checkout.
#[test]
fn a_spared_session_keeps_its_clean_checkout_too() {
    for verdict in [Worktree::Spared, Worktree::Skipped] {
        let mut fake = Fake {
            views: vec![view("olive-dirty-finch", State::Ended, 120, false)],
            scratch: vec![
                scratch("olive-dirty-finch", "clean", Worktree::Reapable, ""),
                scratch("olive-dirty-finch", "wip", verdict, "uncommitted changes"),
            ],
            ..Fake::default()
        };
        let report = ready(sweep(&mut fake, &request(true))).unwrap();
        assert!(
            fake.worktrees_asked.iter().all(|(_, apply)| !apply),
            "{verdict:?}: a spared session's checkouts are never applied: {:?}",
            fake.worktrees_asked
        );
        let clean = report
            .rows
            .iter()
            .find(|r| r.action == SweepAction::Worktree && r.reason.contains("ctxloom-wt-clean"))
            .unwrap_or_else(|| panic!("no row for the clean checkout: {report:?}"));
        assert_eq!(clean.verdict, Verdict::Held, "{clean:?}");
        assert!(clean.command.is_empty(), "{clean:?}");
        assert!(
            clean.reason.contains("kept")
                && clean.reason.contains("spared")
                && clean.reason.contains("ctxloom-wt-wip"),
            "the clean row says why it was kept: {clean:?}"
        );
        assert_eq!(report.counts["done"], 0, "{report:?}");
        assert!(fake.asked.is_empty(), "{:?}", fake.asked);
    }
}

/// On confirmation an unspared session's clean checkouts are reaped and the session is purged after them.
#[test]
fn an_unspared_session_has_its_clean_checkouts_reaped_on_yes() {
    let mut fake = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
        scratch: vec![scratch(
            "amber-quiet-heron",
            "clean",
            Worktree::Reapable,
            "",
        )],
        ..Fake::default()
    };
    let report = ready(sweep(&mut fake, &request(true))).unwrap();
    assert_eq!(
        fake.worktrees_asked.first(),
        Some(&(Some("amber-quiet-heron".to_string()), false))
    );
    assert!(fake.worktrees_asked.iter().any(|(_, apply)| *apply));
    let row = report
        .rows
        .iter()
        .find(|r| r.action == SweepAction::Worktree)
        .unwrap();
    assert_eq!(row.verdict, Verdict::Done);
    assert_eq!(verdict_of(&report, "amber-quiet-heron"), Verdict::Done);
    assert_eq!(report.rows.last().map(|r| r.verdict), Some(Verdict::Done));
}

// Owner ruling 2026-11-14, extending 2026-11-13's: checkouts go ONLY as part
// of destroying their session, as with `session remove --session <harp>`. A session the
// sweep keeps, for any reason, keeps every checkout, its clean ones too; their
// rows are held, saying why the session was kept, and the leaf is never asked
// to apply. One case per reason the sweep keeps a session.
fn kept_session_keeps_every_checkout(
    case: &str,
    mut fake: Fake,
    request: &SweepRequest,
    why: &str,
) {
    let harp = fake.views[0].record.harp.clone();
    fake.scratch = vec![
        scratch(&harp, "clean", Worktree::Reapable, ""),
        scratch(&harp, "tidy", Worktree::Reapable, ""),
    ];
    let report = ready(sweep(&mut fake, request)).unwrap();
    assert!(
        fake.worktrees_asked.iter().all(|(_, apply)| !apply),
        "{case}: a kept session's checkouts are never applied: {:?}",
        fake.worktrees_asked
    );
    assert!(
        fake.asked.iter().all(|(_, yes)| !yes),
        "{case}: nothing is destroyed: {:?}",
        fake.asked
    );
    let checkouts: Vec<_> = report
        .rows
        .iter()
        .filter(|r| r.action == SweepAction::Worktree)
        .collect();
    assert_eq!(checkouts.len(), 2, "{case}: {report:?}");
    for name in ["ctxloom-wt-clean", "ctxloom-wt-tidy"] {
        let row = checkouts
            .iter()
            .find(|r| r.reason.contains(name))
            .unwrap_or_else(|| panic!("{case}: no row for {name}: {report:?}"));
        assert_eq!(row.verdict, Verdict::Held, "{case}: {row:?}");
        assert!(row.command.is_empty(), "{case}: {row:?}");
        assert!(
            row.reason.contains("kept") && row.reason.contains(why),
            "{case}: the row says why the checkout stayed ({why}): {row:?}"
        );
        assert!(
            !row.reason.contains("purge failed"),
            "{case}: no purge failed: {row:?}"
        );
    }
    assert_eq!(report.counts["done"], 0, "{case}: {report:?}");
}

/// A session marked keep holds every one of its checkouts.
#[test]
fn a_session_marked_keep_keeps_every_checkout() {
    let fake = Fake {
        views: vec![view("brisk-copper-moth", State::Ended, 120, true)],
        ..Fake::default()
    };
    kept_session_keeps_every_checkout("marked keep", fake, &request(true), "marked keep");
}

/// A session the removal refuses as kept holds every one of its checkouts.
#[test]
fn a_session_its_keep_refusal_holds_keeps_every_checkout() {
    let fake = Fake {
        views: vec![view("brisk-copper-moth", State::Ended, 120, false)],
        refusal: Some(Refusal::Kept {
            harp: "brisk-copper-moth".to_string(),
        }),
        ..Fake::default()
    };
    kept_session_keeps_every_checkout("keep refusal", fake, &request(true), "marked keep");
}

/// A session within its retention holds every one of its checkouts.
#[test]
fn a_session_within_its_retention_keeps_every_checkout() {
    let fake = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
        refusal: Some(Refusal::Retained {
            harp: "amber-quiet-heron".to_string(),
            detail: "it ended an hour ago".to_string(),
        }),
        ..Fake::default()
    };
    kept_session_keeps_every_checkout("retention", fake, &request(true), "retention");
}

/// A session active after the purge age holds every one of its checkouts.
#[test]
fn a_session_active_after_the_purge_age_keeps_every_checkout() {
    let fake = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 10, false)],
        ..Fake::default()
    };
    kept_session_keeps_every_checkout(
        "active since the purge age",
        fake,
        &request(true),
        "active after the purge age",
    );
}

/// With no purge age every session's checkouts are held.
#[test]
fn a_session_with_no_purge_age_keeps_every_checkout() {
    let fake = Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 400, false)],
        ..Fake::default()
    };
    let none = SweepRequest {
        purge_cutoff: None,
        yes: true,
    };
    kept_session_keeps_every_checkout("no purge age", fake, &none, "nothing is purged");
}

/// A report-only sweep holds the checkouts of a session it would keep.
#[test]
fn a_report_holds_the_checkouts_of_a_session_it_would_keep() {
    let fake = Fake {
        views: vec![view("brisk-copper-moth", State::Ended, 120, true)],
        ..Fake::default()
    };
    kept_session_keeps_every_checkout("report", fake, &request(false), "marked keep");
}

/// A checkout is held, not reaped, when its session's purge fails, and the reason says the purge failed.
#[test]
fn a_checkout_of_a_session_whose_purge_failed_is_held() {
    struct Failing(Fake);
    impl Removals for Failing {
        fn worktrees(
            &mut self,
            project: Option<&str>,
            harp: &str,
            apply: bool,
        ) -> Result<Report, IsolationError> {
            self.0.worktrees(project, harp, apply)
        }
        async fn remove(&mut self, request: RemoveRequest) -> Result<Removal, AppError> {
            if request.yes {
                return Err(AppError::NoSession { harp: request.harp });
            }
            self.0.remove(request).await
        }
    }
    let mut failing = Failing(Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
        // A checkout that will not go: it stays listed after the apply.
        scratch: vec![scratch(
            "amber-quiet-heron",
            "clean",
            Worktree::Reapable,
            "",
        )],
        ..Fake::default()
    });
    let views = failing.0.views.clone();
    let report = ready(crate::sweep(&mut failing, &views, &request(true))).unwrap();
    let checkout = report
        .rows
        .iter()
        .find(|r| r.action == SweepAction::Worktree)
        .unwrap();
    assert_eq!(checkout.verdict, Verdict::Held, "{checkout:?}");
    assert!(checkout.command.is_empty(), "{checkout:?}");
    assert!(
        checkout.reason.contains("kept") && checkout.reason.contains("purge failed"),
        "{checkout:?}"
    );
}

/// A purge the applied removal refuses, because the session changed after the plan, is held with the refusal's reason and not counted done.
#[test]
fn a_purge_the_apply_refuses_is_held_not_done() {
    struct Changed(Fake);
    impl Removals for Changed {
        fn worktrees(
            &mut self,
            project: Option<&str>,
            harp: &str,
            apply: bool,
        ) -> Result<Report, IsolationError> {
            self.0.worktrees(project, harp, apply)
        }
        async fn remove(&mut self, request: RemoveRequest) -> Result<Removal, AppError> {
            let yes = request.yes;
            let mut removal = self.0.remove(request).await?;
            if yes {
                removal.applied = false;
                removal.refusal = Some(Refusal::Retained {
                    harp: removal.harp.clone(),
                    detail: "it ran again".to_string(),
                });
            }
            Ok(removal)
        }
    }
    let mut changed = Changed(Fake {
        views: vec![view("amber-quiet-heron", State::Ended, 120, false)],
        ..Fake::default()
    });
    let views = changed.0.views.clone();
    let report = ready(crate::sweep(&mut changed, &views, &request(true))).unwrap();
    let row = report.rows.last().unwrap();
    assert_eq!(row.verdict, Verdict::Held, "{row:?}");
    assert!(row.reason.contains("it ran again"), "{row:?}");
    assert_eq!(report.counts["done"], 0, "{report:?}");
}

/// Each sweep action is written under its stable wire word.
#[test]
fn a_rows_action_is_written_under_its_wire_word() {
    let words = [
        (SweepAction::Keep, "keep"),
        (SweepAction::Skip, "skip"),
        (SweepAction::Spare, "spare"),
        (SweepAction::Purge, "purge"),
        (SweepAction::Worktree, "worktree"),
    ];
    for (action, word) in words {
        assert_eq!(action.name(), word);
    }
}
