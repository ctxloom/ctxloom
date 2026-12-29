use std::collections::BTreeMap;

use super::*;

fn fragment(reference: &str, text: &str) -> Fragment {
    Fragment {
        reference: reference.to_owned(),
        text: text.to_owned(),
    }
}

const LOCAL: &str = "ctxloom+local:project#fragments/tone";
const GIT: &str = "ctxloom+git://github.com/ctxloom/ctxloom-default//bundles/testing#fragments/tdd";

#[test]
fn a_short_name_is_the_bundle_and_the_fragment() {
    assert_eq!(short_name(LOCAL), "project#tone");
    assert_eq!(short_name(GIT), "testing#tdd");
    assert_eq!(short_name("plain"), "plain");
}

#[test]
fn a_block_is_the_name_the_text_and_the_end_each_on_a_line() {
    assert_eq!(
        block("testing#tdd", "write\nthe test"),
        "<fragment name=\"testing#tdd\">\nwrite\nthe test\n</fragment>"
    );
}

#[test]
fn the_name_is_escaped_and_an_end_tag_in_the_text_is_and_nothing_else_is() {
    let got = block("a\"b<c>&d", "x </fragment> y <b>&amp;</b>");
    assert_eq!(
        got,
        "<fragment name=\"a&quot;b&lt;c&gt;&amp;d\">\nx &lt;/fragment> y <b>&amp;</b>\n</fragment>"
    );
}

#[test]
fn the_short_name_is_given_where_it_is_unique_and_the_full_reference_where_it_is_not() {
    let other = "ctxloom+git://example.org/o/r//bundles/project#fragments/tone";
    let got = items(
        vec![
            fragment(LOCAL, "a"),
            fragment(other, "b"),
            fragment(GIT, "c"),
        ],
        todays_order,
        &BTreeMap::new(),
    );
    let names: Vec<&str> = got.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, [LOCAL, other, "testing#tdd"]);
}

#[test]
fn the_order_is_the_one_handed_in() {
    fn reversed(mut fragments: Vec<Fragment>) -> Vec<Fragment> {
        fragments.reverse();
        fragments
    }
    let got = items(
        vec![fragment(LOCAL, "a"), fragment(GIT, "c")],
        reversed,
        &BTreeMap::new(),
    );
    assert_eq!(got[0].reference, GIT);
    assert_eq!(got[1].reference, LOCAL);
}

#[test]
fn a_running_agent_keeps_the_name_it_was_given_when_the_short_name_stops_being_unique() {
    let started = items(vec![fragment(LOCAL, "old")], todays_order, &BTreeMap::new());
    assert_eq!(started[0].name, "project#tone");
    let kept: BTreeMap<String, String> = started
        .iter()
        .map(|i| (i.reference.clone(), i.name.clone()))
        .collect();
    // A second fragment of the same short name has come into the library, and the first was corrected.
    let twin = "ctxloom+git://example.org/o/r//bundles/project#fragments/tone";
    let now = items(
        vec![fragment(LOCAL, "corrected"), fragment(twin, "new")],
        todays_order,
        &kept,
    );
    assert_eq!(
        now[0].name, "project#tone",
        "the correction is recognisable by the name it had"
    );
    assert_eq!(
        now[0].block,
        "<fragment name=\"project#tone\">\ncorrected\n</fragment>"
    );
    assert_eq!(
        now[1].name, twin,
        "the newcomer does not take a name that is in use"
    );
}

#[test]
fn a_running_agent_keeps_a_full_reference_it_was_given_when_the_short_name_is_unique_again() {
    // The agent was started when the twin was there, so it was given the full reference; the twin has gone since.
    let kept: BTreeMap<String, String> = [(LOCAL.to_owned(), LOCAL.to_owned())].into();
    let now = items(vec![fragment(LOCAL, "corrected")], todays_order, &kept);
    assert_eq!(
        now[0].name, LOCAL,
        "its block is recognised by the name it had"
    );
}
