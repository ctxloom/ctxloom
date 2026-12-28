//! The sentences of a title: a child is asked something, the model that ctxloom asks for itself (the stand-in `title`) makes the title,
//! a person sets one by hand, a clear begins the next conversation, a usage limit is waited out.

use serde_json::json;

use super::{sentence, Sentence};
use crate::reasons::{expect, Check, Failure};
use crate::stand_in::QUESTION_ID;
use crate::world::World;

/// The title that the seat list shows for `seat`, waited for until `ok` says it is the one: the daemon records a title a moment
/// after the model has answered, and there is nothing of it to be told but the list. `[inferred]` This is a bounded look at the list,
/// every fifty milliseconds, for the time of the harness's deadline.
pub fn title_when(
    w: &mut World,
    seat: &str,
    ok: impl Fn(&Option<String>) -> bool,
) -> Result<Option<String>, Failure> {
    let until = std::time::Instant::now() + crate::agent_handle::deadline();
    loop {
        let title = w.seat_row(seat)?.title;
        if ok(&title) || std::time::Instant::now() >= until {
            return Ok(title);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn answers(w: &mut World, answers: &[&str]) -> Check {
    w.plan(QUESTION_ID)["answers"] = json!(answers);
    w.flush_plan(QUESTION_ID)
}

pub(super) fn add(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a child @Q that was first asked to @Q, and whose title @Q was made from that"#,
        |w, a| {
            let (seat, task, title) = (a.get(1).to_owned(), a.get(2).to_owned(), a.get(3));
            answers(w, &[title])?;
            w.cur.clone_from(&seat);
            w.launch_child(&seat, None, "developer", &task)?;
            w.wait_event(QUESTION_ID, "question", 1)?;
            let shown = title_when(w, &seat, |t| t.as_deref() == Some(title))?;
            expect(shown.as_deref() == Some(title), || {
                format!("{seat} has the title {shown:?}, not {title:?}")
            })
        },
    );
    sentence(
        t,
        r#"a child @Q that was first asked to @Q, and whose title Alice has then set by hand to @Q"#,
        |w, a| {
            let (seat, task, hand) = (a.get(1).to_owned(), a.get(2).to_owned(), a.get(3));
            answers(w, &["Checking tests"])?;
            w.cur.clone_from(&seat);
            w.launch_child(&seat, None, "developer", &task)?;
            w.wait_event(QUESTION_ID, "question", 1)?;
            title_when(w, &seat, |t| t.as_deref() == Some("Checking tests"))?;
            w.cmd(&format!("ctxloom seat retitle {seat} \"{hand}\""))
        },
    );
    sentence(t, r#"@Q is sent the wake @Q"#, |w, a| {
        let (seat, text) = (a.get(1).to_owned(), a.get(2).to_owned());
        w.cur.clone_from(&seat);
        w.cmd(&format!("ctxloom seat send {seat} wake \"{text}\""))?;
        w.wait_event(&seat, "turn-ended", 2).map(|_| ())
    });
    sentence(t, r#"@Q is cleared, and is then asked to @Q"#, |w, a| {
        let (seat, text) = (a.get(1).to_owned(), a.get(2).to_owned());
        w.cmd(&format!("ctxloom seat clear {seat}"))?;
        // The next conversation is an agent of its own: waited for until it is ready, and then asked.
        w.wait_event(&seat, "ready", 2)?;
        w.cmd(&format!("ctxloom seat send {seat} wake \"{text}\""))?;
        w.wait_event(QUESTION_ID, "question", 2).map(|_| ())
    });
    sentence(t, r#"a child @Q is due to be given a title"#, |w, a| {
        let seat = a.get(1).to_owned();
        w.cur.clone_from(&seat);
        w.launch_child(&seat, None, "developer", "check the tests")?;
        w.wait_event(QUESTION_ID, "question", 1).map(|_| ())
    });
    sentence(
        t,
        r#"the seat list shows @Q without a title of its own making"#,
        |w, a| {
            let row = w.seat_row(a.get(1))?;
            expect(
                row.title.as_deref().is_none_or(|t| !t.starts_with("re: ")),
                || {
                    format!(
                        "{} has the title {:?} that the model made",
                        a.get(1),
                        row.title
                    )
                },
            )
        },
    );
    sentence(
        t,
        r#"the seat list shows @Q with the title that the model made"#,
        |w, a| {
            // The second call of the stand-in is the one that its usage limit let through.
            w.wait_event(QUESTION_ID, "question", 2)?;
            let seat = a.get(1).to_owned();
            let title = title_when(w, &seat, |t| {
                t.as_deref().is_some_and(|t| t.starts_with("re: "))
            })?;
            expect(
                title.as_deref().is_some_and(|t| t.starts_with("re: ")),
                || format!("{seat} has the title {title:?}, which the model did not make"),
            )
        },
    );
    sentence(
        t,
        r#"the model of a title was given no tool, no server, no hook, no session and no login file, and the request on its input"#,
        |w, _| {
            let events = w.agent(QUESTION_ID).events_of("question");
            expect(!events.is_empty(), || {
                "the model was never asked".to_owned()
            })?;
            for e in events {
                expect(e["gave"].as_array().is_some_and(Vec::is_empty), || {
                    format!("a question was given {}", e["gave"])
                })?;
                expect(e["login"] == true, || "a question had no login".to_owned())?;
                expect(e["request"].as_str().is_some_and(|r| !r.is_empty()), || {
                    "a question had no request on its input".to_owned()
                })?;
            }
            Ok(())
        },
    );
}
