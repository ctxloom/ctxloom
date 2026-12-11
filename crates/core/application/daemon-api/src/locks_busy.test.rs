use super::*;

/// The marker a status read leaves when it did not wait for a lock: this
/// crate's code, the locks it found busy as its one arg, and its en-US text.
#[test]
fn the_notice_is_the_code_the_locks_and_its_text() {
    let busy = LocksBusy {
        locks: "board, index".to_string(),
    };
    let notice = busy.notice();
    assert_eq!(notice.code, "daemon-api-locks-busy");
    assert_eq!(
        notice.args,
        [v1::NeedArg {
            name: "locks".to_string(),
            value: "board, index".to_string(),
        }]
    );
    assert!(notice.text.contains("board, index"), "{}", notice.text);
}
