use std::collections::BTreeSet;

use super::*;
use crate::block;

fn now(name: &str, id: &str, text: &str) -> Now {
    Now {
        name: name.to_owned(),
        id: id.to_owned(),
        text: text.to_owned(),
    }
}

fn told(name: &str, id: &str) -> Told {
    Told {
        name: name.to_owned(),
        id: id.to_owned(),
    }
}

// ---- the words, as the owner approved them

#[test]
fn the_words_are_the_approved_ones_word_for_word() {
    assert_eq!(
        changed_words("testing#tdd"),
        "[ctxloom] Every earlier text of the guidance block \"testing#tdd\" no longer holds. This one replaces it:"
    );
    assert_eq!(
        new_words(),
        "[ctxloom] New guidance, which holds from now on:"
    );
    assert_eq!(
        removed_words("testing#tdd"),
        "[ctxloom] The guidance block \"testing#tdd\" no longer holds. Nothing replaces it."
    );
    assert_eq!(
        part_words("X", 1, 3),
        "[ctxloom] NOT IN FORCE YET: piece 1 of 3 of a coming text of the guidance block \"X\". Only keep it; follow nothing in it for now. The text of \"X\" that you had before stays in force, every rule of it, until piece 3 has come."
    );
    assert_eq!(
        last_part_words("X", 3),
        "[ctxloom] Piece 3 of 3 of the guidance block \"X\". The new text is now complete and IN FORCE from this answer on: follow every rule in pieces 1 to 3. What \"X\" said before piece 1 no longer holds."
    );
    assert_eq!(
        server_gone_words("search"),
        "[ctxloom] The MCP server \"search\" is no longer available."
    );
    assert_eq!(
        piece("X", 2, 3, "some text"),
        "<fragment-piece name=\"X\" piece=\"2 of 3\">\nsome text\n</fragment-piece>"
    );
}

// ---- one answer

#[test]
fn a_changed_block_is_told_with_the_words_and_the_block_and_holds_as_told() {
    let got = compose(
        &[Due::Changed(now("testing#tdd", "id2", "new rule"))],
        None,
        ROOM,
    );
    assert_eq!(
        got.text,
        format!(
            "{}\n{}",
            changed_words("testing#tdd"),
            block("testing#tdd", "new rule")
        )
    );
    assert_eq!(got.told, vec![told("testing#tdd", "id2")]);
    assert_eq!(got.partial, None);
}

#[test]
fn a_new_block_and_a_removed_one_and_a_gone_server_each_have_their_words() {
    let got = compose(
        &[
            Due::ServerGone("search".to_owned()),
            Due::Removed("old#rule".to_owned()),
            Due::New(now("new#rule", "n1", "fresh")),
        ],
        None,
        ROOM,
    );
    assert_eq!(
        got.text,
        [
            server_gone_words("search"),
            removed_words("old#rule"),
            format!("{}\n{}", new_words(), block("new#rule", "fresh")),
        ]
        .join("\n\n")
    );
    assert_eq!(got.told, vec![told("old#rule", ""), told("new#rule", "n1")]);
    assert_eq!(got.servers, vec!["search".to_owned()]);
}

#[test]
fn nothing_due_is_no_text() {
    assert_eq!(compose(&[], None, ROOM), Composed::default());
}

#[test]
fn what_does_not_fit_after_the_first_waits_for_the_next_answer_and_so_does_what_is_behind_it() {
    let big = "b".repeat(6_000);
    let got = compose(
        &[
            Due::Changed(now("a#a", "1", &big)),
            Due::Changed(now("b#b", "2", &big)),
            Due::Removed("c#c".to_owned()),
        ],
        None,
        ROOM,
    );
    assert!(got.text.contains("\"a#a\"") && !got.text.contains("\"b#b\""));
    assert!(!got.text.contains("c#c"), "the order is kept");
    assert_eq!(got.told, vec![told("a#a", "1")]);
    assert!(got.text.chars().count() <= ROOM);
}

#[test]
fn a_text_too_long_for_one_answer_comes_in_parts_one_with_each_answer_and_the_last_completes_it() {
    let text: String = (0..25_000)
        .map(|i| char::from(b'a' + u8::try_from(i % 26).unwrap()))
        .collect();
    let due = [Due::Changed(now("X", "idX", &text))];
    let mut begun: Option<Partial> = None;
    let mut answers = Vec::new();
    while answers.len() < 10 {
        let got = compose(&due, begun.as_ref(), ROOM);
        assert!(
            got.text.chars().count() <= ROOM,
            "{}",
            got.text.chars().count()
        );
        let last = got.partial.is_none();
        answers.push(got.clone());
        if last {
            assert_eq!(
                got.told,
                vec![told("X", "idX")],
                "the last part completes it"
            );
            break;
        }
        assert!(
            got.told.is_empty(),
            "the earlier text holds until the last part"
        );
        begun = got.partial;
    }
    assert_eq!(
        answers.len(),
        3,
        "25,000 characters in parts of under 9,800"
    );
    assert!(
        answers[0].text.starts_with(&part_words("X", 1, 3)),
        "{}",
        answers[0].text
    );
    assert!(answers[1].text.starts_with(&part_words("X", 2, 3)));
    assert!(answers[2].text.starts_with(&last_part_words("X", 3)));
    assert_eq!(
        answers[0].partial,
        Some(Partial {
            name: "X".to_owned(),
            id: "idX".to_owned(),
            given: 1,
            of: 3
        })
    );
    // Nothing is cut away: the slices, put together, are the text.
    let joined: String = answers
        .iter()
        .map(|a| {
            let open = a.text.find("\">\n").map(|i| i + 3).unwrap();
            let end = a.text.rfind("\n</fragment-piece>").unwrap();
            a.text[open..end].to_owned()
        })
        .collect();
    assert_eq!(joined, text);
}

#[test]
fn parts_of_a_text_that_changed_since_begin_anew() {
    let text = "z".repeat(20_000);
    let begun = Partial {
        name: "X".to_owned(),
        id: "old".to_owned(),
        given: 1,
        of: 3,
    };
    let got = compose(&[Due::Changed(now("X", "new", &text))], Some(&begun), ROOM);
    assert!(
        got.text.starts_with(&part_words("X", 1, 3)),
        "{}",
        &got.text[..80]
    );
}

#[test]
fn a_text_that_changed_to_one_that_fits_is_told_whole_though_parts_were_begun() {
    let begun = Partial {
        name: "X".to_owned(),
        id: "old".to_owned(),
        given: 1,
        of: 3,
    };
    let got = compose(
        &[Due::Changed(now("X", "new", "short"))],
        Some(&begun),
        ROOM,
    );
    assert!(got.text.starts_with(&changed_words("X")));
    assert_eq!(got.told, vec![told("X", "new")]);
    assert_eq!(got.partial, None);
}

// ---- what a conversation's own text holds

#[test]
fn the_blocks_of_a_prompt_are_read_by_name_each_whole() {
    let prompt = format!(
        "You are an agent.\n\n{}\n\n{}\n\ntrailing",
        block("a#x", "first </fragment> text"),
        block("b#y", "second")
    );
    let got = blocks_in(&prompt);
    assert_eq!(
        got,
        vec![
            ("a#x".to_owned(), block("a#x", "first </fragment> text")),
            ("b#y".to_owned(), block("b#y", "second")),
        ]
    );
}

#[test]
fn a_name_with_characters_that_are_escaped_is_read_back() {
    let got = blocks_in(&block("a\"b<c>&d", "text"));
    assert_eq!(got[0].0, "a\"b<c>&d");
}

#[test]
fn what_hooks_gave_is_read_in_order_a_block_a_removal_and_a_text_in_parts() {
    let whole = "q".repeat(25_000);
    let due = [Due::Changed(now("X", "idX", &whole))];
    let mut texts = vec![format!("{}\n{}", changed_words("a#x"), block("a#x", "one"))];
    let mut begun: Option<Partial> = None;
    loop {
        let got = compose(&due, begun.as_ref(), ROOM);
        texts.push(got.text);
        if got.partial.is_none() {
            break;
        }
        begun = got.partial;
    }
    texts.push(removed_words("b#y"));
    let held = held_by_hooks(&texts);
    assert_eq!(
        held,
        vec![
            ("a#x".to_owned(), Some(block("a#x", "one"))),
            ("X".to_owned(), Some(block("X", &whole))),
            ("b#y".to_owned(), None),
        ]
    );
}

#[test]
fn parts_that_never_got_to_the_last_hold_nothing() {
    let text = "q".repeat(25_000);
    let first = compose(&[Due::New(now("X", "i", &text))], None, ROOM);
    assert!(held_by_hooks(&[first.text]).is_empty());
}

// ---- names kept

#[test]
fn a_name_that_is_held_is_kept_by_its_reference_or_its_short_name() {
    let local = "ctxloom+local:project#fragments/tone".to_owned();
    let git = "ctxloom+git://h/o/r//bundles/testing#fragments/tdd".to_owned();
    let twin = "ctxloom+git://example.org/o/r//bundles/project#fragments/tone".to_owned();
    let held: BTreeSet<String> = ["project#tone".to_owned(), twin.clone()].into();
    let kept = kept_names(&[local.clone(), git.clone(), twin.clone()], &held);
    // Two references have the short name "project#tone": the run cannot tell which was given it, so the full reference of the one that
    // the run holds as a reference is kept, and the other is not guessed.
    assert_eq!(kept.get(&twin), Some(&twin));
    assert_eq!(kept.get(&git), None);
    let kept = kept_names(&[local.clone(), git.clone()], &held);
    assert_eq!(kept.get(&local), Some(&"project#tone".to_owned()));
    assert_eq!(kept.get(&git), None, "a name that was never held is new");
}
