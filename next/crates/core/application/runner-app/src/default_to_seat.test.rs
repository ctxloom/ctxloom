use super::*;

/// A finished turn's text above the limit is cut in the seat's copy at a character, and the copy says so.
#[test]
fn a_text_above_the_limit_is_cut_at_a_character_and_says_so() {
    let text = "\u{e9}".repeat(SEAT_TEXT_LIMIT);
    let copy = seat_copy(&text);
    assert!(copy.len() < text.len());
    assert!(copy.starts_with("\u{e9}"));
    assert!(copy.contains("cut here"));
    assert!(copy.contains(&text.len().to_string()));
}

#[test]
fn a_text_within_the_limit_is_kept_whole() {
    let text = "x".repeat(SEAT_TEXT_LIMIT);
    assert_eq!(seat_copy(&text), text);
}

/// A usage limit that lifts at a time is read from the end's detail.
#[test]
fn the_time_a_limit_lifts_is_read_from_the_detail() {
    assert!(limit_until("limit-until:1798761600 the program said").is_some());
    assert!(limit_until("the program exited").is_none());
}
