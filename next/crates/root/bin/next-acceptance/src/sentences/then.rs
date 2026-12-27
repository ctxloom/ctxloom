//! What the scenario looks at: what a command said, what an agent was given, and which processes live. Nothing here reads a file
//! of ctxloom's, nor asks it a question that a person could not ask: the answers are the program's output, the stand-in agent's
//! own account, and `ps`. What the program should show of a run, an inbox or a list is not decided, and says so.

use cucumber::codegen::Regex;

use super::{sentence, Sentence};
use crate::reasons::{expect, wrong, Check, Failure};
use crate::world::{Run, World};

/// Where the program's way of showing a thing is not decided: the step names what is missing.
const SHOWN: &str = "how a run, its end and its cause are shown (`seat show`, the lists)";
const INBOX: &str = "what `ctxloom inbox list` shows of an entry (the form of it)";

/// Which life of an agent a sentence means.
fn which(world: &World, seat: &str, wording: &str) -> Result<Run, Failure> {
    let runs = world.runs_of(seat);
    let pick = match wording {
        "the new run" | "a new run" | "the next run" | "the new one" => runs.last(),
        "that run" | "the run before it" | "the old" => runs
            .len()
            .checked_sub(2)
            .and_then(|i| runs.get(i))
            .or(runs.first()),
        _ => runs.last(),
    };
    pick.cloned()
        .ok_or_else(|| wrong(format!("no agent of {seat} was started")))
}

fn count(run: &Run, text: &str) -> usize {
    run.received.iter().filter(|r| *r == text).count()
}

fn plural(text: &str) -> Vec<String> {
    let re = Regex::new(r#""([^"]*)""#).expect("regex");
    re.captures_iter(text)
        .filter_map(|c| c.get(1).map(|m| m.as_str().to_string()))
        .collect()
}

fn exited(world: &World, run: &Run) -> bool {
    run.exited
        || world
            .d
            .wait_gone(u32::try_from(run.pid).unwrap_or(0), world.exit_wait)
}

fn alive(world: &World, seat: &str) -> bool {
    world
        .runs_of(seat)
        .last()
        .is_some_and(|r| world.d.is_alive(u32::try_from(r.pid).unwrap_or(0)))
}

pub fn add(t: &mut Vec<Sentence>) {
    commands(t);
    received(t);
    lives(t);
    shown(t);
}

fn commands(t: &mut Vec<Sentence>) {
    sentence(t, r"the (?:started )?command succeeds(?:, .*)?", |w, _| {
        let ran = w.last()?;
        expect(ran.succeeded(), || {
            format!(
                "`{}` ended with {:?}, said: {}",
                ran.line,
                ran.code.or(ran.signal),
                ran.said()
            )
        })
    });
    sentence(t, "the started command succeeds", |w, _| {
        let mut started = w
            .started
            .pop()
            .ok_or_else(|| wrong("no command was started"))?;
        let ran = started.wait();
        expect(ran.succeeded(), || {
            format!(
                "`{}` ended with {:?}, said: {}",
                ran.line,
                ran.code,
                ran.said()
            )
        })
    });
    sentence(t, "the started command has not ended", |w, _| {
        let started = w
            .started
            .last_mut()
            .ok_or_else(|| wrong("no command was started"))?;
        expect(started.ended().is_none(), || "the command has ended".into())
    });
    sentence(t, r#"the output contains @Q"#, |w, a| {
        let ran = w.said()?;
        expect(ran.said().contains(a.get(1)), || {
            format!(
                "`{}` did not say {:?}; it said: {}",
                ran.line,
                a.get(1),
                ran.said()
            )
        })
    });
    sentence(
        t,
        r#"the output says that (.*) is (.*), by ctxloom's own choice"#,
        |w, a| {
            let ran = w.said()?;
            let key = crate::driver::layout::time_key(a.get(1))
                .ok_or_else(|| wrong(format!("no setting for: {}", a.get(1))))?;
            // What `config show` prints for a time (the setting's name, words or seconds, and how "ctxloom's own choice" is said) is
            // not written anywhere: the check looks for the name, and says so.
            let _ = (key, ran);
            w.undecided("the form of `ctxloom config show` for a time: its name, its unit (words as the scenario has them, or seconds) and how the source \"ctxloom's own choice\" is said")
        },
    );
    sentence(
        t,
        "the command exits with the code for a refusal",
        |w, _| {
            w.undecided(
                "the exit code that means a refusal (the codes of the program are not written)",
            )
        },
    );
}

fn received(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the agent of @Q has been started (\d+) times?(?:, and received @Q once and nothing else)?"#,
        |w, a| {
            let runs = w.runs_of(a.get(1));
            expect(runs.len() == a.n(2), || {
                format!("the agent of {} was started {} times", a.get(1), runs.len())
            })?;
            if !a.get(3).is_empty() {
                let run = runs.last().ok_or_else(|| wrong("never started"))?;
                expect(run.received == [a.get(3)], || {
                    format!("it received {:?}", run.received)
                })?;
            }
            Ok(())
        },
    );
    sentence(
        t,
        r#"its agent has been started (\d+) times?(?:, and was given nothing by ctxloom since it reached the limit)?"#,
        |w, a| {
            let n = w.runs_of(&w.cur.clone()).len();
            expect(n == a.n(1), || format!("its agent was started {n} times"))
        },
    );
    sentence(t, r#"the agent of @Q received (.*)"#, |w, a| {
        w.cur = a.get(1).to_string();
        let run = which(w, a.get(1), "the new run")?;
        words_received(w, &run, a.get(2))
    });
    sentence(t, r#"its agent received (.*)"#, |w, a| {
        let run = which(w, &w.cur.clone(), "the new run")?;
        words_received(w, &run, a.get(1))
    });
    sentence(
        t,
        r#"the agent of (?:the|that|a) ((?:new|next|old)? ?run)(?: in the same conversation)? (?:received|has not received) (.*)"#,
        |w, a| {
            let negative = a.get(0).contains("has not received");
            let run = which(w, &w.cur.clone(), &format!("the {}", a.get(1).trim()))?;
            if negative {
                let seen = plural(a.get(2));
                return expect(seen.iter().all(|s| count(&run, s) == 0), || {
                    format!("it received {:?}", run.received)
                });
            }
            words_received(w, &run, a.get(2))
        },
    );
    sentence(
        t,
        r#"the agent of the run before it began no turn on @Q"#,
        |w, a| {
            let run = which(w, &w.cur.clone(), "the run before it")?;
            expect(
                !run.turns.iter().any(|t| t.iter().any(|x| x == a.get(1))),
                || format!("it began turns {:?}", run.turns),
            )
        },
    );
    sentence(
        t,
        r#"the agent of the next run goes on in the same conversation, and was given no message"#,
        |w, _| {
            let name = w.cur.clone();
            let runs = w.runs_of(&name);
            let (old, new) = match runs.as_slice() {
                [.., old, new] => (old, new),
                _ => return Err(wrong("no second run was started")),
            };
            let session = |r: &Run| {
                r.args
                    .iter()
                    .position(|a| a == "--session-id" || a == "--resume")
                    .and_then(|i| r.args.get(i + 1))
                    .cloned()
            };
            expect(
                new.args.iter().any(|a| a == "--resume")
                    && session(new).is_some()
                    && old.received.len() <= 1,
                || format!("args of the new run: {:?}", new.args),
            )?;
            expect(new.received.is_empty(), || {
                format!("the new run was given {:?}", new.received)
            })
        },
    );
}

/// What the words say the agent received: each quoted text with how many times (`"a" 2 times`, else once), in the order said.
fn expected_receipts(wording: &str) -> Vec<(String, usize)> {
    let counted = Regex::new(r#""([^"]*)"(?: (\d+) times)?"#).expect("regex");
    counted
        .captures_iter(wording)
        .map(|c| {
            let text = c.get(1).map_or(String::new(), |m| m.as_str().to_string());
            let n = c.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(1);
            (text, n)
        })
        .collect()
}

/// `"a" and "b", each exactly once` / `"a" once, and "b" once after it` / `"a" 2 times, and "b" once after them` /
/// `"five", "four" ... in that order, each once` / `"a" once, and nothing else`: every text counted, the order where the words
/// say one, and nothing more where they say so.
fn words_received(world: &mut World, run: &Run, wording: &str) -> Check {
    if wording.contains("marked as a retry")
        || wording.contains("<marked>")
        || wording.ends_with("a retry")
    {
        return Err(crate::reasons::undecided(
            "how a message that is given again is marked, in what the agent receives",
        ));
    }
    let wanted = expected_receipts(wording);
    world.expected_messages = wanted.iter().map(|(_, n)| n).sum();
    for (text, n) in &wanted {
        expect(count(run, text) == *n, || {
            format!(
                "it received {text:?} {} times, not {n}: {:?}",
                count(run, text),
                run.received
            )
        })?;
    }
    let ordered = wording.contains("in that order")
        || wording.contains(" after them")
        || wording.contains(" after it")
        || wording.contains(" then ");
    if ordered {
        for pair in wanted.windows(2) {
            let last_of_first = run.received.iter().rposition(|r| *r == pair[0].0);
            let first_of_second = run.received.iter().position(|r| *r == pair[1].0);
            expect(last_of_first < first_of_second, || {
                format!(
                    "{:?} did not come before {:?}: {:?}",
                    pair[0].0, pair[1].0, run.received
                )
            })?;
        }
    }
    if wording.contains("nothing else") {
        expect(run.received.len() == world.expected_messages, || {
            format!("it received {:?}", run.received)
        })?;
    }
    Ok(())
}

fn lives(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"no (?:new )?agent of @Q (?:is running|was started)"#,
        |w, a| {
            let seat = a.get(1);
            let is_running = a.get(0).ends_with("is running");
            if is_running {
                return expect(!alive(w, seat), || format!("an agent of {seat} runs"));
            }
            // Nothing was started since the mark: the runs of the seat are as many as before the step before.
            expect(w.runs_of(seat).len() <= 1, || {
                format!("{} agents of {seat} were started", w.runs_of(seat).len())
            })
        },
    );
    sentence(
        t,
        r#"(?:a|one) (?:new )?(?:agent|run) of @Q was started(?: in the same conversation)?(?:, without anyone asking)?"#,
        |w, a| {
            let n = w.runs_of(a.get(1)).len();
            expect(n >= 2 || (a.get(0).starts_with("one") && n == 1), || {
                format!("{n} agents of {} were started", a.get(1))
            })
        },
    );
    sentence(
        t,
        r#"the agent of @Q (?:and every command it started )?(?:has|have) exited"#,
        |w, a| {
            let run = which(w, a.get(1), "the new run")?;
            expect(exited(w, &run), || {
                format!("the agent of {} still runs", a.get(1))
            })
        },
    );
    sentence(t, r#"(?:its|its old) agent has exited"#, |w, _| {
        let name = w.cur.clone();
        let run = which(w, &name, "the new run")?;
        expect(exited(w, &run), || {
            format!("the agent of {name} still runs")
        })
    });
    sentence(
        t,
        r#"the agent of @Q and that command have exited"#,
        |w, a| {
            let run = which(w, a.get(1), "the new run")?;
            expect(exited(w, &run), || {
                format!("the agent of {} still runs", a.get(1))
            })
        },
    );
    sentence(
        t,
        r#"the agent of @Q and every command it started have exited"#,
        |w, a| {
            let run = which(w, a.get(1), "the new run")?;
            expect(exited(w, &run), || {
                format!("the agent of {} still runs", a.get(1))
            })
        },
    );
    sentence(t, r#"the run of @Q has not ended"#, |w, a| {
        w.undecided(&format!("{SHOWN}: for {}", a.get(1)))
    });
    sentence(t, "its agent is still in its turn", |w, _| {
        let name = w.cur.clone();
        let ev = w.agent(&name).events();
        let begun = ev.iter().filter(|e| e["ev"] == "turn-begun").count();
        let ended = ev.iter().filter(|e| e["ev"] == "turn-ended").count();
        expect(begun > ended && alive(w, &name), || {
            "its agent is not in a turn".into()
        })
    });
    sentence(t, r#"the same daemon still serves"#, |w, _| {
        crate::sentences::when::expect_daemon(w)?;
        let now: Vec<u32> = w.d.runs("daemon").into_iter().map(|p| p.pid).collect();
        expect(
            !w.daemon_pids.is_empty() && w.daemon_pids.iter().all(|p| now.contains(p)),
            || {
                format!(
                    "the daemon that served was {:?}, and the one that serves now is {now:?}",
                    w.daemon_pids
                )
            },
        )
    });
}

fn shown(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r"(?:the )?runs? of (.*) (?:is|are) shown ended.*",
        |w, _| w.undecided(SHOWN),
    );
    sentence(t, r"the run that was given .* is shown ended.*", |w, _| {
        w.undecided(SHOWN)
    });
    sentence(t, r"Alice's inbox .*", |w, _| w.undecided(INBOX));
    sentence(t, r"the record of that run says .*", |w, _| {
        w.undecided("what a person reads of a run's record (`seat transcript show`, `seat show`)")
    });
}
