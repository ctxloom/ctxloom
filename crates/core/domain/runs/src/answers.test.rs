//! What a titler's and a distill's answer is addressed to: the session to title and the
//! file to replace, decided with the turn's recorded answer.

use crate::aggregate::tests::{enqueue, Run};
use crate::{DistillPurpose, LaunchSpec, RecordTurnCompleted, RunEvent, RunMode, TitlePurpose};

fn run_with(spec: LaunchSpec) -> Run {
    let mut run = Run::new();
    run.command(crate::EnqueueRun {
        mode: RunMode::OneShot,
        spec: Some(spec),
        ..enqueue()
    })
    .unwrap();
    run
}

fn completed(answer: &str) -> RecordTurnCompleted {
    RecordTurnCompleted {
        turn: 1,
        answer: answer.to_string(),
        ..Default::default()
    }
}

fn titler() -> Run {
    run_with(LaunchSpec {
        title: Some(TitlePurpose {
            session: "s-target".to_string(),
            project_id: "p-1".to_string(),
            retitle: "rt-1".to_string(),
            attempt: 2,
            inputs: String::new(),
        }),
        ..Default::default()
    })
}

fn distiller(source_chars: u64) -> Run {
    run_with(LaunchSpec {
        distill: Some(DistillPurpose {
            reference: "fragments/testing".to_string(),
            kind: "fragment".to_string(),
            digest: "d1".to_string(),
            etag: "e1".to_string(),
            cwd: "/proj".to_string(),
            tree: "tree-a".to_string(),
            path: "content/fragments/testing.distilled.md".to_string(),
            base_oid: "base-oid".to_string(),
            source_chars,
        }),
        ..Default::default()
    })
}

/// A titler's turn answers the session it is for, with the retitle and attempt it answers.
#[test]
fn a_titlers_answer_is_addressed_to_the_session_it_titles() {
    let mut run = titler();
    let events = run.fact(completed("Fixing the build"), "c1");
    match events.as_slice() {
        [RunEvent::TurnCompletedRecorded(_), RunEvent::TitleAnswered(answered)] => {
            assert_eq!(answered.target, "s-target");
            assert_eq!(answered.project_id, "p-1");
            assert_eq!(answered.retitle, "rt-1");
            assert_eq!(answered.attempt, 2);
            assert_eq!(answered.answer, "Fixing the build");
        }
        other => panic!("not the answer then its address: {other:?}"),
    }
}

/// A distill's plausible answer is addressed to the file it replaces, trimmed, with the
/// base and etag the ask had and the content id of what is written.
#[test]
fn a_distills_answer_is_addressed_to_the_file_it_replaces() {
    let mut run = distiller(100);
    let events = run.fact(completed("  a short form of it, long enough  \n"), "c1");
    match events.as_slice() {
        [RunEvent::TurnCompletedRecorded(_), RunEvent::DistillAnswered(answered)] => {
            assert_eq!(answered.tree, "tree-a");
            assert_eq!(answered.path, "content/fragments/testing.distilled.md");
            assert_eq!(answered.base_oid, "base-oid");
            assert_eq!(answered.etag, "e1");
            assert_eq!(answered.digest, "d1");
            assert_eq!(answered.answer, "a short form of it, long enough");
            assert_eq!(
                answered.content_oid,
                hex_sha256("a short form of it, long enough")
            );
        }
        other => panic!("not the answer then its address: {other:?}"),
    }
}

/// An answer under a fiftieth of the source is addressed to no file: the form that is there
/// survives.
#[test]
fn an_implausibly_short_distillation_is_addressed_to_no_file() {
    let mut run = distiller(10_000);
    let events = run.fact(completed("tiny"), "c1");
    assert!(
        matches!(events.as_slice(), [RunEvent::TurnCompletedRecorded(_)]),
        "{events:?}"
    );
}

/// A run that is neither a titler's nor a distill's addresses its answer to nobody.
#[test]
fn an_ordinary_runs_answer_is_addressed_to_nobody() {
    let mut run = run_with(LaunchSpec::default());
    let events = run.fact(completed("hello"), "c1");
    assert!(matches!(
        events.as_slice(),
        [RunEvent::TurnCompletedRecorded(_)]
    ));
}

/// Only a run's first answer is addressed: a second recorded answer addresses nothing.
#[test]
fn only_the_first_answer_is_addressed() {
    let mut run = titler();
    run.fact(completed("First"), "c1");
    let again = run.fact(completed("Second"), "c2");
    assert!(
        matches!(again.as_slice(), [RunEvent::TurnCompletedRecorded(_)]),
        "{again:?}"
    );
}

/// The SHA-256 of `text`, as lowercase hex.
fn hex_sha256(text: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(text.as_bytes()))
}
