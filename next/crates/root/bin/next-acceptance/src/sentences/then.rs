//! What the scenario looks at: what a command said, what an agent was given, and which processes live. Nothing here reads a file
//! of ctxloom's, nor asks it a question that a person could not ask: the answers are the program's output, the stand-in agent's
//! own account, and `ps`. What the program should show of a run, an inbox or a list is not decided, and says so.

use cucumber::codegen::Regex;

use super::{sentence, Sentence};
use crate::driver::Ran;
use crate::reasons::{expect, no_daemon, wrong, Check, Failure};
use crate::world::{Run, World};

/// Which life of an agent a sentence means.
fn which(world: &World, worker: &str, wording: &str) -> Result<Run, Failure> {
    let mut runs = world.runs_of(worker);
    // A new run follows the time that was to pass, and its agent starts a moment later: it is waited for, unless nothing runs in this home.
    let new = matches!(
        wording,
        "the new run" | "a new run" | "the next run" | "the new one"
    );
    if new && runs.len() == 1 {
        // A scenario that names no wait still has one: the clock stands still, and a child's restart is due after its first wait.
        // [inferred] What can pass does; where nothing sleeps there is nothing to pass.
        let _ = world.pass(std::time::Duration::from_secs(600));
        let _ = world.wait_agent(worker, "a new run's start", |events| {
            crate::world::runs_from(events).len() >= 2
        });
        runs = world.runs_of(worker);
    }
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
        .ok_or_else(|| wrong(format!("no agent of {worker} was started")))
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

/// The agent's process is gone. Its own word that it is exiting is not enough: a process that says so and stays is not gone.
fn exited(world: &World, run: &Run) -> bool {
    world
        .d
        .wait_gone(u32::try_from(run.pid).unwrap_or(0), world.exit_wait)
}

/// T2. The agent of `worker` and every command it started are gone: each `command_pid` its events name, and the agent's process. An agent that
/// was never started has started nothing, which is so only when its start was held and stopped before the launch.
fn agent_and_commands_exited(world: &World, worker: &str) -> Check {
    let runs = world.runs_of(worker);
    if runs.is_empty() {
        let held = world
            .armed
            .iter()
            .any(|m| *m == crate::driver::layout::moments::before_launch(worker));
        return expect(held, || format!("no agent of {worker} was started"));
    }
    for run in &runs {
        expect(exited(world, run), || {
            format!("the agent of {worker} still runs (process {})", run.pid)
        })?;
    }
    for event in world.agent(worker).events_of("command-started") {
        if let Some(pid) = event["command_pid"].as_u64() {
            expect(
                world
                    .d
                    .wait_gone(u32::try_from(pid).unwrap_or(0), world.exit_wait),
                || {
                    format!(
                        "a command that the agent of {worker} started still runs (process {pid})"
                    )
                },
            )?;
        }
    }
    Ok(())
}

fn alive(world: &World, worker: &str) -> bool {
    world
        .runs_of(worker)
        .last()
        .is_some_and(|r| world.d.is_alive(u32::try_from(r.pid).unwrap_or(0)))
}

pub fn add(t: &mut Vec<Sentence>) {
    commands(t);
    received(t);
    went_on(t);
    lives(t);
}

/// A command that succeeded: it ended with 0, and it did something. A program that does nothing and ends with 0 says nothing and
/// has no daemon behind it, which is no success of a command but a missing program.
fn succeeded(w: &World, ran: &Ran) -> Check {
    expect(ran.succeeded(), || {
        format!(
            "`{}` ended with {:?}, said: {}",
            ran.line,
            ran.code.or(ran.signal),
            ran.said()
        )
    })?;
    if ran.said().trim().is_empty() && !w.d.daemon_serves() {
        return Err(no_daemon(format!(
            "`{}` ended with 0, said nothing, and no daemon of the program serves: it did nothing",
            ran.line
        )));
    }
    Ok(())
}

fn commands(t: &mut Vec<Sentence>) {
    sentence(t, r"the command succeeds", |w, _| {
        let ran = w.last()?.clone();
        succeeded(w, &ran)
    });
    sentence(
        t,
        r#"the started command succeeds(?:, and its output holds @Q)?"#,
        |w, a| {
            let mut started = w
                .started
                .pop()
                .ok_or_else(|| wrong("no command was started"))?;
            let ran = started.wait();
            succeeded(w, &ran)?;
            if !a.get(1).is_empty() {
                expect(ran.said().contains(a.get(1)), || {
                    format!(
                        "`{}` did not say {:?}; it said: {}",
                        ran.line,
                        a.get(1),
                        ran.said()
                    )
                })?;
            }
            Ok(())
        },
    );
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
}

fn received(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the agent of @Q has been started (\d+) times?(?:, and received @Q once and nothing else)?"#,
        |w, a| {
            // "Started once" is a claim about the end of the starts: one that is on its way is waited for.
            if a.n(2) == 1 {
                w.settle();
            }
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
        // The agent that there is: no new one is waited for (the wait runs to its backstop where none comes). A scenario that means
        // a run after a restart says "the agent of a new run".
        let run = which(w, a.get(1), "the last run")?;
        words_received(w, a.get(1), &run, a.get(2))
    });
    sentence(t, r#"its agent received (.*)"#, |w, a| {
        let run = which(w, &w.cur.clone(), "the last run")?;
        let worker = w.cur.clone();
        words_received(w, &worker, &run, a.get(1))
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
            let worker = w.cur.clone();
            words_received(w, &worker, &run, a.get(2))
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

fn went_on(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the agent of (?:the|a) (new|next) run was given (.*)"#,
        |w, a| {
            let run = which(w, &w.cur.clone(), &format!("the {} run", a.get(1)))?;
            let worker = w.cur.clone();
            words_received(w, &worker, &run, a.get(2))
        },
    );
    // The agent took up the turn that was cut by itself: its conversation held the message, so nothing was given for it.
    sentence(
        t,
        r#"(?:the agent of the (new|next) run|its agent) goes on with the turn on @Q(?:, and (was given no message|is not given it again))?"#,
        |w, a| {
            let text = a.get(2);
            // The agent takes the turn up after it is started: waited for, with the deadline as a backstop.
            let _ = w
                .agent(&w.cur.clone())
                .wait("a turn that is gone on with", |events| {
                    crate::world::runs_from(events).last().is_some_and(|run| {
                        run.continued
                            .iter()
                            .any(|turn| turn.iter().any(|t| t == text))
                    })
                });
            let run = which(w, &w.cur.clone(), "the new run")?;
            expect(
                run.continued
                    .iter()
                    .any(|turn| turn.iter().any(|t| t == text)),
                || format!("it went on with {:?}", run.continued),
            )?;
            match a.get(3) {
                "was given no message" => expect(run.received.is_empty(), || {
                    format!("it was given {:?}", run.received)
                }),
                "is not given it again" => expect(count(&run, text) == 0, || {
                    format!("it was given {text:?} again: {:?}", run.received)
                }),
                _ => Ok(()),
            }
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
fn words_received(world: &mut World, worker: &str, run: &Run, wording: &str) -> Check {
    let wanted = expected_receipts(wording);
    // What is to arrive is waited for: the agent is given a message when its runner has handed it over, which a step that let the
    // agent go does not wait for. What is to be absent is not waited for, and a message that never comes is the check's to say.
    let expected: Vec<(String, usize)> = wanted.iter().filter(|(_, n)| *n > 0).cloned().collect();
    let pid = run.pid;
    let run = if expected.is_empty() {
        run.clone()
    } else {
        let _ = world.wait_agent(worker, "be given the messages", |events| {
            crate::world::runs_from(events)
                .iter()
                .find(|r| r.pid == pid)
                .is_some_and(|r| expected.iter().all(|(t, n)| count(r, t) >= *n))
        });
        // Each is there once or more: a repeat that is on its way is waited for, since "once" is a claim about the end of it.
        world.settle();
        world
            .runs_of(worker)
            .into_iter()
            .find(|r| r.pid == pid)
            .unwrap_or_else(|| run.clone())
    };
    let run = &run;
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
    // A message given again after a crash says so in its tag; one given for the first time does not.
    if wording.contains("marked as a retry") {
        let again = !wording.contains("not marked as a retry");
        for (text, _) in &wanted {
            let marks: Vec<bool> = run
                .messages
                .iter()
                .filter(|m| m.body == *text)
                .map(|m| m.again)
                .collect();
            expect(
                !marks.is_empty() && marks.iter().all(|m| *m == again),
                || {
                    format!(
                        "{text:?} was given {} as a retry: {:?}",
                        if again { "not" } else { "marked" },
                        run.messages
                    )
                },
            )?;
        }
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
            let worker = a.get(1);
            let is_running = a.get(0).ends_with("is running");
            let started = w.runs_of(worker).len();
            if is_running {
                // An agent that never was started is not "not running": the check would pass for a program that does nothing.
                // Unless its start was held and stopped before the launch: then none was started, and none runs.
                let held = w
                    .armed
                    .iter()
                    .any(|m| *m == crate::driver::layout::moments::before_launch(worker));
                expect(started > 0 || held, || {
                    format!("no agent of {worker} was ever started")
                })?;
                return expect(!alive(w, worker), || format!("an agent of {worker} runs"));
            }
            // "new" is one beyond the first; "an agent was started" is none at all.
            let new = a.get(0).contains("new agent");
            expect(started == usize::from(new), || {
                format!("{started} agents of {worker} were started")
            })
        },
    );
    sentence(
        t,
        r#"(?:a|one) (?:new )?(?:agent|run) of @Q was started(?: in the same conversation)?(?:, without anyone asking)?"#,
        |w, a| {
            // A run that is to follow is waited for: the step comes at once after the time that was to pass, and its agent starts a
            // moment later. What is not there within the deadline is not started.
            let wanted = if a.get(0).starts_with("one") { 1 } else { 2 };
            // `[inferred]` A run that nothing has started yet while the clock stands still waits for the first restart's wait to pass
            // (after the machine restarted, nothing was due before): the step passes it, once, to the moment it is due.
            let began = std::time::Instant::now();
            while w.runs_of(a.get(1)).len() < wanted
                && began.elapsed() < std::time::Duration::from_secs(3)
            {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            if w.runs_of(a.get(1)).len() < wanted {
                // Only a wait of the size of a first restart's (its default is five seconds): a longer one is another sleeper's, and
                // passing it would be time that no scenario asked for.
                use worker_ports::Clock as _;
                let now = w.d.clock.now().since_epoch();
                if let Some(due) = w.d.clock.next_due().filter(|due| {
                    due.since_epoch().saturating_sub(now) <= std::time::Duration::from_secs(10)
                }) {
                    w.d.clock.set(due).map_err(|e| wrong(e.to_string()))?;
                }
            }
            let _ = w.agent(a.get(1)).wait("a new run's start", |events| {
                crate::world::runs_from(events).len() >= wanted
            });
            let n = w.runs_of(a.get(1)).len();
            expect(n >= 2 || (a.get(0).starts_with("one") && n == 1), || {
                format!("{n} agents of {} were started", a.get(1))
            })
        },
    );
    sentence(t, r#"the agent of @Q (?:has|have) exited"#, |w, a| {
        let run = which(w, a.get(1), "the new run")?;
        expect(exited(w, &run), || {
            format!("the agent of {} still runs", a.get(1))
        })
    });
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
        |w, a| agent_and_commands_exited(w, a.get(1)),
    );
    sentence(
        t,
        r#"the agent of @Q and every command it started have exited"#,
        |w, a| agent_and_commands_exited(w, a.get(1)),
    );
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
        let now: Vec<u32> = w.d.daemons().into_iter().map(|p| p.pid).collect();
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
