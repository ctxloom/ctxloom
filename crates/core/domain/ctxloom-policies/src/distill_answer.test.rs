//! What a distill's answer intends on the library tree.

use angzarr_embedded::markup::{pack_message, Commands, Policy, PolicyContext};
use angzarr_embedded::v1::{Cover, EventRef, Uuid};
use angzarr_embedded::{Payload as _, Timestamp};
use library_tree::{tree_root, LibraryAggregate};
use runs::{DistillAnswered, RUN_DOMAIN};

use super::{replacement, DistillAnswer};

fn answered() -> DistillAnswered {
    DistillAnswered {
        reference: "fragments/testing".to_string(),
        kind: "fragment".to_string(),
        digest: "d1".to_string(),
        tree: "projects/amber/tree".to_string(),
        path: "content/fragments/testing.distilled.md".to_string(),
        base_oid: "base-oid".to_string(),
        etag: "e1".to_string(),
        answer: "short".to_string(),
        content_oid: "new-oid".to_string(),
        cwd: "/proj".to_string(),
        session: "s".to_string(),
    }
}

fn ctx() -> PolicyContext {
    PolicyContext::new(
        EventRef {
            stream: Some(Cover {
                domain: RUN_DOMAIN.to_string(),
                root: Some(Uuid::from_bytes([3; 16])),
                edition: None,
            }),
            sequence: 0,
        },
        Uuid::from_bytes([1; 16]),
        Timestamp::default(),
    )
}

/// The answer is intended as a replacement of its path on its tree, judged against the base it
/// was asked from, naming the verb of its kind and the id of what is to be written.
#[test]
fn an_answer_is_intended_as_a_replacement_of_its_file_against_its_base() {
    let (to, replace) = replacement(&answered()).unwrap();
    assert_eq!(to, tree_root("projects/amber/tree"));
    assert_eq!(replace.name, "projects/amber/tree");
    assert_eq!(replace.verb, "fragment distill");
    assert_eq!(replace.path, "content/fragments/testing.distilled.md");
    assert_eq!(replace.base_oid, "base-oid");
    assert_eq!(replace.new_oid, "new-oid");
    assert!(replace.evidence.tree_reads);
    assert!(!replace.foreign);
}

/// An answer addressed to no tree, or no path, intends nothing: the form that is there stays.
#[test]
fn an_answer_addressed_to_no_tree_or_path_intends_nothing() {
    let mut no_tree = answered();
    no_tree.tree = String::new();
    assert!(replacement(&no_tree).is_none());
    let mut no_path = answered();
    no_path.path = String::new();
    assert!(replacement(&no_path).is_none());
}

/// The policy sends the replacement for `DistillAnswered` to the tree's stream and nothing for
/// another event of the run.
#[test]
fn the_policy_answers_distill_answered_and_no_other_event() {
    let sent: Option<Commands<LibraryAggregate>> = DistillAnswer
        .on_event(&pack_message(&answered()), &ctx())
        .unwrap();
    let commands = sent.expect("a replacement");
    assert_eq!(commands.orders()[0].0, tree_root("projects/amber/tree"));
    let other = pack_message(&runs::TitleWritten::default());
    let none: Option<Commands<LibraryAggregate>> = DistillAnswer.on_event(&other, &ctx()).unwrap();
    assert!(none.is_none());
}
