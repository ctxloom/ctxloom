use super::{block, line};

#[test]
fn a_sign_that_turns_or_hides_text_is_written_out_where_a_person_reads_it() {
    for sign in ['\u{202e}', '\u{200b}', '\u{2066}', '\u{feff}', '\u{2028}'] {
        let said = line(&format!("a{sign}b"));
        assert!(
            !said.contains(sign) && said.contains(&format!("\\u{{{:x}}}", sign as u32)),
            "{said:?}"
        );
        assert!(!block(&format!("a{sign}b")).contains(sign));
    }
}

#[test]
fn a_control_character_is_still_a_space_and_a_block_keeps_its_lines() {
    assert_eq!(line("a\u{1b}[31mb\nc"), "a [31mb c");
    assert_eq!(block("a\nb\tc\u{7}"), "a\nb\tc ");
}

#[test]
fn plain_text_in_any_language_is_left_alone() {
    let text = "na\u{ef}ve \u{65e5}\u{672c}\u{8a9e} \u{2014} ok";
    assert_eq!(line(text), text);
}
