//! The skipped refresh as words.

use super::*;

fn refresh(wrote: &[&str], released: &[&str], refused: &[&str]) -> v1::ProjectRefresh {
    let words = |kinds: &[&str]| kinds.iter().map(ToString::to_string).collect();
    v1::ProjectRefresh {
        target: "/p".to_string(),
        engines: vec![v1::RefreshEngine {
            engine: "projects/calm-otter/engines/claude-code".to_string(),
            written_kinds: words(wrote),
            released_kinds: words(released),
            refused_kinds: refused
                .iter()
                .map(|kind| v1::RefusedKind {
                    kind: kind.to_string(),
                    reason: "aborting project refresh: cannot write the answer: not json"
                        .to_string(),
                    fix: "the pull itself landed and wrote nothing into the project; fix what is named, then run `ctxloom deps pull --materialize` again".to_string(),
                })
                .collect(),
        }],
    }
}

fn said(refresh: &v1::ProjectRefresh) -> String {
    let mut out = Vec::new();
    text(&mut out, refresh, "rerun --yes").expect("written");
    String::from_utf8(out).expect("utf-8")
}

/// A skipped refresh names what it would write and release per engine, and its apply line limits materialize to exactly those surfaces.
#[test]
fn test_writes_and_releases_are_named_and_the_apply_line_limits_materialize_to_them() {
    assert_eq!(
        said(&refresh(&["hooks", "mcp"], &["skills"], &[])),
        "  Project refresh skipped: without --materialize nothing was written into /p.\n    \
         claude-code: would write hooks, mcp; would release skills\n    \
         Apply it with 'rerun --yes', or 'ctxloom project materialize --yes --surface hooks --surface mcp --surface skills'.\n"
    );
}

/// A refused kind is named with its reason and fix, and no apply line is offered.
#[test]
fn test_a_refused_kind_is_named_with_its_reason_and_fix_and_has_no_apply_line() {
    let said = said(&refresh(&[], &[], &["hooks"]));
    assert_eq!(
        said,
        "  Project refresh skipped: without --materialize nothing was written into /p.\n    \
         claude-code: hooks refused: aborting project refresh: cannot write the answer: not json\n      \
         fix: the pull itself landed and wrote nothing into the project; fix what is named, then run `ctxloom deps pull --materialize` again\n"
    );
}
