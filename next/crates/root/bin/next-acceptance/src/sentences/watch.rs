//! Following a seat: what Alice is shown by `ctxloom seat transcript watch`, which runs on while the scenario goes on.

use std::time::{Duration, Instant};

use crate::reasons::{expect, wrong};
use crate::sentences::{sentence, Sentence};
use crate::world::World;

/// How often the output of a command that runs on is looked at: it has no bell, and a wait for what a command prints is a wait for an
/// effect, never a way to force a race.
const LOOK: Duration = Duration::from_millis(25);

/// What the watch has shown so far, waiting until `ready` says it is enough, or the backstop of the scenarios passes.
fn shown_until(
    w: &World,
    what: &str,
    ready: impl Fn(&str) -> bool,
) -> Result<String, crate::reasons::Failure> {
    let started = w
        .started
        .iter()
        .rev()
        .find(|s| s.line.contains("watch"))
        .ok_or_else(|| wrong("no watch was started"))?;
    let until = Instant::now() + crate::agent_handle::deadline();
    loop {
        let seen = started.seen();
        if ready(&seen) {
            return Ok(seen);
        }
        if Instant::now() >= until {
            return Err(wrong(format!(
                "the watch did not show {what} in time; it showed: {seen:?}"
            )));
        }
        std::thread::sleep(LOOK);
    }
}

fn count(seen: &str, text: &str) -> usize {
    seen.matches(text).count()
}

pub fn add(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"Alice follows it( from another terminal)? with @Q"#,
        |w, a| w.start_cmd(a.get(2)),
    );
    sentence(t, r#"she is shown @Q"#, |w, a| {
        let text = a.get(1).to_owned();
        shown_until(w, &format!("{text:?}"), |seen| seen.contains(&text)).map(drop)
    });
    sentence(
        t,
        r#"she has been shown @Q, @Q and @Q, in that order, each once"#,
        |w, a| {
            let all = [a.get(1), a.get(2), a.get(3)];
            let seen = shown_until(w, "all three", |seen| all.iter().all(|t| seen.contains(t)))?;
            for text in all {
                expect(count(&seen, text) == 1, || {
                    format!("{text:?} was shown {} times: {seen:?}", count(&seen, text))
                })?;
            }
            let at: Vec<usize> = all.iter().filter_map(|t| seen.find(t)).collect();
            expect(at.windows(2).all(|p| p[0] < p[1]), || {
                format!("not in order: {seen:?}")
            })
        },
    );
    sentence(
        t,
        r#"she is shown @Q once, while the run of @Q goes on"#,
        |w, a| {
            let text = a.get(1).to_owned();
            let seen = shown_until(w, &format!("{text:?}"), |seen| seen.contains(&text))?;
            expect(count(&seen, &text) == 1, || {
                format!("{text:?} was shown {} times: {seen:?}", count(&seen, &text))
            })?;
            let runs = w.runs_of(a.get(2));
            expect(runs.last().is_some_and(|r| !r.exited), || {
                format!("the run of {} has ended", a.get(2))
            })
        },
    );
    sentence(t, r#"she is shown @Q once, after @Q"#, |w, a| {
        let (text, before) = (a.get(1).to_owned(), a.get(2).to_owned());
        let seen = shown_until(w, &format!("{text:?}"), |seen| seen.contains(&text))?;
        expect(count(&seen, &text) == 1, || {
            format!("{text:?} was shown {} times: {seen:?}", count(&seen, &text))
        })?;
        expect(
            seen.find(&before)
                .zip(seen.find(&text))
                .is_some_and(|(b, t)| b < t),
            || format!("{text:?} was not shown after {before:?}: {seen:?}"),
        )
    });
}
