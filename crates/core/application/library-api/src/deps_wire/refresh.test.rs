//! The skipped refresh as words and as its API message.

use deps_application::{AppError, Refresh, RefreshEngine, RefusedKind};
use presentation::Catalog;

use super::*;

fn catalog() -> Catalog {
    Catalog::en_us(&[deps_application::EN_US]).expect("a catalog")
}

fn refresh(wrote: &[&str], released: &[&str], refused: &[&str]) -> Refresh {
    Refresh {
        target: "/p".to_string(),
        engines: vec![RefreshEngine {
            engine: "claude-code".to_string(),
            wrote: wrote.iter().map(ToString::to_string).collect(),
            released: released.iter().map(ToString::to_string).collect(),
            refused: refused
                .iter()
                .map(|kind| RefusedKind {
                    kind: kind.to_string(),
                    cause: Box::new(AppError::RefreshAborted {
                        cause: coded_diagnostic::Report::of(&AppError::Output {
                            detail: "not json".to_string(),
                        }),
                    }),
                })
                .collect(),
        }],
    }
}

/// A project-refresh message names each engine as a resource and, for a refused kind, carries the reason in words and the fix.
#[test]
fn test_the_message_carries_the_reason_and_fix_of_a_refused_kind() {
    let skipped = view(&refresh(&["hooks"], &[], &["settings"]), &catalog());
    let message = message("projects/p", &skipped);
    let engine = &message.engines[0];
    assert_eq!(engine.engine, "projects/p/engines/claude-code");
    assert_eq!(engine.written_kinds, ["hooks"]);
    assert!(engine.released_kinds.is_empty());
    assert_eq!(engine.refused_kinds[0].kind, "settings");
    assert_eq!(
        engine.refused_kinds[0].reason,
        "aborting project refresh: cannot write the answer: not json"
    );
    assert!(engine.refused_kinds[0]
        .fix
        .contains("deps pull --materialize"));
    assert_eq!(message.target, "/p");
}

/// A refresh counts as applied only when it wrote or released something, never when everything was refused.
#[test]
fn test_it_applies_only_when_it_would_write_or_release() {
    let applies_to = |wrote: &[&str], released: &[&str], refused: &[&str]| {
        applies(&view(&refresh(wrote, released, refused), &catalog()))
    };
    assert!(applies_to(&["hooks"], &[], &[]));
    assert!(applies_to(&[], &["skills"], &[]));
    assert!(!applies_to(&[], &[], &["hooks"]));
}
