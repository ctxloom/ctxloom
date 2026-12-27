#![allow(
    clippy::too_many_lines,
    reason = "a table of sentences is a flat list, each a line or a few"
)]

//! The sentences of a clear: who clears whom, and what the conversation that follows holds and was given.

use serde_json::json;

use super::{sentence, Sentence};
use crate::driver::layout::moments;
use crate::reasons::{expect, wrong, Check};
use crate::world::{runs_from, Run, World};

/// The conversation before the last one and the last one, once the last has begun: a clear ends the agent and starts it anew, so each
/// conversation is a life of the agent. Waited for until the new one has said that it is ready.
fn two_conversations(w: &World, seat: &str) -> Result<(Run, Run), crate::reasons::Failure> {
    w.wait_agent(seat, "the next conversation to begin", |events| {
        let runs = runs_from(events);
        runs.len() >= 2 && runs.last().is_some_and(|run| run.ready)
    })?;
    let mut runs = w.runs_of(seat);
    let new = runs.pop().ok_or_else(|| wrong("no agent was started"))?;
    let old = runs
        .pop()
        .ok_or_else(|| wrong("only one conversation began"))?;
    Ok((old, new))
}

fn count(run: &Run, text: &str) -> usize {
    run.received.iter().filter(|r| *r == text).count()
}

/// The agent of the new conversation holds nothing of the old one: it was not started to go on in it, and was given none of what the
/// old one was given.
fn holds_nothing_of(old: &Run, new: &Run) -> Check {
    expect(
        !new.args
            .iter()
            .any(|a| a == "--resume" || a == "--continue"),
        || {
            format!(
                "the new conversation goes on in the old one: {:?}",
                new.args
            )
        },
    )?;
    expect(
        !new.received.iter().any(|r| old.received.contains(r)),
        || format!("it was given {:?}, as the old was", new.received),
    )?;
    expect(!new.turns.iter().any(|t| old.turns.contains(t)), || {
        format!("it holds the turns {:?}", new.turns)
    })
}

pub(super) fn add(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"@Q was launched with the guidance @Q, which the library has since changed to @Q"#,
        |w, a| {
            w.cur = a.get(1).to_string();
            let launched = a.get(2).to_string();
            let seat = w.cur.clone();
            if let Some(first) = w.runs_of(&seat).first() {
                expect(first.guidance.iter().any(|g| g.contains(&launched)), || {
                    format!("it was launched with {:?}", first.guidance)
                })?;
            }
            w.role("developer").guidance = vec![a.get(3).to_string()];
            w.d.write_files();
            Ok(())
        },
    );
    sentence(
        t,
        r#"a child @Q that was launched with the guidance @Q and @Q, and is idle"#,
        |w, a| {
            w.role("developer").guidance = vec![a.get(2).to_string(), a.get(3).to_string()];
            w.d.write_files();
            w.cur = a.get(1).to_string();
            w.launch_child(a.get(1), None, "developer", "stand by")?;
            // Idle: its first turn is over, so that what the library changes next is told to its next prompt, and not to this one.
            w.wait_event(a.get(1), "turn-ended", 1).map(|_| ())
        },
    );
    sentence(t, r#"the library changes @Q to @Q"#, |w, a| {
        let role = w.role("developer");
        let at = role
            .guidance
            .iter()
            .position(|g| g == a.get(1))
            .ok_or_else(|| wrong(format!("the library has no {:?}", a.get(1))))?;
        role.guidance[at] = a.get(2).to_string();
        w.d.write_files();
        Ok(())
    });
    sentence(
        t,
        r#"its agent was given @Q once, no later than @Q"#,
        |w, a| {
            let seat = w.cur.clone();
            let (guidance, then) = (a.get(1).to_string(), a.get(2).to_string());
            let waited = then.clone();
            w.wait_agent(&seat, "the message to arrive", move |ev| {
                ev.iter().any(|e| {
                    e["ev"] == "received" && e["text"].as_str().is_some_and(|t| t.contains(&waited))
                })
            })?;
            let events = w.agent(&seat).events();
            let given: Vec<usize> = events
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    e["ev"] == "given" && e["text"].as_str().is_some_and(|t| t.contains(&guidance))
                })
                .map(|(i, _)| i)
                .collect();
            expect(given.len() == 1, || {
                format!("{guidance:?} was given {} times", given.len())
            })?;
            // The agent takes the prompt up after its hook has answered: the guidance is in before the turn that holds the message ends.
            let received = events.iter().position(|e| {
                e["ev"] == "received" && e["text"].as_str().is_some_and(|t| t.contains(&then))
            });
            let turn_ends = received.and_then(|at| {
                events[at..]
                    .iter()
                    .position(|e| e["ev"] == "turn-ended")
                    .map(|i| i + at)
            });
            expect(
                received.is_some_and(|at| given[0] > at)
                    && turn_ends.is_none_or(|end| given[0] < end),
                || format!("{guidance:?} did not come with the prompt of {then:?}"),
            )
        },
    );
    sentence(
        t,
        r#"since its launch it was given no other guidance"#,
        |w, _| {
            let seat = w.cur.clone();
            let given = w
                .agent(&seat)
                .events_of("given")
                .iter()
                .filter_map(|e| e["text"].as_str().map(String::from))
                .collect::<Vec<_>>();
            expect(given.len() == 1, || {
                format!("it was given {given:?} by hooks, and only the changed item was to be")
            })
        },
    );
    sentence(t, r#"@Q clears @Q"#, |w, a| {
        w.agent(a.get(1))
            .order(&json!({"op":"mcp","server":"","tool":"child_clear","args":{"child":a.get(2)},"label":"clear"}))
            .map_err(|e| wrong(e.to_string()))?;
        let events = w.wait_agent(a.get(1), "have the answer to child_clear", |ev| {
            ev.iter()
                .any(|e| e["ev"] == "mcp-answered" && e["label"] == "clear")
        })?;
        let answer = events
            .iter()
            .find(|e| e["ev"] == "mcp-answered" && e["label"] == "clear")
            .cloned()
            .unwrap_or_default();
        w.cur = a.get(2).to_string();
        expect(answer["is_error"] != json!(true), || {
            format!("the tool refused: {}", answer["text"])
        })
    });
    sentence(
        t,
        r#"Alice types her program's own clear in her terminal"#,
        |w, _| {
            let seat = w.cur.clone();
            let terminal = w
                .seats
                .get_mut(&seat)
                .and_then(|s| s.terminal.as_mut())
                .ok_or_else(|| wrong(format!("{seat} has no terminal of Alice's")))?;
            terminal
                .type_line("/clear")
                .map_err(|e| wrong(e.to_string()))?;
            w.wait_event(&seat, "cleared", 1).map(|_| ())
        },
    );
    sentence(
        t,
        r#"the next conversation of @Q was given the guidance @Q once, before @Q"#,
        |w, a| {
            let seat = a.get(1).to_string();
            w.cur = seat.clone();
            let (guidance, then) = (a.get(2).to_string(), a.get(3).to_string());
            let waited = then.clone();
            w.wait_agent(&seat, "the message to arrive after the clear", move |ev| {
                let cleared = ev.iter().rposition(|e| e["ev"] == "cleared").unwrap_or(0);
                ev[cleared..].iter().any(|e| {
                    e["ev"] == "received" && e["text"].as_str().is_some_and(|t| t.contains(&waited))
                })
            })?;
            let events = w.agent(&seat).events();
            let from = events
                .iter()
                .rposition(|e| e["ev"] == "cleared")
                .unwrap_or(0);
            let after = &events[from..];
            let given: Vec<usize> = after
                .iter()
                .enumerate()
                .filter(|(_, e)| {
                    (e["ev"] == "given" || e["ev"] == "guidance")
                        && e["text"].as_str().is_some_and(|t| t.contains(&guidance))
                })
                .map(|(i, _)| i)
                .collect();
            expect(given.len() == 1, || {
                format!(
                    "{guidance:?} was given {} times since the clear",
                    given.len()
                )
            })?;
            let received = after.iter().position(|e| {
                e["ev"] == "received" && e["text"].as_str().is_some_and(|t| t.contains(&then))
            });
            expect(received.is_some_and(|at| given[0] < at), || {
                format!("{guidance:?} did not come before {then:?}")
            })
        },
    );
    sentence(t, r#"its turn on @Q has not been cut"#, |w, a| {
        let seat = w.cur.clone();
        let events = w.agent(&seat).events();
        let run = runs_from(&events).pop().ok_or_else(|| wrong("no agent"))?;
        expect(
            run.turns
                .iter()
                .any(|t| t.iter().any(|x| x.contains(a.get(1)))),
            || format!("no turn on {} began: {:?}", a.get(1), run.turns),
        )?;
        expect(!run.exited, || "its agent was ended".into())?;
        expect(
            !events
                .iter()
                .any(|e| e["ev"] == "turn-ended" && e["how"] == "interrupted")
                && !events.iter().any(|e| e["ev"] == "interrupt-asked"),
            || "its turn was cut".into(),
        )
    });
    sentence(
        t,
        r#"the next conversation of @Q began with the guidance @Q, once, and without @Q"#,
        |w, a| {
            w.cur = a.get(1).to_string();
            let (_, new) = two_conversations(w, a.get(1))?;
            let once = new.guidance.iter().filter(|g| g.contains(a.get(2))).count();
            expect(once == 1, || {
                format!(
                    "it was given {:?}: {} holds {once} times",
                    new.guidance,
                    a.get(2)
                )
            })?;
            expect(!new.guidance.iter().any(|g| g.contains(a.get(3))), || {
                format!("it was given {:?}, which holds {}", new.guidance, a.get(3))
            })
        },
    );
    sentence(
        t,
        r#"it holds nothing of the conversation before it"#,
        |w, _| {
            let seat = w.cur.clone();
            let (old, new) = two_conversations(w, &seat)?;
            holds_nothing_of(&old, &new)
        },
    );
    sentence(
        t,
        r#"@Q was received once, in (the next conversation|the conversation that began after the clear|a conversation that holds nothing of the one before it)"#,
        |w, a| {
            let seat = w.cur.clone();
            let text = a.get(1).to_string();
            let waited = text.clone();
            w.wait_agent(
                &seat,
                "the message to arrive in the new conversation",
                move |ev| {
                    runs_from(ev).len() >= 2
                        && runs_from(ev)
                            .last()
                            .is_some_and(|run| count(run, &waited) >= 1)
                },
            )?;
            let (old, new) = two_conversations(w, &seat)?;
            expect(count(&new, &text) == 1, || {
                format!("the new conversation received {:?}", new.received)
            })?;
            expect(count(&old, &text) == 0, || {
                format!("the conversation before it received {:?}", old.received)
            })?;
            match a.get(2).starts_with("a conversation") {
                true => holds_nothing_of(&old, &new),
                false => Ok(()),
            }
        },
    );
    sentence(
        t,
        r#"@Q was not received in the conversation before it"#,
        |w, a| {
            let seat = w.cur.clone();
            let (old, _) = two_conversations(w, &seat)?;
            expect(count(&old, a.get(1)) == 0, || {
                format!("the conversation before it received {:?}", old.received)
            })
        },
    );
    sentence(
        t,
        r#"its runner will be killed outright after it has ended the conversation, before the next one begins"#,
        |w, _| {
            let moment = moments::end_recorded(&w.cur.clone());
            w.d.moments
                .kill(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            w.armed.push(moment);
            // The runner that follows the one that is killed is not waited to be gone.
            w.armed_runners = w.runner_of(&w.cur.clone());
            Ok(())
        },
    );
}
