//! A project's label: its name, and the end of its root's path beside it.

use super::project_label;

const HOME: &str = "/home/babbitt";

/// The home is shown as `~`, and the name leads.
#[test]
fn test_label_shortens_the_home_to_a_tilde() {
    assert_eq!(
        project_label(
            "crushing-unhappy-switch",
            "/home/babbitt/workspace/ctxloom/ctxloom/main",
            HOME,
            None
        ),
        "crushing-unhappy-switch  ~/workspace/ctxloom/ctxloom/main"
    );
}

/// A root outside the home is shown whole.
#[test]
fn test_label_leaves_a_root_outside_the_home_whole() {
    assert_eq!(
        project_label("smoke", "/tmp/ctxloom-smoke", HOME, None),
        "smoke  /tmp/ctxloom-smoke"
    );
}

/// A sibling whose name merely starts with the home's is not under it.
#[test]
fn test_label_does_not_take_a_sibling_of_the_home_for_under_it() {
    assert_eq!(
        project_label("p", "/home/babbitt2/x", HOME, None),
        "p  /home/babbitt2/x"
    );
}

/// The home itself is `~`.
#[test]
fn test_label_shows_the_home_itself_as_a_tilde() {
    assert_eq!(project_label("p", HOME, HOME, None), "p  ~");
}

/// An unknown home shortens nothing.
#[test]
fn test_label_with_no_home_shows_the_root_as_given() {
    assert_eq!(
        project_label("p", "/home/babbitt/x", "", None),
        "p  /home/babbitt/x"
    );
}

/// With no root recorded the label is the name alone.
#[test]
fn test_label_without_a_root_is_the_name_alone() {
    assert_eq!(project_label("p", "", HOME, Some(40)), "p");
}

/// A label that fits is whole.
#[test]
fn test_label_that_fits_is_whole() {
    let whole = "p  ~/a/b";
    assert_eq!(
        project_label("p", "/home/babbitt/a/b", HOME, Some(whole.chars().count())),
        whole
    );
}

/// Short of room the path is trimmed from the LEFT, so the end of it shows
/// and the label is exactly as wide as the room.
#[test]
fn test_label_trims_the_path_from_the_left_so_its_end_shows() {
    let label = project_label(
        "crushing-unhappy-switch",
        "/home/babbitt/workspace/ctxloom/ctxloom/main",
        HOME,
        Some(40),
    );
    assert_eq!(label.chars().count(), 40, "{label}");
    assert!(
        label.starts_with("crushing-unhappy-switch  \u{2026}"),
        "{label}"
    );
    assert!(label.ends_with("/ctxloom/main"), "{label}");
}

/// The name is never trimmed: with no room for any path it stands alone.
#[test]
fn test_label_never_trims_the_name_and_drops_the_path_when_no_room_is_left() {
    assert_eq!(
        project_label(
            "crushing-unhappy-switch",
            "/home/babbitt/x/main",
            HOME,
            Some(24)
        ),
        "crushing-unhappy-switch"
    );
}
