//! The sentences of LIB-DISTIL-001: a fragment has a distilled form that a model made, an edit by hand makes it out of date, and
//! distilling again makes the next form. The model is the stand-in of the model that ctxloom asks for itself (`title`), which answers what
//! the scenario gives it; the command that asks it is the person's own, `fragment distill`.

use serde_json::json;

use super::{sentence, Sentence};
use crate::reasons::{expect, Check};
use crate::stand_in::QUESTION_ID;
use crate::world::World;

const FIRST: &str = "DISTILLED-FORM-ONE";
const SECOND: &str = "DISTILLED-FORM-TWO";
const ANOTHER: &str = "brisk-copper-moth";
const THIRD: &str = "calm-silver-fox";

/// The command that has the model make the form again, which the first time is a form made for the first time.
fn distil(w: &mut World, fragment: &str) -> Check {
    w.cmd(&format!(
        "ctxloom fragment distill house#fragments/{fragment}"
    ))?;
    let ran = w.last()?;
    expect(ran.code == Some(0), || {
        format!("distilling {fragment} failed: {}{}", ran.stdout, ran.stderr)
    })
}

fn start(w: &mut World, name: &str, role: &str) -> Check {
    w.cur = name.to_owned();
    w.start_own_asking(name, role)
}

pub(super) fn add(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a role @Q with the fragment @Q, which has a distilled form"#,
        |w, a| {
            w.d.library = Default::default();
            w.d.library.distilled_form = true;
            w.d.library
                .fragment("house", a.get(2), &super::library::text_of(a.get(2)));
            w.d.library.role(a.get(1), &["house"]);
            // The role that the command asks, as it does without being told which.
            w.d.library.role("distiller", &["house"]);
            w.write_library(a.get(1))?;
            w.write_library("distiller")?;
            w.plan(QUESTION_ID)["answers"] = json!([FIRST, SECOND]);
            w.flush_plan(QUESTION_ID)?;
            distil(w, a.get(2))
        },
    );
    sentence(
        t,
        r#"the agent was given the distilled form of @Q"#,
        |w, a| {
            let given = w.given_to(&w.cur.clone())?;
            let original = super::library::text_of(a.get(1));
            expect(given.contains(FIRST) && !given.contains(&original), || {
                format!("the agent was not given the distilled form alone: {given}")
            })
        },
    );
    sentence(
        t,
        r#"Alice edits @Q by hand, and starts another worker in the role @Q"#,
        |w, a| {
            super::library::edit(w, a.get(1))?;
            start(w, ANOTHER, a.get(2))
        },
    );
    sentence(
        t,
        r#"that agent was given the text of @Q as she left it"#,
        |w, a| {
            let given = w.given_to(&w.cur.clone())?;
            let left = super::library::edited_text_of(a.get(1));
            expect(
                given.contains(&left) && !given.contains(FIRST) && !given.contains(SECOND),
                || format!("the agent was not given the text as she left it, alone: {given}"),
            )
        },
    );
    sentence(
        t,
        r#"her terminal says that a distilled form is out of date"#,
        |w, _| {
            let name = w.cur.clone();
            let screen = w
                .workers
                .get(&name)
                .and_then(|s| s.terminal.as_ref())
                .map(crate::driver::Terminal::screen)
                .unwrap_or_default();
            expect(screen.contains("distilled form is out of date"), || {
                format!("her terminal does not say that a distilled form is out of date: {screen}")
            })
        },
    );
    sentence(
        t,
        r#"Alice distils @Q again, and starts a third worker in the role @Q"#,
        |w, a| {
            distil(w, a.get(1))?;
            start(w, THIRD, a.get(2))
        },
    );
    sentence(
        t,
        r#"that agent was given the new distilled form of @Q"#,
        |w, a| {
            let given = w.given_to(&w.cur.clone())?;
            let original = super::library::edited_text_of(a.get(1));
            expect(
                given.contains(SECOND) && !given.contains(FIRST) && !given.contains(&original),
                || format!("the agent was not given the new distilled form alone: {given}"),
            )
        },
    );
}
