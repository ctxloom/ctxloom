//! The asks of a child's agent and the person's inbox: what the agent was told, what the inbox holds, and what the person does.
//! What the agent is told when nobody answers is the scenario's own words (`nobody has answered`); how the inbox shows an entry
//! is `said`'s.

use serde_json::{json, Value};

use super::{sentence, Sentence};
use crate::driver::layout::moments;
use crate::reasons::{expect, undecided, wrong, Failure};
use crate::said::{Entry, KIND_ASK, KIND_LOST};
use crate::world::World;

pub fn add(t: &mut Vec<Sentence>) {
    told(t);
    person(t);
    declined(t);
    key(t);
}

fn events_of(w: &World, seat: &str, ev: &str) -> Vec<Value> {
    w.agent(seat).events_of(ev)
}

/// The turns of the newest agent of `seat`: begun and ended.
fn in_turn(w: &World, seat: &str) -> bool {
    let all = w.agent(seat).events();
    let count = |ev: &str| all.iter().filter(|e| e["ev"] == ev).count();
    count("turn-begun") > count("turn-ended")
}

/// The one open ask of `seat` in the inbox.
///
/// The ask reaches the daemon from the runner on its own way (a fact, then a projection), and nothing a command can ask tells when it
/// has: it is looked for again, for a bounded time, before it is said to be missing.
fn the_ask(w: &mut World, seat: &str) -> Result<Entry, Failure> {
    let mut asks = w.inbox_of(KIND_ASK, seat)?;
    for _ in 0..100 {
        if !asks.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        asks = w.inbox_of(KIND_ASK, seat)?;
    }
    expect(asks.len() == 1, || {
        format!("the inbox has {} asks of {seat}, not one", asks.len())
    })?;
    Ok(asks.remove(0))
}

fn answered(ev: &[Value]) -> bool {
    ev.iter()
        .any(|e| e["ev"] == "tool-ran" || e["ev"] == "tool-denied")
}

fn told(t: &mut Vec<Sentence>) {
    sentence(
        t,
        "the child's agent has been told nothing, and its turn has not ended",
        |w, _| {
            let seat = w.cur.clone();
            let ev = w.agent(&seat).events();
            expect(ev.iter().any(|e| e["ev"] == "asking"), || {
                format!("the agent of {seat} never asked")
            })?;
            expect(
                !answered(&ev) && !ev.iter().any(|e| e["ev"] == "ask-answered"),
                || "the agent was told something".into(),
            )?;
            expect(
                in_turn(w, &seat) && w.d.is_alive(last_pid(w, &seat)),
                || "its turn has ended".into(),
            )
        },
    );
    sentence(
        t,
        "the child's agent was told (to run the tool|not to run it)",
        |w, a| {
            let seat = w.cur.clone();
            let allowed = a.get(1) == "to run the tool";
            let want = if allowed { "tool-ran" } else { "tool-denied" };
            let ev = w.wait_agent(&seat, "be told what to do with its ask", answered)?;
            expect(ev.iter().any(|e| e["ev"] == want), || {
                format!("the agent was not told {}", a.get(1))
            })?;
            let other = if allowed { "tool-denied" } else { "tool-ran" };
            expect(!ev.iter().any(|e| e["ev"] == other), || {
                format!("the agent was also told the opposite ({other})")
            })
        },
    );
    sentence(t, "its turn went on", |w, _| {
        let seat = w.cur.clone();
        let ev = w.agent(&seat).events();
        expect(answered(&ev), || "the ask was not answered".into())?;
        expect(
            !ev.iter()
                .any(|e| e["ev"] == "turn-ended" && e["how"] == "interrupted"),
            || "its turn was cut".into(),
        )?;
        expect(w.d.is_alive(last_pid(w, &seat)), || {
            "its agent is gone".into()
        })
    });
    sentence(
        t,
        "the child's agent was not told to run the tool",
        |w, _| {
            let seat = w.cur.clone();
            expect(
                events_of(w, &seat, "tool-ran").is_empty()
                    && !events_of(w, &seat, "asking").is_empty(),
                || "the agent was told to run the tool, or never asked".into(),
            )
        },
    );
    sentence(
        t,
        "the child's turn in flight was interrupted, and its next turn was @Q",
        |w, a| {
            let seat = w.cur.clone();
            let next = a.get(1).to_string();
            w.wait_agent(&seat, "begin the next turn", move |ev| {
                let cut = ev
                    .iter()
                    .position(|e| e["ev"] == "turn-ended" && e["how"] == "interrupted");
                cut.is_some_and(|at| {
                    ev[at..]
                        .iter()
                        .any(|e| e["ev"] == "turn-begun" && e["texts"].to_string().contains(&next))
                })
            })
            .map(|_| ())
        },
    );
    nobody_answered(t);
}

fn nobody_answered(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the child's agent was told once that nobody has answered(?: and to go on with something else|, and was not told to run the tool)"#,
        |w, a| {
            let seat = w.cur.clone();
            let ev = w.wait_agent(&seat, "be told that nobody answered", answered)?;
            let denied: Vec<&Value> = ev.iter().filter(|e| e["ev"] == "tool-denied").collect();
            expect(denied.len() == 1, || {
                format!("the agent was told {} times", denied.len())
            })?;
            let told = denied[0]["told"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase();
            expect(told.contains("nobody"), || {
                format!("it was told {told:?}, which does not say that nobody answered")
            })?;
            if a.get(0).contains("to go on") {
                expect(
                    told.contains("something else") || told.contains("go on"),
                    || format!("it was not told to go on with something else: {told:?}"),
                )?;
            }
            expect(!ev.iter().any(|e| e["ev"] == "tool-ran"), || {
                "the tool was run".into()
            })
        },
    );
    sentence(t, "its turn went on, and the tool was not run", |w, _| {
        let seat = w.cur.clone();
        let ev = w.agent(&seat).events();
        expect(answered(&ev), || "the ask was not answered".into())?;
        expect(!ev.iter().any(|e| e["ev"] == "tool-ran"), || {
            "the tool was run".into()
        })?;
        expect(w.d.is_alive(last_pid(w, &seat)), || {
            "its agent is gone".into()
        })
    });
}

fn last_pid(w: &World, seat: &str) -> u32 {
    w.runs_of(seat)
        .last()
        .map_or(0, |r| u32::try_from(r.pid).unwrap_or(0))
}

/// What Alice does about the entries of her inbox.
fn person(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"Alice answers that ask with "ctxloom inbox answer", the ask's name and (allow-once|deny)"#,
        |w, a| {
            let seat = w.cur.clone();
            let ask = the_ask(w, &seat)?;
            w.cmd(&format!("ctxloom inbox answer {} {}", ask.name, a.get(1)))
        },
    );
    sentence(t, r#"Alice answers that ask with @Q"#, |w, a| {
        let seat = w.cur.clone();
        let ask = the_ask(w, &seat)?;
        w.cmd(&format!(
            "ctxloom inbox answer {} \"{}\"",
            ask.name,
            a.get(1)
        ))
    });
    sentence(t, r#"the child's program was told @Q"#, |w, a| {
        let seat = w.cur.clone();
        let ev = w.wait_agent(&seat, "be told the answer", answered)?;
        let told = ev
            .iter()
            .rev()
            .find(|e| e["ev"] == "ask-answered")
            .cloned()
            .unwrap_or_default();
        // The program is told its own permission update, as it reads one: the rule's destination says which answer it is.
        let destination = told["answer"]["updatedPermissions"][0]["destination"].clone();
        let want = match a.get(1) {
            "for this session" => "session",
            "always" => "localSettings",
            other => {
                return Err(undecided(format!(
                    "what the program is told for the answer {other:?}"
                )))
            }
        };
        expect(told["behavior"] == "allow" && destination == want, || {
            format!("the program was told {told}, not a permission update for {want}")
        })
    });
    sentence(
        t,
        r#"its program forgets that answer, and its agent asks for the same again"#,
        |w, _| {
            // A stand-in keeps no answer: what it asked before, it asks again, as another call.
            let seat = w.cur.clone();
            let asked = events_of(w, &seat, "asking");
            let last = asked
                .last()
                .cloned()
                .ok_or_else(|| wrong("the agent never asked"))?;
            w.agent(&seat)
                .order(&json!({"op":"ask","tool":last["tool"],"input":last["input"]}))
                .map_err(|e| wrong(e.to_string()))?;
            w.wait_event(&seat, "asking", asked.len() + 1).map(|_| ())
        },
    );
    sentence(t, r#"Alice has @Q sent again"#, |w, a| {
        let entry = lost_entry(w, a.get(1))?;
        w.cmd(&format!("ctxloom inbox resend {}", entry.name))
    });
    sentence(t, r#"Alice dismisses @Q"#, |w, a| {
        let entry = lost_entry(w, a.get(1))?;
        w.cmd(&format!("ctxloom inbox dismiss {}", entry.name))
    });
    sentence(
        t,
        r#"@Q is told once that @Q was given up, because it kept crashing"#,
        |w, a| {
            let (told, child) = (a.get(1), a.get(2).to_owned());
            let said = child.clone();
            // The seat gives up by its own alarm and tells the orchestrator after: it is waited for.
            w.wait_agent(told, "be told that the child was given up", move |events| {
                events.iter().any(|e| {
                    e["ev"] == "received"
                        && e["text"]
                            .as_str()
                            .is_some_and(|t| t.contains(&said) && t.contains("given up"))
                })
            })?;
            let messages: Vec<_> = w
                .runs_of(told)
                .into_iter()
                .flat_map(|r| r.messages)
                .filter(|m| m.body.contains(&child) && m.body.contains("given up"))
                .collect();
            expect(messages.len() == 1, || {
                format!(
                    "{told} was told {} times that {child} was given up",
                    messages.len()
                )
            })?;
            expect(messages[0].body.contains("crashing"), || {
                format!("the message does not say why: {:?}", messages[0].body)
            })
        },
    );
    sentence(
        t,
        r#"@Q is told once that @Q may have been lost by @Q"#,
        |w, a| {
            let (told, text, lost_by) = (a.get(1), a.get(2), a.get(3));
            // The daemon finds out that the run is gone by its own way, and tells the orchestrator after: it is waited for.
            let (needle, by) = (text.to_owned(), lost_by.to_owned());
            w.wait_agent(told, "be told what may have been lost", move |events| {
                events.iter().any(|e| {
                    e["ev"] == "received"
                        && e["text"].as_str().is_some_and(|t| {
                            t.contains(&needle) && t.contains(&by) && t.contains("lost")
                        })
                })
            })?;
            let messages: Vec<_> = w
                .runs_of(told)
                .into_iter()
                .flat_map(|r| r.messages)
                .filter(|m| m.body.contains(text) && m.body.contains(lost_by))
                .collect();
            expect(messages.len() == 1, || {
                format!(
                    "{told} was told {} times that {text:?} may have been lost by {lost_by}",
                    messages.len()
                )
            })?;
            let body = messages[0].body.to_lowercase();
            expect(body.contains("lost"), || {
                format!("the message does not say that it may be lost: {body:?}")
            })
        },
    );
}

/// The entry of the inbox for a message that may be lost and holds `text`.
fn lost_entry(w: &mut World, text: &str) -> Result<Entry, Failure> {
    let entries = w.inbox()?;
    let mut found: Vec<Entry> = entries
        .into_iter()
        .filter(|e| e.kind == KIND_LOST && e.what.contains(text))
        .collect();
    expect(found.len() == 1, || {
        format!("the inbox has {} entries for {text:?}", found.len())
    })?;
    Ok(found.remove(0))
}

fn ask_wait(w: &World) -> u64 {
    w.d.settings
        .get(
            crate::driver::layout::time_key("the time that an ask waits for an answer")
                .unwrap_or(""),
        )
        .and_then(|v| v.parse().ok())
        .unwrap_or(300)
}

/// An ask that went unanswered, and one that was answered too late.
fn declined(t: &mut Vec<Sentence>) {
    waiting_under(t);
    sentence(
        t,
        r#"no ask of @Q waits, and its record shows this one as declined because nobody answered"#,
        |w, a| {
            let n = w.inbox_of(KIND_ASK, a.get(1))?.len();
            expect(n == 0, || format!("{n} asks of {} still wait", a.get(1)))?;
            // [inferred] A person reads the record of what has ended with `inbox list --all`: it says how each ask ended.
            let all = w.inbox_all()?;
            let declined = all
                .iter()
                .filter(|e| e.kind == KIND_ASK && e.from == a.get(1))
                .filter(|e| e.how.as_deref() == Some("declined"))
                .count();
            expect(declined == 1, || {
                format!(
                    "the record shows {declined} asks of {} as declined, not one: {all:?}",
                    a.get(1)
                )
            })
        },
    );
    sentence(
        t,
        r#"its runner has declined the ask and is held before it tells the daemon"#,
        |w, _| {
            let seat = w.cur.clone();
            let moment = moments::ask_declined(&seat);
            w.d.moments
                .hold(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            w.armed.push(moment.clone());
            let wait = ask_wait(w);
            w.pass(std::time::Duration::from_secs(wait + 1))?;
            w.d.wait_held(&moment, 1)
        },
    );
    sentence(
        t,
        r#"Alice starts "ctxloom inbox answer" with the ask's name and allow-once"#,
        |w, _| {
            let seat = w.cur.clone();
            let ask = the_ask(w, &seat)?;
            w.start_cmd(&format!("ctxloom inbox answer {} allow-once", ask.name))
        },
    );
    sentence(
        t,
        r#"the started command fails, saying that the ask was declined because nobody had answered in time"#,
        |w, _| {
            let mut started = w
                .started
                .pop()
                .ok_or_else(|| wrong("no command was started"))?;
            let ran = started.wait();
            crate::said::refused(&ran, &[])?;
            let said = ran.said().to_lowercase();
            expect(said.contains("declined") && said.contains("nobody"), || {
                format!("it does not say that the ask was declined because nobody answered: {said}")
            })
        },
    );
    sentence(t, r#"its agent asks to run @Q with @Q again"#, |w, a| {
        let seat = w.cur.clone();
        let before = events_of(w, &seat, "asking").len();
        w.agent(&seat)
            .order(&json!({"op":"ask","tool":a.get(1),"input":{"command":a.get(2)}}))
            .map_err(|e| wrong(e.to_string()))?;
        w.wait_event(&seat, "asking", before + 1).map(|_| ())
    });
    sentence(t, r#"a new ask of @Q waits for an answer"#, |w, a| {
        the_ask(w, a.get(1)).map(|_| ())
    });
}

/// What the daemon says of the asks under an orchestrator once its children have decided them.
fn waiting_under(t: &mut Vec<Sentence>) {
    sentence(t, r#"no ask is waiting under @Q"#, |w, a| {
        let rows = w.seat_rows()?;
        let children: Vec<String> = rows
            .iter()
            .filter(|r| r.orchestrator.as_deref() == Some(a.get(1)))
            .map(|r| r.name.clone())
            .collect();
        expect(!children.is_empty(), || {
            format!(
                "{} has no child in the list, so no ask could be under it",
                a.get(1)
            )
        })?;
        // What the runner decided while no daemon served reaches the daemon that serves again by its own way (a dead letter put back):
        // it is looked at again, for a bounded time, before an ask is said to wait.
        let open = |w: &mut World| -> Result<Vec<Entry>, Failure> {
            Ok(w.inbox()?
                .into_iter()
                .filter(|e| e.kind == KIND_ASK && children.contains(&e.from))
                .collect())
        };
        let mut waiting = open(w)?;
        for _ in 0..100 {
            if waiting.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            waiting = open(w)?;
        }
        expect(waiting.is_empty(), || {
            format!("asks wait under {}: {waiting:?}", a.get(1))
        })
    });
}

/// What an agent can do with what it holds to report with: nothing that stops another's run or answers an ask.
fn key(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the agent of @Q uses its key to (stop its own run|answer its own ask|stop the run of @Q|answer the ask of @Q)"#,
        |w, a| {
            let (agent, act) = (a.get(1).to_string(), a.get(2));
            let other = a.get(3).to_string();
            let own = act.contains("its own");
            let target = if own { agent.clone() } else { other };
            // `[inferred]` The agent's tools are `child_stop`, and none answers: `inbox_answer` is what it would call.
            let (tool, args) = if act.starts_with("stop") {
                ("child_stop", json!({"child": target}))
            } else {
                (
                    "inbox_answer",
                    json!({"name": target, "answer": "allow-once"}),
                )
            };
            w.agent(&agent)
                .order(&json!({"op":"mcp","server":"","tool":tool,"args":args,"label":"key"}))
                .map_err(|e| wrong(e.to_string()))?;
            w.cur = agent;
            Ok(())
        },
    );
    sentence(t, r#"it is refused"#, |w, _| {
        let seat = w.cur.clone();
        let ev = w.wait_agent(&seat, "have the answer to the call", |ev| {
            ev.iter()
                .any(|e| e["ev"] == "mcp-answered" && e["label"] == "key")
        })?;
        let answer = ev
            .iter()
            .rev()
            .find(|e| e["ev"] == "mcp-answered" && e["label"] == "key")
            .cloned()
            .unwrap_or_default();
        expect(
            answer["is_error"] == true || answer.get("error").is_some(),
            || format!("the call was not refused: {answer}"),
        )
    });
    sentence(
        t,
        r#"the runs of @Q and @Q go on, and both asks still wait"#,
        |w, a| {
            for seat in [a.get(1), a.get(2)] {
                expect(w.d.is_alive(last_pid(w, seat)), || {
                    format!("the run of {seat} has ended")
                })?;
                let ev = w.agent(seat).events();
                expect(
                    !answered(&ev) && !ev.iter().any(|e| e["ev"] == "ask-answered"),
                    || format!("the ask of {seat} was answered"),
                )?;
                the_ask(w, seat)?;
            }
            Ok(())
        },
    );
}
