use super::*;

#[test]
fn off_a_terminal_a_file_is_shown_byte_for_byte_and_to_a_terminal_it_cannot_steer_it() {
    let file = b"one\n\ttwo \x1b[31mred\x1b]0;title\x07 \xff\xfe three\r\n".to_vec();
    assert_eq!(for_output(file.clone(), false), file);
    let shown = String::from_utf8(for_output(file, true)).expect("text");
    assert!(shown.starts_with("one\n\ttwo "), "{shown:?}");
    assert!(
        !shown.contains('\u{1b}') && !shown.contains('\u{7}') && !shown.contains('\r'),
        "{shown:?}"
    );
}
