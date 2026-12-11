//! The text renderings. Go: `renderCachePlan`, `renderDoctorSummary` (release/0.7).

use daemon_proto::v1::{CleanResponse, CleanTarget};
use doctor_checks::{Check, Report, Status};

use crate::text::{clean, doctor, human};

fn render(f: impl FnOnce(&mut Vec<u8>) -> std::io::Result<()>) -> String {
    let mut out = Vec::new();
    f(&mut out).unwrap();
    String::from_utf8(out).unwrap()
}

/// Byte counts render in B, KB or MB with one decimal, as a person reads them.
#[test]
fn sizes_read_as_a_person_does() {
    assert_eq!(human(512), "512 B");
    assert_eq!(human(2048), "2.0 KB");
    assert_eq!(human(5 * 1024 * 1024), "5.0 MB");
}

fn target(present: bool, bytes: u64) -> CleanTarget {
    CleanTarget {
        rel: ".ctxloom/cache/context".to_string(),
        path: String::new(),
        present,
        bytes,
        rebuild: "ctxloom run".to_string(),
        removed: false,
    }
}

/// The clean report names each present path and the command that rebuilds it, and says removed
/// once applied.
#[test]
fn the_plan_names_each_present_path_and_its_rebuild() {
    let report = CleanResponse {
        applied: false,
        items: vec![target(true, 2048), target(false, 0)],
        bytes: 2048,
        ..CleanResponse::default()
    };
    let text = render(|o| clean(&report, o));
    assert!(text.contains("would remove 2.0 KB"));
    assert!(text.contains(".ctxloom/cache/context") && text.contains("rebuild: ctxloom run"));
    let applied = CleanResponse {
        applied: true,
        ..report
    };
    assert!(render(|o| clean(&applied, o)).contains("ctxloom removed"));
}

/// A clean report with nothing present says there is nothing to clean.
#[test]
fn nothing_present_says_so() {
    let report = CleanResponse {
        applied: false,
        items: vec![target(false, 0)],
        bytes: 0,
        ..CleanResponse::default()
    };
    assert!(render(|o| clean(&report, o)).starts_with("Nothing to clean"));
}

fn row(status: Status, remedy: &str) -> Check {
    Check {
        check: "x-check".to_string(),
        name: "x".to_string(),
        status,
        detail: "detail".to_string(),
        remedy: remedy.to_string(),
    }
}

/// The doctor text lists every check and ends with the warning count and the first fix.
#[test]
fn the_report_lists_every_check_and_counts_the_warnings_with_the_first_fix() {
    let report = Report {
        checks: vec![row(Status::Ok, ""), row(Status::Warn, "do this")],
    };
    let text = render(|o| doctor(&report, o));
    assert!(text.contains("[warn]") && text.contains("[ok]"), "{text}");
    assert!(text.contains("1 warning(s); first fix: do this"));
}

/// A doctor report with no warnings says so, and failures are counted ahead of warnings.
#[test]
fn a_clean_report_says_so_and_a_failure_is_counted_first() {
    let clean_report = Report {
        checks: vec![row(Status::Ok, "")],
    };
    assert!(render(|o| doctor(&clean_report, o)).contains("No warnings."));
    let failing = Report {
        checks: vec![row(Status::Fail, "fix it"), row(Status::Warn, "")],
    };
    assert!(
        render(|o| doctor(&failing, o)).contains("1 failure(s), 1 warning(s); first fix: fix it")
    );
}

/// The size unit steps up exactly at 1024 bytes, not before, and the largest value still
/// renders.
#[test]
fn a_size_changes_unit_exactly_at_a_kilobyte() {
    assert_eq!(human(1023), "1023 B");
    assert_eq!(human(1024), "1.0 KB");
    assert_eq!(human(1024 * 1024 - 1), "1024.0 KB");
    assert_eq!(human(1024 * 1024), "1.0 MB");
    assert_eq!(human(u64::MAX), "16.0 EB");
}

/// Doctor shows a fix line only for a failing or warning row that has a remedy, and counts
/// failures and warnings exactly.
#[test]
fn the_failure_count_is_exact_and_a_row_shows_a_fix_only_where_there_is_one() {
    let report = Report {
        checks: vec![
            row(Status::Fail, "mend a"),
            row(Status::Fail, "mend b"),
            row(Status::Warn, ""),
            row(Status::Ok, "ignored remedy"),
        ],
    };
    let text = render(|o| doctor(&report, o));
    assert_eq!(
        text,
        "ctxloom doctor\n\
         \x20 [fail] x-check x: detail\n\
         \x20     fix: mend a\n\
         \x20 [fail] x-check x: detail\n\
         \x20     fix: mend b\n\
         \x20 [warn] x-check x: detail\n\
         \x20 [ok] x-check x: detail\n\
         2 failure(s), 1 warning(s); first fix: mend a\n"
    );
}
