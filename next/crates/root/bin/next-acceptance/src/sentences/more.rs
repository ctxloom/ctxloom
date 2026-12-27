#![allow(
    clippy::too_many_lines,
    reason = "a table of sentences is a flat list, each a line or a few"
)]

//! The sentences of the groups beyond the first set: crashes, stops, the daemon away, roles and what an agent holds.

use cucumber::codegen::Regex;
use serde_json::json;

use super::{sentence, sentence_checked, Sentence};
use crate::driver::layout::{moments, parse_duration, time_key};
use crate::reasons::{expect, no_daemon, wrong, Check, Failure, Why};
use crate::world::{Run, World};

const DEFAULT_LONGEST_WAIT: u64 = 300;
const DEFAULT_GIVE_UP: u64 = 86_400;

fn setting_seconds(world: &World, words: &str, default: u64) -> u64 {
    time_key(words)
        .and_then(|k| world.d.settings.get(k))
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn secs(n: u64) -> std::time::Duration {
    std::time::Duration::from_secs(n)
}

fn send(world: &mut World, to: &str, way: &str, text: &str) -> Check {
    world.cmd(&format!("ctxloom seat send --seat {to} {way} \"{text}\""))
}

/// A seat of Alice's that is not the orchestrator of `of`, whose agent sends a message to `to`.
fn send_by_other(world: &mut World, to: &str, text: &str) -> Check {
    let other = "plain-copper-owl".to_string();
    if !world.seats.contains_key(&other) {
        world.start_own(&other, "developer")?;
    }
    world.agent(&other).order(&json!({"op":"mcp","server":"","tool":"message_send","args":{"to":to,"text":text,"way":"wake"},"label":"other"})).map_err(|e| wrong(e.to_string()))?;
    world
        .wait_agent(&other, "have the answer to message_send", |ev| {
            ev.iter()
                .any(|e| e["ev"] == "mcp-answered" && e["label"] == "other")
        })
        .map(|_| ())
}

/// What the last agent did not take, as the scenario says it in a chain: "x" is sent and waits, the child is stopped, ...
/// One piece of a chain: its words, and what it does to the seat with the text it names.
type Part = (&'static str, fn(&mut World, &str, &str) -> Check);

fn not_taken(world: &mut World, text: &str) -> Check {
    let name = world.cur.clone();
    let parts: [Part; 7] = [
        (r#"^"([^"]*)" is sent( and waits)?$"#, |w, n, t| {
            send(w, n, "wake", t)
        }),
        (r"^the child is stopped$", |w, n, _| {
            w.cmd(&format!("ctxloom seat stop {n}"))
        }),
        (r"^its agent exits by itself$", |w, n, _| {
            crate::sentences::agents::run(w, n, &[crate::sentences::agents::Action::Exit(0)])
        }),
        (r"^its agent is let go and ends its turn$", |w, n, _| {
            crate::sentences::agents::run(w, n, &[crate::sentences::agents::Action::End])
        }),
        (r#"^refuses "([^"]*)"$"#, |w, n, t| {
            w.agent(n)
                .order(&json!({"op":"refuse","on":true}))
                .map_err(|e| wrong(e.to_string()))?;
            let before = w.agent(n).events_of("refused").len();
            send(w, n, "wake", t)?;
            w.wait_event(n, "refused", before + 1).map(|_| ())
        }),
        (
            r#"^"([^"]*)" is sent by a seat that is not its orchestrator$"#,
            |w, n, t| send_by_other(w, n, t),
        ),
        (
            r#"^its agent says that it holds "([^"]*)" for after its turn$"#,
            |w, _, _| {
                w.undecided("how an agent that takes a message and holds it for after its turn differs, to the program, from one that has not taken it")
            },
        ),
    ];
    for piece in chain_pieces(text) {
        let mut done = false;
        for (pattern, run) in &parts {
            let re = Regex::new(pattern).expect("regex");
            if let Some(found) = re.captures(&piece) {
                let quoted = found.get(1).map_or("", |m| m.as_str()).to_string();
                run(world, &name, &quoted)?;
                done = true;
                break;
            }
        }
        if !done {
            return Err(Failure::new(
                Why::NoStep,
                format!("no step for `{piece}` in: {text}"),
            ));
        }
    }
    Ok(())
}

fn chain_pieces(text: &str) -> Vec<String> {
    let pieces: Vec<String> = text
        .replace(", and then ", ", then ")
        .replace(" and then ", ", then ")
        .replace(", then ", "\u{1}")
        .replace(", and ", "\u{1}")
        .replace(", ", "\u{1}")
        .split('\u{1}')
        .map(|p| {
            p.trim()
                .trim_start_matches("then ")
                .trim_start_matches("and ")
                .trim()
                .to_string()
        })
        .collect();
    pieces
}

fn release_everything(world: &mut World) -> Check {
    for moment in world.armed.clone() {
        let _ = world.d.moments.release(&moment);
    }
    for seat in world.seats.keys().cloned().collect::<Vec<_>>() {
        World::signal(&world.runner_of(&seat), libc::SIGCONT);
    }
    Ok(())
}

fn runs_of_cur(world: &World) -> Vec<Run> {
    world.runs_of(&world.cur.clone())
}

pub fn add(t: &mut Vec<Sentence>) {
    time(t);
    holds(t);
    chains(t);
    stops(t);
    roles(t);
    looks(t);
    crashes(t);
    refusals(t);
}

fn time(t: &mut Vec<Sentence>) {
    sentence(t, r"(\d+ \w+) pass on ctxloom's clock", |w, a| {
        w.pass(parse_duration(a.get(1)).ok_or_else(|| wrong("not a time"))?)
    });
    sentence(t, r"that wait passes on ctxloom's clock", |w, _| {
        w.pass(secs(DEFAULT_LONGEST_WAIT + 1))
    });
    sentence(t, r"that time comes", |w, _| {
        w.undecided("the time at which a usage limit lifts, as the provider names it (group G5)")
    });
    sentence(
        t,
        r"its agent, which does not wait out a usage limit, reaches one, and the time at which it lifts passes",
        |w, _| {
            w.undecided("a usage limit with the time named, reached by an agent that does not wait (group G5)")
        },
    );
}

fn holds(t: &mut Vec<Sentence>) {
    sentence(t, r"all that was held is let go", |w, _| {
        release_everything(w)
    });
    sentence(t, r"its runner is let go", |w, _| release_everything(w));
    sentence(t, r"both are let go", |w, _| release_everything(w));
    sentence(
        t,
        r"two terminals that resume @Q are both held just before their agent is started",
        |w, a| {
            let moment = moments::resume_before_start(a.get(1));
            w.d.moments
                .hold(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            w.armed.push(moment.clone());
            for _ in 0..2 {
                let terminal =
                    w.d.terminal(&["seat".into(), "resume".into(), a.get(1).into()])?;
                w.extra_terminals.push(terminal);
            }
            w.d.assert_something_runs("two resumes to reach their moment")?;
            w.d.moments
                .wait_held(&moment, 2)
                .map_err(|e| wrong(e.to_string()))
        },
    );
    sentence(
        t,
        r"the daemon is frozen, so that nothing can reach it",
        |w, _| {
            let daemons: Vec<u32> = w.d.runs("daemon").into_iter().map(|p| p.pid).collect();
            if daemons.is_empty() {
                return Err(no_daemon(
                    "no `ctxloom-next daemon` runs, so there is none to freeze",
                ));
            }
            World::signal(&daemons, libc::SIGSTOP);
            Ok(())
        },
    );
    sentence(
        t,
        r"the bus and a daemon that speaks the same protocol can be reached again",
        |w, _| {
            let all: Vec<u32> = w.d.live().into_iter().map(|p| p.pid).collect();
            World::signal(&all, libc::SIGCONT);
            w.cmd("ctxloom seat list")?;
            crate::sentences::when::expect_daemon(w)
        },
    );
    sentence(
        t,
        r"the send has been made again over a new connection",
        |w, _| {
            w.undecided("how a test makes a send be repeated over a new connection: the command or its client retries by itself, and a test sees only one")
        },
    );
}

fn chains(t: &mut Vec<Sentence>) {
    sentence_checked(
        t,
        r#"("[^"]*" is sent and waits.*|the child is stopped, and then .*|its agent is let go and ends its turn, then refuses .*|its agent says that it holds .*|its agent exits by itself, and then .*)"#,
        |w, a| not_taken(w, a.get(1)),
        |a| {
            let text = a.get(1);
            if text.contains(" is sent") || text.contains("refuses") || text.contains("is stopped")
            {
                Ok(())
            } else {
                Err(Failure::new(Why::NoStep, format!("no step for: {text}")))
            }
        },
    );
    sentence(
        t,
        r#"(?:another seat, not its orchestrator, sends it the wake @Q)"#,
        |w, a| {
            let name = w.cur.clone();
            send_by_other(w, &name, a.get(1))
        },
    );
    sentence(t, r#""([^"]*)" waits for @Q"#, |w, a| {
        // Waiting is not a thing to see, but a thing that has not happened: the seat's agent has not received it.
        let run = w.runs_of(a.get(2)).last().cloned();
        expect(
            run.is_none_or(|r| !r.received.iter().any(|m| m == a.get(1))),
            || {
                format!(
                    "{:?} was already given to the agent of {}",
                    a.get(1),
                    a.get(2)
                )
            },
        )
    });
}

fn stops(t: &mut Vec<Sentence>) {
    sentence(t, r#"Alice has stopped @Q"#, |w, a| {
        w.cur = a.get(1).to_string();
        w.cmd(&format!("ctxloom seat stop {}", a.get(1)))
    });
    sentence(t, r#"Alice stops @Q, and its runner is let go"#, |w, a| {
        w.cmd(&format!("ctxloom seat stop {}", a.get(1)))?;
        release_everything(w)
    });
    sentence(
        t,
        r#"its agent exits with code 0, and its runner is let go"#,
        |w, _| {
            let name = w.cur.clone();
            crate::sentences::agents::run(w, &name, &[crate::sentences::agents::Action::Exit(0)])?;
            release_everything(w)
        },
    );
    sentence(
        t,
        r#"the agent of @Q stops @Q with ctxloom's tool"#,
        |w, a| {
            // `[inferred]` The tool is `child_stop`.
            w.agent(a.get(1)).order(&json!({"op":"mcp","server":"","tool":"child_stop","args":{"seat":a.get(2)},"label":"stop"})).map_err(|e| wrong(e.to_string()))?;
            w.wait_agent(a.get(1), "have the answer to child_stop", |ev| {
                ev.iter()
                    .any(|e| e["ev"] == "mcp-answered" && e["label"] == "stop")
            })
            .map(|_| ())
        },
    );
    sentence(
        t,
        r#"Alice was refused a resume of it from another terminal"#,
        |w, _| {
            let name = w.cur.clone();
            w.cmd(&format!("ctxloom seat resume {name}"))?;
            let ran = w.last()?.clone();
            expect(!ran.succeeded(), || {
                "the resume of a seat in use was not refused".into()
            })
        },
    );
    sentence(
        t,
        r#"the daemon has exited, and nothing says it serves"#,
        |w, _| expect(!w.d.daemon_serves(), || "a daemon still serves".into()),
    );
    sentence(
        t,
        r#"the agents of @Q and @Q (?:are running, and nothing asked them to end|have exited)"#,
        |w, a| {
            let running = a.get(0).contains("are running");
            for seat in [a.get(1), a.get(2)] {
                let run = w
                    .runs_of(seat)
                    .last()
                    .cloned()
                    .ok_or_else(|| wrong(format!("no agent of {seat} was started")))?;
                let pid = u32::try_from(run.pid).unwrap_or(0);
                let gone = w.d.wait_gone(
                    pid,
                    if running {
                        std::time::Duration::from_millis(1)
                    } else {
                        crate::agent_handle::DEADLINE
                    },
                );
                expect(gone != running, || {
                    format!(
                        "the agent of {seat} {}",
                        if running { "has exited" } else { "still runs" }
                    )
                })?;
            }
            Ok(())
        },
    );
    sentence(
        t,
        r#"the output says that (\d+) agents are still running"#,
        |w, a| {
            let ran = w.said()?;
            expect(
                ran.said().contains(&format!("{} agents", a.get(1)))
                    || ran.said().contains(a.get(1)),
                || format!("it said: {}", ran.said()),
            )
        },
    );
    sentence(
        t,
        r#"no ctxloom process and no agent is running"#,
        |w, _| {
            let live = w.d.live();
            expect(live.is_empty(), || {
                format!(
                    "still running: {:?}",
                    live.iter().map(|p| p.words()).collect::<Vec<_>>()
                )
            })
        },
    );
}

fn roles(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"it has ended, and Alice resumes it without naming a role"#,
        |w, _| {
            let name = w.cur.clone();
            crate::sentences::agents::run(w, &name, &[crate::sentences::agents::Action::Exit(0)])?;
            w.cmd(&format!("ctxloom seat resume {name}"))
        },
    );
    sentence(
        t,
        r#"it has been stopped, and Alice resumes it without naming a role"#,
        |w, _| {
            let name = w.cur.clone();
            w.cmd(&format!("ctxloom seat stop {name}"))?;
            w.cmd(&format!("ctxloom seat resume {name}"))
        },
    );
    sentence(
        t,
        r#"its runner is killed outright in a turn, and it goes on by itself"#,
        |w, _| {
            let name = w.cur.clone();
            World::signal(&w.require_runner(&name)?, libc::SIGKILL);
            w.pass(secs(DEFAULT_LONGEST_WAIT + 1))
        },
    );
    sentence(t, r#"@Q is shown in the role @Q"#, |w, _| {
        w.undecided("how `seat show` / `seat list` shows a seat's role")
    });
    sentence(
        t,
        r#"its agent runs with the program, the model, the permissions and the guidance of @Q"#,
        |w, a| {
            let role =
                w.d.roles
                    .iter()
                    .find(|r| r.name == a.get(1))
                    .cloned()
                    .ok_or_else(|| wrong("no such role"))?;
            let run = runs_of_cur(w)
                .last()
                .cloned()
                .ok_or_else(|| wrong("no agent was started"))?;
            let start = w
                .agent(&w.cur.clone())
                .events_of("start")
                .last()
                .cloned()
                .unwrap_or_default();
            expect(
                start["env"]["STAND_IN_PROGRAM"] == role.name.as_str(),
                || {
                    format!(
                        "the program was not that of {}: {}",
                        role.name, start["env"]["STAND_IN_PROGRAM"]
                    )
                },
            )?;
            expect(
                run.args
                    .windows(2)
                    .any(|p| p[0] == "--model" && p[1] == role.model),
                || format!("the model was not {}: {:?}", role.model, run.args),
            )?;
            expect(
                role.guidance
                    .iter()
                    .all(|g| run.guidance.iter().any(|h| h.contains(g))),
                || {
                    format!(
                        "the guidance was not that of {}: {:?}",
                        role.name, run.guidance
                    )
                },
            )
        },
    );
    sentence(t, r#"the output says that @Q has the role @Q"#, |w, _| {
        w.undecided("how a refused resume says which role the seat has")
    });
    sentence(
        t,
        r#"the output says since when its agent has been running, as its record has it, and that it was started (.*)"#,
        |w, _| {
            w.undecided(
                "how a refusal of a resume says since when the agent runs and how it was started",
            )
        },
    );
    sentence(
        t,
        r#"the agent of @Q has been started (\d+) times?, and is still (held in a turn|idle)"#,
        |w, a| {
            let runs = w.runs_of(a.get(1));
            expect(runs.len() == a.n(2), || {
                format!("the agent of {} was started {} times", a.get(1), runs.len())
            })?;
            let ev = w.agent(a.get(1)).events();
            let begun = ev.iter().filter(|e| e["ev"] == "turn-begun").count();
            let ended = ev.iter().filter(|e| e["ev"] == "turn-ended").count();
            let in_turn = begun > ended;
            expect(in_turn == (a.get(3) == "held in a turn"), || {
                format!(
                    "the agent is {}",
                    if in_turn { "in a turn" } else { "idle" }
                )
            })
        },
    );
    sentence(
        t,
        r#"the agent of @Q goes on in the same conversation"#,
        |w, a| {
            let runs = w.runs_of(a.get(1));
            let new = runs.last().ok_or_else(|| wrong("no agent was started"))?;
            expect(
                runs.len() >= 2 && new.args.iter().any(|x| x == "--resume"),
                || format!("the new agent's arguments: {:?}", new.args),
            )
        },
    );
}

fn looks(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"its turn on @Q (?:was not cut|ended by itself|was cut|was ended when the command had ended)"#,
        |w, a| {
            let name = w.cur.clone();
            let ev = w.agent(&name).events_of("turn-ended");
            let how = ev
                .last()
                .and_then(|e| e["how"].as_str().map(String::from))
                .unwrap_or_default();
            let wanted_cut = a.get(0).ends_with("was cut");
            expect(
                (how == "interrupted") == wanted_cut && !ev.is_empty(),
                || format!("the turn on {} ended as {how:?}", a.get(1)),
            )
        },
    );
    sentence(
        t,
        r#"the turn on @Q (goes on|has ended, cut off)"#,
        |w, a| {
            let name = w.cur.clone();
            let ev = w.agent(&name).events();
            let cut = ev
                .iter()
                .any(|e| e["ev"] == "turn-ended" && e["how"] == "interrupted");
            expect(cut == (a.get(2) == "has ended, cut off"), || {
                format!("the turn {}", if cut { "was cut" } else { "goes on" })
            })
        },
    );
    sentence(
        t,
        r#"that command is let finish, if it still runs, and the agent is let go"#,
        |w, _| {
            let name = w.cur.clone();
            let agent = w.agent(&name);
            if let Some(command) = agent
                .events_of("command-started")
                .last()
                .and_then(|e| e["name"].as_str().map(String::from))
            {
                let _ = agent.release_command(&command);
            }
            crate::sentences::agents::run(w, &name, &[crate::sentences::agents::Action::End])
                .or_else(|f| if f.why == Why::Wrong { Ok(()) } else { Err(f) })
        },
    );
    sentence(
        t,
        r#"the agent of the new run was given no other message"#,
        |w, _| {
            let run = runs_of_cur(w)
                .last()
                .cloned()
                .ok_or_else(|| wrong("no agent was started"))?;
            expect(run.received.len() == w.expected_messages, || {
                format!("it was given {:?}", run.received)
            })
        },
    );
    sentence(
        t,
        r#"a new run of @Q was started in the same conversation, once"#,
        |w, a| {
            let runs = w.runs_of(a.get(1));
            expect(
                runs.len() == 2 && runs[1].args.iter().any(|x| x == "--resume"),
                || {
                    format!(
                        "{} runs; the arguments of the last: {:?}",
                        runs.len(),
                        runs.last().map(|r| &r.args)
                    )
                },
            )
        },
    );
    sentence(t, r#"the new run of @Q has not ended"#, |w, _| {
        w.undecided("how a run's end is shown (`seat show`, the lists)")
    });
    sentence(t, r#"@Q goes on in a new run"#, |w, a| {
        w.pass(secs(DEFAULT_LONGEST_WAIT + 1))?;
        let n = w.runs_of(a.get(1)).len();
        w.wait_event(a.get(1), "start", n + 1).map(|_| ())
    });
    sentence(
        t,
        r#"a hook of that run reports that a turn has begun"#,
        |w, _| {
            w.undecided("how a late hook report of an ended run is made: the hook client needs that run's key, which a test cannot hold")
        },
    );
    sentence(
        t,
        r#"its old agent has exited, and no new agent of @Q was started"#,
        |w, a| {
            let runs = w.runs_of(a.get(1));
            let first = runs.first().ok_or_else(|| wrong("no agent was started"))?;
            expect(
                runs.len() == 1
                    && w.d.wait_gone(
                        u32::try_from(first.pid).unwrap_or(0),
                        crate::agent_handle::DEADLINE,
                    ),
                || format!("{} agents were started, or the old one runs", runs.len()),
            )
        },
    );
    sentence(
        t,
        r#"the old agent and that command had exited before the new agent was started"#,
        |w, _| {
            let name = w.cur.clone();
            let ev = w.agent(&name).events();
            let pids: Vec<u64> = ev
                .iter()
                .filter(|e| e["ev"] == "start")
                .filter_map(|e| e["pid"].as_u64())
                .collect();
            let (old, new) = match pids.as_slice() {
                [.., old, new] => (*old, *new),
                _ => return Err(wrong("two agents were not started")),
            };
            let old_gone = !w.d.is_alive(u32::try_from(old).unwrap_or(0));
            let commands_gone = ev
                .iter()
                .filter(|e| e["pid"] == old && e["ev"] == "command-started")
                .all(|e| {
                    !w.d.is_alive(
                        e["command_pid"]
                            .as_u64()
                            .and_then(|p| u32::try_from(p).ok())
                            .unwrap_or(0),
                    )
                });
            let _ = new;
            expect(old_gone && commands_gone, || {
                "the old agent or its command still runs, or ended after the new one began (the order of exit and start is not told by the stand-in's events)".into()
            })
        },
    );
    sentence(t, r#"its agent still asks on its screen"#, |w, _| {
        let name = w.cur.clone();
        let ev = w.agent(&name).events();
        expect(
            ev.iter().any(|e| e["ev"] == "screen-ask")
                && !ev.iter().any(|e| e["ev"] == "screen-ask-answered"),
            || "the ask on the screen was answered or never asked".into(),
        )
    });
}

fn crashes(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"@Q was given up while it crashed on @Q, and would not crash now"#,
        |w, a| {
            w.cur = a.get(1).to_string();
            let give_up = setting_seconds(
                w,
                "the time after which a child that keeps crashing is given up",
                DEFAULT_GIVE_UP,
            );
            let wait = setting_seconds(
                w,
                "the longest wait before a new start",
                DEFAULT_LONGEST_WAIT,
            );
            let mut passed = 0;
            while passed <= give_up {
                w.pass(secs(wait))?;
                passed += wait;
            }
            w.plan(a.get(1))["crashes_in_turn"] = json!(false);
            w.agent(a.get(1))
                .configure(&w.plan(a.get(1)).clone())
                .map_err(|e| wrong(e.to_string()))
        },
    );
    sentence(
        t,
        r"the clock passes each wait in turn until just before (\d+ \w+) after the first crash",
        |w, a| {
            let total = parse_duration(a.get(1))
                .ok_or_else(|| wrong("not a time"))?
                .as_secs()
                .saturating_sub(1);
            let wait = setting_seconds(
                w,
                "the longest wait before a new start",
                DEFAULT_LONGEST_WAIT,
            );
            let mut passed = 0;
            while passed < total {
                let step = wait.min(total - passed);
                w.pass(secs(step))?;
                passed += step;
            }
            Ok(())
        },
    );
    sentence(
        t,
        r"(\d+ \w+) (?:has passed|has) since the first crash",
        |w, a| w.pass(parse_duration(a.get(1)).ok_or_else(|| wrong("not a time"))?),
    );
    sentence(
        t,
        r#"@Q was started again after each wait, and no wait was shorter than the one before it"#,
        |w, a| {
            let starts: Vec<u64> = w
                .agent(a.get(1))
                .events_of("start")
                .iter()
                .filter_map(|e| e["at"].as_u64())
                .collect();
            let waits: Vec<u64> = starts.windows(2).map(|p| p[1] - p[0]).collect();
            expect(
                starts.len() >= 3 && waits.windows(2).all(|p| p[0] <= p[1]),
                || format!("starts at {starts:?}, waits {waits:?}"),
            )
        },
    );
    sentence(
        t,
        r"the third wait was longer than the first, and none was longer than (\d+ \w+)",
        |w, a| {
            let name = w.cur.clone();
            let longest = parse_duration(a.get(1))
                .ok_or_else(|| wrong("not a time"))?
                .as_millis();
            let starts: Vec<u128> = w
                .agent(&name)
                .events_of("start")
                .iter()
                .filter_map(|e| e["at"].as_u64().map(u128::from))
                .collect();
            let waits: Vec<u128> = starts.windows(2).map(|p| p[1] - p[0]).collect();
            expect(
                waits.len() >= 3 && waits[2] > waits[0] && waits.iter().all(|x| *x <= longest),
                || format!("waits {waits:?} against the longest {longest}"),
            )
        },
    );
    sentence(t, r#"@Q was not started after it was given up"#, |w, a| {
        let n = w.runs_of(a.get(1)).len();
        w.pass(secs(DEFAULT_GIVE_UP))?;
        expect(w.runs_of(a.get(1)).len() == n, || {
            "it was started after it was given up".into()
        })
    });
}

const SHOWN: &str = "how a run, its end and its cause are shown (`seat show`, the lists)";

fn refusals(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"it is refused, saying that the role @Q needs a container and none can be had"#,
        |w, a| {
            let said = if let Some(terminal) = w.seats.values().find_map(|s| s.terminal.as_ref()) {
                terminal.screen()
            } else {
                let answered = w.agent(&w.cur.clone()).events_of("mcp-answered");
                answered
                    .iter()
                    .filter_map(|e| e["text"].as_str().map(String::from))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            expect(
                said.contains(a.get(1)) && said.contains("container"),
                || format!("the refusal did not name the role and the container: {said:?}"),
            )
        },
    );
    sentence(t, r#"no agent was started"#, |w, _| {
        let started: usize = w.seats.keys().map(|s| w.runs_of(s).len()).sum();
        expect(started == w.runs_before, || {
            format!("{} agents were started", started - w.runs_before)
        })
    });
    sentence(t, r#"no ask of @Q is in Alice's inbox"#, |w, _| {
        w.undecided("what `ctxloom inbox list` shows of an entry (the form of it)")
    });
    sentence(
        t,
        r#"no message from @Q reaches their orchestrator"#,
        |w, _| {
            w.undecided("how a message shows who sent it, in what the receiving agent is given: without it a forged sender cannot be told from a true one")
        },
    );
    sentence(t, r#"no (?:new )?run of @Q was started"#, |w, a| {
        let n = w.runs_of(a.get(1)).len();
        expect(n <= 1, || format!("{n} runs of {} were started", a.get(1)))
    });
    sentence(t, r#"no process was asked to end"#, |w, _| {
        w.undecided("seeing that ctxloom signalled no process: a SIGKILL leaves no trace in the process, and only the program can say what it signalled")
    });
    sentence(
        t,
        r#"(?:that hook makes its call, and repeats it|the hook gets the answer that is on record for that call|the call and its answer are on record once)"#,
        |w, _| {
            w.undecided("how a test makes a hook's call be repeated with the same call id, and how a person sees what is on record once (the hook client and the record's form)")
        },
    );
    sentence(
        t,
        r#"the agent of that run ran (on the host|in a container)"#,
        |w, a| {
            let runs = w.runs_of(&w.cur.clone());
            if a.get(1) == "in a container" {
                return w.undecided("how a test sees that an agent ran in a container (needs a container runtime on this machine: the @probe rows)");
            }
            expect(!runs.is_empty(), || "no agent was started".into())
        },
    );
    sentence(
        t,
        r#"the other terminal is told that @Q has a running agent"#,
        |w, _| {
            w.undecided(
                "what a refused resume prints on the other terminal (the form of the refusal)",
            )
        },
    );
    sentence(
        t,
        r#"neither the environment, the arguments nor the files that its agent was given hold that key"#,
        |w, _| {
            w.undecided("where the key of the runner's talk to the daemon is kept, so that a test can look for it in what the agent was given: without its value nothing can be searched for")
        },
    );
    sentence(
        t,
        r#"each of them does one of these, and each of these is offered:"#,
        |_, _| {
            Err(Failure::new(Why::NotBuilt, "door-proto has no service of the agent's door yet (A4): there are no calls to list"))
        },
    );
    sentence(
        t,
        r#"its agent has exited, and its run is shown ended once, because it was stopped"#,
        |w, _| {
            let name = w.cur.clone();
            let run = w
                .runs_of(&name)
                .last()
                .cloned()
                .ok_or_else(|| wrong("no agent was started"))?;
            expect(
                w.d.wait_gone(
                    u32::try_from(run.pid).unwrap_or(0),
                    crate::agent_handle::DEADLINE,
                ),
                || "the agent still runs".into(),
            )?;
            w.undecided(SHOWN)
        },
    );
}
