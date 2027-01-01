//! The sentences of the worker's mailbox and the run's turns at her terminal: a wake that waits for a turn, a word of an end that is
//! lost, a message that lies unread, a clear that is typed with the queue of the program full, the program killed at a step.

use serde_json::json;

use super::then::{count, which, words_received};
use super::{facts, sentence, Sentence};
use crate::reasons::{expect, wrong, Check, Failure};
use crate::world::{Run, World};

/// The permission that a role is edited to deny after a worker was opened.
const ADDED: &str = "Bash(curl:*)";

fn own_in_turn(w: &mut World, name: &str, task: &str) -> Check {
    let clause = facts::parse(&format!(
        "Alice's own worker \"{name}\" whose agent is held in a turn on \"{task}\""
    ))?;
    facts::realize(w, &clause)
}

fn order(w: &World, name: &str, what: serde_json::Value) -> Check {
    w.agent(name).order(&what).map_err(|e| wrong(e.to_string()))
}

fn send(w: &mut World, name: &str, way: &str, text: &str) -> Check {
    w.cmd(&format!("ctxloom worker send {name} {way} \"{text}\""))
}

fn last_run(w: &World, name: &str) -> Result<Run, Failure> {
    w.runs_of(name)
        .pop()
        .ok_or_else(|| wrong(format!("no agent of {name} was started")))
}

/// Alice types a line at the terminal of her worker.
fn types(w: &mut World, name: &str, line: &str) -> Check {
    w.workers
        .get_mut(name)
        .and_then(|s| s.terminal.as_mut())
        .ok_or_else(|| wrong(format!("{name} has no terminal of Alice's")))?
        .type_line(line)
        .map_err(|e| wrong(e.to_string()))
}

/// The agent is told to hold its turns or not, and has said that it does.
fn holds(w: &mut World, name: &str, on: bool) -> Check {
    let before = w.agent(name).events_of("holding").len();
    order(w, name, json!({"op":"hold","on":on}))?;
    w.wait_event(name, "holding", before + 1).map(|_| ())
}

/// What the agent has said so far, as a line: what a failed wait shows.
fn seen(w: &World, name: &str) -> String {
    w.agent(name)
        .events()
        .iter()
        .map(|e| {
            let text = e["text"]
                .as_str()
                .or_else(|| e["event"].as_str())
                .unwrap_or("");
            format!("{} {}", e["ev"].as_str().unwrap_or("?"), text)
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Waits until the list says that the worker is stopped: what ended its run has been settled.
fn waits_until_stopped(w: &mut World, name: &str) -> Check {
    let began = std::time::Instant::now();
    while w.worker_row(name).map_or(true, |r| r.kind != "stopped") {
        expect(began.elapsed() < crate::agent_handle::deadline(), || {
            format!("the list does not say that {name} is stopped")
        })?;
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Ok(())
}

/// One turn more has begun, and ended: Alice's prompt, the agent let go.
fn turn_on(w: &mut World, name: &str, line: &str) -> Check {
    let began = w.agent(name).events_of("turn-begun").len();
    let ended = w.agent(name).events_of("turn-ended").len();
    types(w, name, line)?;
    w.wait_event(name, "turn-begun", began + 1)?;
    order(w, name, json!({"op":"end"}))?;
    w.wait_event(name, "turn-ended", ended + 1).map(|_| ())
}

/// The daemon, and the supervisor that would start it again, are gone.
fn daemon_cannot_be_reached(w: &mut World) -> Check {
    let supervisors: Vec<u32> = w.d.runs("supervise").iter().map(|p| p.pid).collect();
    World::signal(&supervisors, libc::SIGKILL);
    let daemons: Vec<u32> = w.d.daemons().iter().map(|p| p.pid).collect();
    World::signal(&daemons, libc::SIGKILL);
    for pid in supervisors.into_iter().chain(daemons) {
        expect(w.d.wait_gone(pid, crate::agent_handle::deadline()), || {
            format!("the process {pid} did not end")
        })?;
    }
    Ok(())
}

/// The texts that hooks gave the agent since its conversation last began (its last `cleared`, or its start).
fn given_by_hooks_since_the_last_clear(w: &World, name: &str) -> Vec<String> {
    let events = w.agent(name).events();
    let from = events
        .iter()
        .rposition(|e| e["ev"] == "cleared")
        .unwrap_or(0);
    events[from..]
        .iter()
        .filter(|e| e["ev"] == "given" && e["by"] == "hook")
        .map(|e| e["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

const OLD: &str = "Name things as the project does.";
const NEW: &str = "Name things as the team does.";

/// What a hook's answer to a prompt gave the agent is waited for: the answer comes while the prompt's turn begins.
fn waits_for_a_gift(w: &World, name: &str, after: usize) -> Check {
    w.wait_agent(name, "be given guidance by a hook", move |events| {
        let from = events
            .iter()
            .rposition(|e| e["ev"] == "cleared")
            .unwrap_or(0);
        events[from..]
            .iter()
            .filter(|e| e["ev"] == "given" && e["by"] == "hook")
            .count()
            > after
    })
    .map(|_| ())
}

#[allow(clippy::too_many_lines, reason = "a table of sentences is a flat list")]
pub fn add(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the agent of Alice's own worker @Q (?:is held in|is in) a turn on @Q"#,
        |w, a| own_in_turn(w, a.get(1), a.get(2)),
    );
    sentence(
        t,
        r#"the agent of Alice's own worker @Q has ended a turn, and the word of that end was lost"#,
        |w, a| {
            let name = a.get(1).to_string();
            own_in_turn(w, &name, "check the tests")?;
            let ended = w.agent(&name).events_of("turn-ended").len();
            order(w, &name, json!({"op":"end-quietly"}))?;
            w.wait_event(&name, "turn-ended", ended + 1).map(|_| ())
        },
    );
    sentence(t, r#"(?:the wake )?@Q waits for it"#, |w, a| {
        let name = w.cur.clone();
        send(w, &name, "wake", a.get(1))
    });
    sentence(
        t,
        r#"its (?:program|agent) has not been given @Q"#,
        |w, a| {
            let run = last_run(w, &w.cur.clone())?;
            expect(count(&run, a.get(1)) == 0, || {
                format!("it was given {:?}", run.received)
            })
        },
    );
    sentence(t, r#"@Q shows @Q as waiting"#, |w, a| {
        w.cmd(a.get(1))?;
        let said = w.last.as_ref().map(|r| r.said()).unwrap_or_default();
        expect(said.contains(a.get(2)), || {
            format!("`{}` does not show {:?}: {said}", a.get(1), a.get(2))
        })
    });
    sentence(
        t,
        r#"(?:the same agent|its agent) has received (.*)"#,
        |w, a| {
            let name = w.cur.clone();
            let run = last_run(w, &name)?;
            words_received(w, &name, &run, a.get(1))
        },
    );
    sentence(
        t,
        r#"the agent of the next run has received (.*)"#,
        |w, a| {
            let name = w.cur.clone();
            let run = which(w, &name, "the next run")?;
            words_received(w, &name, &run, a.get(1))
        },
    );
    sentence(
        t,
        r#"its program is killed, and Alice resumes @Q"#,
        |w, a| {
            let name = a.get(1).to_string();
            let pid = last_run(w, &name)?.pid;
            World::signal(&[u32::try_from(pid).unwrap_or(0)], libc::SIGKILL);
            waits_until_stopped(w, &name)?;
            super::dispatch(w, &format!("Alice resumes \"{name}\""))
        },
    );
    sentence(t, r#"its program says that it is idle"#, |w, _| {
        let name = w.cur.clone();
        let before = w
            .agent(&name)
            .events_of("hook")
            .iter()
            .filter(|e| e["event"] == "Notification")
            .count();
        order(w, &name, json!({"op":"idle"}))?;
        w.wait_agent(&name, "say that it is idle", move |ev| {
            ev.iter()
                .filter(|e| e["ev"] == "hook" && e["event"] == "Notification")
                .count()
                > before
        })
        .map(|_| ())
    });
    sentence(
        t,
        r#"Alice types @Q, and the turn on that has ended"#,
        |w, a| {
            let name = w.cur.clone();
            turn_on(w, &name, a.get(1))
        },
    );
    // Her own worker that waits at its prompt, with a wake that is handed over just as she presses Enter.
    sentence(
        t,
        r#"Alice's own worker @Q whose agent waits at its prompt"#,
        |w, a| {
            let clause =
                facts::parse(&format!("Alice's own worker \"{}\" that is idle", a.get(1)))?;
            facts::realize(w, &clause)
        },
    );
    sentence(
        t,
        r#"the wake @Q was handed over just as Alice sent @Q, and waits in the program"#,
        |w, a| {
            let name = w.cur.clone();
            let moment = crate::driver::layout::moments::handover_before_write();
            w.d.moments
                .hold(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            w.armed.push(moment.clone());
            send(w, &name, "wake", a.get(1))?;
            w.d.wait_held(&moment, 1)?;
            holds(w, &name, true)?;
            let began = w.agent(&name).events_of("turn-begun").len();
            types(w, &name, a.get(2))?;
            w.wait_event(&name, "turn-begun", began + 1)?;
            w.d.moments
                .release(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            let text = a.get(1).to_string();
            w.wait_agent(&name, "have the wake in its queue", move |ev| {
                ev.iter().any(|e| {
                    e["ev"] == "received"
                        && e["text"]
                            .as_str()
                            .is_some_and(|t| t.contains(text.as_str()))
                })
            })
            .map(|_| ())
            .map_err(|f| wrong(format!("{f}; it said: {}", seen(w, &name))))
        },
    );
    sentence(
        t,
        r#"the turn on @Q has ended, and the program is killed before it takes up @Q"#,
        |w, _| {
            let name = w.cur.clone();
            order(w, &name, json!({"op":"end-and-die"}))?;
            w.wait_event(&name, "exiting", 1)?;
            waits_until_stopped(w, &name)
        },
    );
    sentence(t, r#"Alice resumes @Q"#, |w, a| {
        waits_until_stopped(w, a.get(1))?;
        super::when::resume(w, a.get(1))
    });
    sentence(
        t,
        r#"it was not given @Q(?: again| in the new conversation)?"#,
        |w, a| {
            let run = last_run(w, &w.cur.clone())?;
            expect(count(&run, a.get(1)) == 0, || {
                format!("it was given {:?}", run.received)
            })
        },
    );
    // A turn that fails, and one that reaches a usage limit, at her terminal.
    sentence(
        t,
        r#"that turn fails with an error of the provider, and its agent is still there"#,
        |w, _| {
            let name = w.cur.clone();
            let ended = w.agent(&name).events_of("turn-ended").len();
            order(w, &name, json!({"op":"fail","status":500}))?;
            w.wait_event(&name, "turn-ended", ended + 1).map(|_| ())
        },
    );
    sentence(
        t,
        r#"Alice's own worker @Q, whose turn on @Q has failed with an error of the provider"#,
        |w, a| {
            let name = a.get(1).to_string();
            own_in_turn(w, &name, a.get(2))?;
            w.cur = name.clone();
            let ended = w.agent(&name).events_of("turn-ended").len();
            order(w, &name, json!({"op":"fail","status":500}))?;
            w.wait_event(&name, "turn-ended", ended + 1).map(|_| ())
        },
    );
    sentence(t, r#"that turn ends at a usage limit"#, |w, _| {
        let name = w.cur.clone();
        let ended = w.agent(&name).events_of("turn-ended").len();
        order(w, &name, json!({"op":"limit"}))?;
        w.wait_event(&name, "turn-ended", ended + 1).map(|_| ())
    });
    sentence(
        t,
        r#"the limit has lifted, and its agent has ended another turn"#,
        |w, _| {
            let name = w.cur.clone();
            turn_on(w, &name, "go on")
        },
    );
    // A message that lies in the program, and what Alice does then.
    sentence(
        t,
        r#"Alice's own worker @Q, whose agent was given the steer @Q in a turn, and whose program never said that it took it"#,
        |w, a| {
            let name = a.get(1).to_string();
            own_in_turn(w, &name, "read the plan")?;
            let before = w.agent(&name).events_of("joined").len();
            send(w, &name, "steer", a.get(2))?;
            w.wait_event(&name, "joined", before + 1)
                .map_err(|f| wrong(format!("{f}; it said: {}", seen(w, &name))))?;
            // Its turn ends, and the steer is in the conversation, named by no prompt.
            let ended = w.agent(&name).events_of("turn-ended").len();
            holds(w, &name, false)?;
            order(w, &name, json!({"op":"end"}))?;
            w.wait_event(&name, "turn-ended", ended + 1).map(|_| ())
        },
    );
    sentence(
        t,
        r#"Alice's own worker @Q, whose agent was given @Q, which a hook of Alice's own did not let through"#,
        |w, a| {
            let name = a.get(1).to_string();
            let clause = facts::parse(&format!("Alice's own worker \"{name}\" that is idle"))?;
            facts::realize(w, &clause)?;
            order(w, &name, json!({"op":"block","on":true}))?;
            send(w, &name, "wake", a.get(2))?;
            w.wait_event(&name, "prompt-blocked", 1)?;
            order(w, &name, json!({"op":"block","on":false}))?;
            // The run holds the turn of the blocked prompt until the program says that it is idle, about a minute on.
            w.cur = name;
            w.idle_due = true;
            Ok(())
        },
    );
    sentence(t, r#"@Q was given to it (\d+) times? in all"#, |w, a| {
        let name = w.cur.clone();
        let all: usize = w.runs_of(&name).iter().map(|r| count(r, a.get(1))).sum();
        expect(all == a.n(2), || {
            format!("{:?} was given {all} times, not {}", a.get(1), a.n(2))
        })
    });
    // Stopped just after a message: the program holds it (steer, in the conversation) or does not (read after a tool).
    sentence(
        t,
        r#"Alice's own worker @Q, whose agent has been given @Q"#,
        |w, a| {
            w.cur = a.get(1).to_string();
            own_in_turn(w, a.get(1), "check the tests")
        },
    );
    sentence(
        t,
        r#"no turn has begun on it, and the conversation (holds it|does not hold it)"#,
        |w, a| {
            let name = w.cur.clone();
            let text = "now the docs";
            if a.get(1) == "does not hold it" {
                // A tool runs: the steer waits for it to end, and is not in the conversation.
                order(w, &name, json!({"op":"command","name":"build","tool":true}))?;
                w.wait_event(&name, "command-started", 1)?;
            }
            let before = w.agent(&name).events_of("received").len();
            send(w, &name, "steer", text)?;
            w.wait_event(&name, "received", before + 1).map(|_| ())
        },
    );
    sentence(t, r#"Alice stops @Q, and then resumes it"#, |w, a| {
        let name = a.get(1).to_string();
        w.cmd(&format!("ctxloom worker stop {name}"))?;
        waits_until_stopped(w, &name)?;
        super::when::resume(w, &name)
    });
    // A typed clear with a message in the program's queue.
    sentence(
        t,
        r#"Alice's own worker @Q, whose program holds @Q for after its turn"#,
        |w, a| {
            let name = a.get(1).to_string();
            let clause = facts::parse(&format!("Alice's own worker \"{name}\" that is idle"))?;
            facts::realize(w, &clause)?;
            w.cur = name.clone();
            let moment = crate::driver::layout::moments::handover_before_write();
            w.d.moments
                .hold(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            w.armed.push(moment.clone());
            send(w, &name, "wake", a.get(2))?;
            w.d.wait_held(&moment, 1)?;
            holds(w, &name, true)?;
            let began = w.agent(&name).events_of("turn-begun").len();
            types(w, &name, "check the tests")?;
            w.wait_event(&name, "turn-begun", began + 1)?;
            w.d.moments
                .release(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            let text = a.get(2).to_string();
            w.wait_agent(&name, "have the wake in its queue", move |ev| {
                ev.iter().any(|e| {
                    e["ev"] == "received"
                        && e["text"]
                            .as_str()
                            .is_some_and(|t| t.contains(text.as_str()))
                })
            })
            .map(|_| ())
            .map_err(|f| wrong(format!("{f}; it said: {}", seen(w, &name))))
        },
    );
    sentence(
        t,
        r#"its agent begins a turn on @Q in the new conversation, before ctxloom gives it anything there"#,
        |w, a| {
            let name = w.cur.clone();
            let text = a.get(1).to_string();
            w.wait_agent(&name, "begin the turn in the new conversation", move |ev| {
                let cleared = ev.iter().rposition(|e| e["ev"] == "cleared");
                cleared.is_some_and(|at| {
                    ev[at..]
                        .iter()
                        .any(|e| e["ev"] == "turn-begun" && e["texts"].to_string().contains(&text))
                })
            })
            .map(|_| ())
        },
    );
    sentence(t, r#"the agent received @Q once in all"#, |w, a| {
        let name = w.cur.clone();
        w.settle();
        let all: usize = w.runs_of(&name).iter().map(|r| count(r, a.get(1))).sum();
        expect(all == 1, || {
            format!("{:?} was received {all} times in all", a.get(1))
        })
    });
    // A worker that goes on: what it is given is its role as it is now, and its model and effort as they were when it was opened.
    sentence(
        t,
        r#"a worker in the role @Q, opened with the model @Q and the effort @Q"#,
        |w, a| {
            let role = a.get(1).to_string();
            let spec = w.role(&role);
            spec.model = a.get(2).to_owned();
            spec.effort = Some(a.get(3).to_owned());
            spec.permissions = Some(json!({"deny": ["Bash(rm:*)"]}));
            w.d.write_files();
            w.start_own("amber-quiet-heron", &role)?;
            w.cur = "amber-quiet-heron".to_owned();
            Ok(())
        },
    );
    sentence(
        t,
        r#"the role is then edited to give the model @Q, the effort @Q and one more permission to deny"#,
        |w, a| {
            let role = w
                .workers
                .get(&w.cur)
                .map(|s| s.role.clone())
                .unwrap_or_default();
            let spec = w.role(&role);
            spec.model = a.get(1).to_owned();
            spec.effort = Some(a.get(2).to_owned());
            spec.permissions = Some(json!({"deny": ["Bash(rm:*)", ADDED]}));
            w.d.write_files();
            Ok(())
        },
    );
    sentence(t, r#"the worker is resumed"#, |w, _| {
        let name = w.cur.clone();
        w.cmd(&format!("ctxloom worker stop {name}"))?;
        waits_until_stopped(w, &name)?;
        super::when::resume(w, &name)
    });
    sentence(
        t,
        r#"its agent has the model @Q and the effort @Q"#,
        |w, a| {
            let name = w.cur.clone();
            let run = last_run(w, &name)?;
            let arg = |flag: &str, value: &str| {
                run.args
                    .windows(2)
                    .any(|pair| pair[0] == flag && pair[1] == value)
            };
            expect(arg("--model", a.get(1)), || {
                format!("the agent was started with {:?}", run.args)
            })?;
            expect(arg("--effort", a.get(2)), || {
                format!("the agent was started with {:?}", run.args)
            })
        },
    );
    sentence(
        t,
        r#"its agent has the permission that was added"#,
        |w, _| {
            let name = w.cur.clone();
            let start = w
                .agent(&name)
                .events_of("start")
                .last()
                .cloned()
                .ok_or_else(|| wrong("no agent was started"))?;
            let denied = start["home_settings"]["permissions"]["deny"].to_string();
            expect(denied.contains(ADDED), || {
                format!("the permissions were: {denied}")
            })
        },
    );
    // Guidance that changed, and a clear that is typed with no daemon.
    sentence(
        t,
        r#"Alice's own worker @Q whose guidance @Q has changed since its agent was started"#,
        |w, a| {
            let name = a.get(1).to_string();
            w.role("developer").guidance = vec![OLD.to_owned()];
            w.d.write_files();
            w.start_own(&name, "developer")?;
            w.cur = name;
            w.role("developer").guidance = vec![NEW.to_owned()];
            w.d.write_files();
            Ok(())
        },
    );
    sentence(
        t,
        r#"its agent was told of that before the clear"#,
        |w, _| {
            let name = w.cur.clone();
            let before = w.agent(&name).events_of("hooked").len();
            order(
                w,
                &name,
                json!({"op":"hook","event":"UserPromptSubmit","payload":{}}),
            )?;
            w.wait_event(&name, "hooked", before + 1)?;
            let told = given_by_hooks_since_the_last_clear(w, &name);
            expect(told.iter().any(|t| t.contains(NEW)), || {
                format!("it was told {told:?}")
            })
        },
    );
    sentence(
        t,
        r#"Alice types her program's own clear in her terminal, and the daemon cannot be reached"#,
        |w, _| {
            let name = w.cur.clone();
            daemon_cannot_be_reached(w)?;
            types(w, &name, "/clear")?;
            w.wait_event(&name, "cleared", 1).map(|_| ())
        },
    );
    sentence(t, r#"Alice types @Q"#, |w, a| {
        let name = w.cur.clone();
        let after = given_by_hooks_since_the_last_clear(w, &name).len();
        types(w, &name, a.get(1))?;
        waits_for_a_gift(w, &name, after)
    });
    sentence(
        t,
        r#"with it the agent was told the new text of @Q once"#,
        |w, _| {
            let name = w.cur.clone();
            w.settle();
            let told = given_by_hooks_since_the_last_clear(w, &name);
            let new = told.iter().filter(|t| t.contains(NEW)).count();
            expect(new == 1, || {
                format!("since the clear it was told the new text {new} times: {told:?}")
            })
        },
    );
}
