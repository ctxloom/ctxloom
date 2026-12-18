use coded_diagnostic::Diagnostic;

use crate::{CodedNotice, SessionRejection};

/// A refusal is stored as its code and its args: the harp a name was refused
/// for, never its English.
#[test]
fn a_rejection_is_stored_as_its_code_and_args() {
    let notice = CodedNotice::of(&SessionRejection::SessionExists {
        harp: "brisk-copper-moth".to_string(),
    });
    assert_eq!(notice.code, "sessions-session-exists");
    assert_eq!(notice.pairs(), vec![("harp", "brisk-copper-moth")]);
}

/// What is stored reads back as the code and args it was made from.
#[test]
fn a_stored_notice_carries_the_same_code_as_its_diagnostic() {
    let rejection = SessionRejection::HarpInvalid {
        harp: "x".to_string(),
        reason: "short".to_string(),
    };
    let notice = CodedNotice::of(&rejection);
    assert_eq!(notice.code, rejection.code());
    assert_eq!(notice.args.len(), rejection.args().len());
}
