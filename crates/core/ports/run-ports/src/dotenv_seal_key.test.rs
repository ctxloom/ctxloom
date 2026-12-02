use super::{seal_key_names_in, DotenvSealKeyIgnored};
use coded_diagnostic::Diagnostic;

#[test]
fn a_plain_line_names_its_variable() {
    assert_eq!(
        seal_key_names_in("CTXLOOM_SEAL_KEY=abc\n"),
        ["CTXLOOM_SEAL_KEY"]
    );
}

#[test]
fn both_names_and_the_export_and_quoted_forms_are_found_once_each() {
    let text = "OTHER=1\nexport CTXLOOM_SEAL_KEY_PREVIOUS=\"d, e\"\n  CTXLOOM_SEAL_KEY = x\nexport CTXLOOM_SEAL_KEY=y\n";
    assert_eq!(
        seal_key_names_in(text),
        ["CTXLOOM_SEAL_KEY", "CTXLOOM_SEAL_KEY_PREVIOUS"]
    );
}

#[test]
fn a_comment_a_bare_name_a_longer_name_and_a_value_name_are_not_found() {
    let text =
        "#CTXLOOM_SEAL_KEY=a\nCTXLOOM_SEAL_KEY\nCTXLOOM_SEAL_KEY_OTHER=b\nX=CTXLOOM_SEAL_KEY=c\n";
    assert!(seal_key_names_in(text).is_empty());
}

#[test]
fn a_line_with_a_malformed_value_still_names_its_variable() {
    assert_eq!(
        seal_key_names_in("CTXLOOM_SEAL_KEY=\"unterminated\n"),
        ["CTXLOOM_SEAL_KEY"]
    );
}

#[test]
fn the_notice_has_a_stable_code_and_carries_the_name_alone() {
    let notice = DotenvSealKeyIgnored {
        variable: "CTXLOOM_SEAL_KEY".to_string(),
    };
    assert_eq!(notice.code(), "run-ports-dotenv-seal-key-ignored");
    assert_eq!(notice.args().len(), 1);
}
