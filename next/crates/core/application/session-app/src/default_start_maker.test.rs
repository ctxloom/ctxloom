use super::*;
use words_v2::domain::Piece;

fn piece(id: &str) -> Piece {
    Piece {
        name: id.into(),
        id: id.into(),
        text: format!("text of {id}"),
        files: Vec::new(),
    }
}

#[test]
fn the_guidance_that_the_run_lacks_is_what_is_present_and_not_held() {
    let posted = lacking(
        &["a".to_owned(), "c".to_owned()],
        vec![piece("a"), piece("b")],
    );
    assert_eq!(posted.items.len(), 1);
    assert_eq!(posted.items[0].id, "b");
    assert!(posted.items[0].guidance);
    assert_eq!(posted.items[0].text, "text of b");
}

#[test]
fn a_run_that_lacks_nothing_is_told_that_its_guidance_is_complete_by_a_post_with_no_item() {
    let posted = lacking(&["a".to_owned()], vec![piece("a")]);
    assert!(posted.items.is_empty());
}

#[test]
fn a_role_that_cannot_be_read_now_leaves_the_run_with_what_it_holds() {
    let posted = lacking(&["a".to_owned()], Vec::new());
    assert!(posted.items.is_empty());
}
