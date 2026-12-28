//! Following a worker: what Alice is shown by `ctxloom worker transcript watch`, which runs on while the scenario goes on.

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
    // A watch that follows across a daemon that is started again waits for the daemon, the supervisor and its own tries: a backstop of
    // three times the usual one, which ends as soon as what is waited for is shown.
    let until = Instant::now() + crate::agent_handle::deadline() * 3;
    loop {
        let seen = started.seen();
        if ready(&seen) {
            return Ok(seen);
        }
        if Instant::now() >= until {
            let ended = started.peek().map_or_else(
                || "the watch runs on".to_owned(),
                |ran| {
                    format!(
                        "the watch ended with {:?} {:?}: {}",
                        ran.code, ran.signal, ran.stderr
                    )
                },
            );
            return Err(wrong(format!(
                "the watch did not show {what} in time; it showed: {seen:?}; {ended}"
            )));
        }
        std::thread::sleep(LOOK);
    }
}

fn count(seen: &str, text: &str) -> usize {
    seen.matches(text).count()
}

pub fn add(t: &mut Vec<Sentence>) {
    follows(t);
    printed(t);
    killed(t);
}

fn follows(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"Alice follows it( from another terminal)? with @Q"#,
        |w, a| {
            // The watch is in place, waiting at the daemon, before the scenario goes on: what happens next is then shown to it.
            let worker = a
                .get(2)
                .split_whitespace()
                .last()
                .unwrap_or_default()
                .to_owned();
            let moment = format!("runner-{worker}-watching");
            w.d.moments
                .hold(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            w.start_cmd(a.get(2))?;
            w.d.moments
                .wait_held(&moment, 1)
                .map_err(|e| wrong(e.to_string()))?;
            w.d.moments
                .release(&moment)
                .map(drop)
                .map_err(|e| wrong(e.to_string()))
        },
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

/// What `transcript show` printed.
fn printed(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the output holds @Q and then @Q, each once"#,
        |w, a| {
            let said = w.said()?.said();
            let (first, second) = (a.get(1), a.get(2));
            expect(
                count(&said, first) == 1 && count(&said, second) == 1,
                || format!("not each once: {said:?}"),
            )?;
            expect(
                said.find(first)
                    .zip(said.find(second))
                    .is_some_and(|(f, s)| f < s),
                || format!("not in that order: {said:?}"),
            )
        },
    );
    sentence(
        t,
        r#"the output holds @Q once(, in a turn shown as cut off)?"#,
        |w, a| {
            let said = w.said()?.said();
            expect(count(&said, a.get(1)) == 1, || {
                format!(
                    "{:?} is in the output {} times: {said:?}",
                    a.get(1),
                    count(&said, a.get(1))
                )
            })?;
            if a.get(2).is_empty() {
                return Ok(());
            }
            let turn = said
                .lines()
                .rev()
                .find(|line| line.starts_with("turn "))
                .map(str::to_owned);
            let at = said.find(a.get(1)).unwrap_or(0);
            let head = said[..at].lines().rev().find(|l| l.starts_with("turn "));
            expect(head.is_some_and(|h| h.contains("(cut)")), || {
                format!("the turn that holds it is not shown as cut off ({head:?}, last {turn:?}): {said:?}")
            })
        },
    );
}

/// A runner killed once what its agent wrote is in its record: the record's file holds the text, which is how this is seen.
fn killed(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the runner of @Q is killed outright just after it recorded @Q"#,
        |w, a| {
            let (worker, text) = (a.get(1).to_owned(), a.get(2).to_owned());
            let runs = w.d.data.join("workers").join(&worker).join("runs");
            // A watch that follows across a daemon that is started again waits for the daemon, the supervisor and its own tries: a backstop of
            // three times the usual one, which ends as soon as what is waited for is shown.
            let until = Instant::now() + crate::agent_handle::deadline() * 3;
            loop {
                let recorded = std::fs::read_dir(&runs)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().contains(".db"))
                    .any(|e| {
                        std::fs::read(e.path()).is_ok_and(|bytes| {
                            bytes.windows(text.len()).any(|w| w == text.as_bytes())
                        })
                    });
                if recorded {
                    break;
                }
                if Instant::now() >= until {
                    return Err(wrong(format!(
                        "the run of {worker} never recorded {text:?}"
                    )));
                }
                std::thread::sleep(LOOK);
            }
            let pids = w.require_runner(&worker)?;
            w.cur = worker;
            World::signal(&pids, libc::SIGKILL);
            Ok(())
        },
    );
}
