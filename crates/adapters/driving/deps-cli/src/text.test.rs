//! The text renderings' helpers.

use super::ellipsize;

/// Text within the limit is returned whole.
#[test]
fn text_within_the_limit_is_whole() {
    assert_eq!(ellipsize("short", 5), "short");
    assert_eq!(ellipsize("", 0), "");
}

/// Text over the limit is cut so that it plus the ellipsis fits the limit.
#[test]
fn longer_text_is_cut_to_the_limit_with_an_ellipsis() {
    // The mark is three bytes: the cut leaves room for it.
    assert_eq!(ellipsize("abcdefghij", 6), "abc\u{2026}");
}

/// A cut backs up to a character boundary rather than splitting a multi-byte character.
#[test]
fn a_cut_never_splits_a_character() {
    // Each e-acute is two bytes; byte 3 of "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}" is inside the second one, so the
    // cut backs up to the boundary before it.
    assert_eq!(
        ellipsize("\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}", 6),
        "\u{e9}\u{2026}"
    );
    assert_eq!(
        ellipsize("\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}", 7),
        "\u{e9}\u{e9}\u{2026}"
    );
}

/// A limit narrower than the ellipsis cuts the text without one and does not underflow.
#[test]
fn a_limit_below_the_ellipsis_width_cuts_without_one_and_does_not_underflow() {
    // The mark is three bytes. With a limit under that there is no room for it:
    // the text is cut to the limit on a character boundary, as library-cli's
    // `inert::ellipsize` does.
    let cut = std::panic::catch_unwind(|| {
        (
            ellipsize("abcdefghij", 2),
            ellipsize("abcdefghij", 0),
            ellipsize("\u{e9}\u{e9}\u{e9}", 1),
        )
    });
    assert_eq!(
        cut.ok(),
        Some(("ab".to_string(), String::new(), String::new()))
    );
}
