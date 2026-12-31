#![allow(
    clippy::too_many_lines,
    reason = "a table of sentences is a flat list, each a line or a few"
)]

//! The sentences of the groups beyond the first set: crashes, stops, the daemon away, roles and what an agent holds.

use cucumber::codegen::Regex;
use serde_json::{json, Value};

use super::{sentence, sentence_checked, Sentence};
use crate::driver::layout::{moments, parse_duration, time_key};
use crate::reasons::{expect, no_daemon, wrong, Check, Failure, Why};
use crate::world::{Run, World};

const DEFAULT_LONGEST_WAIT: u64 = 300;
const DEFAULT_GIVE_UP: u64 = 86_400;

/// The keys of the runs of `worker`, as the daemon's records of them hold them.
fn keys_of(dir: &std::path::Path, worker: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| std::fs::read(entry.path()).ok())
        .filter_map(|bytes| runner_wire::DoorRecord::decode(&bytes))
        .filter(|record| record.worker == worker)
        .map(|record| record.key.to_text().to_string())
        .collect()
}

/// A file under `dir`, at any depth, that holds `key`.
fn file_holding(dir: &std::path::Path, key: &str) -> Option<std::path::PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = file_holding(&path, key) {
                return Some(found);
            }
        } else if std::fs::read(&path).is_ok_and(|b| String::from_utf8_lossy(&b).contains(key)) {
            return Some(path);
        }
    }
    None
}

fn secs(n: u64) -> std::time::Duration {
    std::time::Duration::from_secs(n)
}

fn send(world: &mut World, to: &str, way: &str, text: &str) -> Check {
    world.cmd(&format!("ctxloom worker send {to} {way} \"{text}\""))
}

/// A worker of Alice's that is not the orchestrator of `of`, whose agent sends a message to `to`.
fn send_by_other(world: &mut World, to: &str, text: &str) -> Check {
    let other = "plain-copper-owl".to_string();
    if !world.workers.contains_key(&other) {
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
/// One piece of a chain: its words, and what it does to the worker with the text it names.
type Part = (&'static str, fn(&mut World, &str, &str) -> Check);

fn not_taken(world: &mut World, text: &str) -> Check {
    let name = world.cur.clone();
    let parts: [Part; 7] = [
        (r#"^"([^"]*)" is sent( and waits)?$"#, |w, n, t| {
            send(w, n, "wake", t)
        }),
        (r"^the child is stopped$", |w, n, _| {
            w.cmd(&format!("ctxloom worker stop {n}"))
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
            r#"^"([^"]*)" is sent by a worker that is not its orchestrator$"#,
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
    for worker in world.workers.keys().cloned().collect::<Vec<_>>() {
        World::signal(&world.runner_of(&worker), libc::SIGCONT);
    }
    Ok(())
}

/// What the orchestrator of the worker that claimed another's name was given from `claimed`: nothing. The check proves that the channel
/// works first: the same worker sends one message honestly afterwards, and it arrives with its own name on it. A message that was
/// lost, or that arrives with no sender, would make "none from `claimed`" true of any program.
fn no_message_from(world: &mut World, claimed: &str) -> Check {
    let forger = world
        .forger
        .clone()
        .ok_or_else(|| wrong("no agent claimed to be another"))?;
    let orchestrator = world
        .workers
        .get(&forger)
        .and_then(|s| s.orchestrator.clone())
        .ok_or_else(|| wrong("a child with an orchestrator is meant"))?;
    let marker = "the channel works";
    world
        .agent(&forger)
        .order(&json!({"op":"mcp","server":"","tool":"message_send","args":{"to":orchestrator,"text":marker,"way":"wake"},"label":"marker"}))
        .map_err(|e| wrong(e.to_string()))?;
    world.wait_agent(
        &orchestrator,
        "be given the message that proves the channel",
        move |ev| {
            ev.iter().any(|e| {
                e["ev"] == "received" && e["text"].as_str().is_some_and(|t| t.contains(marker))
            })
        },
    )?;
    let given: Vec<_> = world
        .runs_of(&orchestrator)
        .into_iter()
        .flat_map(|r| r.messages)
        .collect();
    let proof = given
        .iter()
        .find(|m| m.body == marker)
        .ok_or_else(|| wrong("the message that proves the channel was not given"))?;
    expect(proof.from.as_deref() == Some(forger.as_str()), || {
        format!("a message of {forger} arrives as from {:?}", proof.from)
    })?;
    expect(
        !given.iter().any(|m| m.from.as_deref() == Some(claimed)),
        || format!("a message arrived as from {claimed}: {given:?}"),
    )
}

/// The newest agent of the worker in question was started with everything its role decides, and with nothing of another role: the
/// program, the model, the permissions and the guidance. Each is compared to the role's own and refused for another's, so that a
/// worker started in the wrong role (the default) is told from one in the right.
fn runs_as_role(world: &World, name: &str) -> Check {
    let role = world
        .d
        .roles
        .iter()
        .find(|r| r.name == name)
        .cloned()
        .ok_or_else(|| wrong("no such role"))?;
    let others: Vec<_> = world.d.roles.iter().filter(|r| r.name != name).collect();
    let run = runs_of_cur(world)
        .last()
        .cloned()
        .ok_or_else(|| wrong("no agent was started"))?;
    let start = world
        .agent(&world.cur.clone())
        .events_of("start")
        .last()
        .cloned()
        .unwrap_or_default();
    // The program is `claude` for every role of `agents:`, found by the path of the test home: what tells the roles apart is the model, the
    // permissions and the guidance below. [inferred]
    expect(
        run.args
            .windows(2)
            .any(|p| p[0] == "--model" && p[1] == role.model),
        || format!("the model was not {}: {:?}", role.model, run.args),
    )?;
    if let Some(permissions) = &role.permissions {
        // The role's permissions are in the settings of the program's own home (its configuration folder), where the adapter puts them; the
        // file named on the command line is ctxloom's hooks.
        let given = &start["home_settings"]["permissions"];
        let holds = |key: &str| {
            permissions[key]
                .as_array()
                .into_iter()
                .flatten()
                .all(|p| given[key].as_array().is_some_and(|g| g.contains(p)))
        };
        expect(
            ["allow", "deny", "ask"].into_iter().all(holds)
                && (permissions["defaultMode"].is_null()
                    || given["defaultMode"] == permissions["defaultMode"]),
            || format!("the permissions were not those of {}: {given}", role.name),
        )?;
    }
    expect(!role.guidance.is_empty(), || {
        format!(
            "the role {} has no guidance of its own, so none could tell it apart",
            role.name
        )
    })?;
    for g in &role.guidance {
        expect(run.guidance.iter().any(|h| h.contains(g)), || {
            format!(
                "the guidance was not that of {}: {:?}",
                role.name, run.guidance
            )
        })?;
    }
    for other in others {
        for g in &other.guidance {
            expect(!run.guidance.iter().any(|h| h.contains(g)), || {
                format!(
                    "the guidance of {} is the guidance of {}",
                    role.name, other.name
                )
            })?;
        }
        if other.permissions.is_some() && other.permissions == role.permissions {
            return Err(wrong(
                "two roles with the same permissions: nothing tells them apart",
            ));
        }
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
    sentence(t, r"that time comes", |w, _| lift_comes(w, 0));
    sentence(
        t,
        r"its agent, which does not wait out a usage limit, reaches one, and the time at which it lifts passes",
        |w, _| {
            let name = w.cur.clone();
            crate::sentences::agents::run(
                w,
                &name,
                &[crate::sentences::agents::Action::Limit { named: true }],
            )?;
            lift_comes(w, 0)
        },
    );
}

/// The time that the provider named comes, `before` seconds short of it, on ctxloom's clock.
pub fn lift_comes(world: &mut World, before: u64) -> Check {
    lift_comes_by(world, before, true)
}

/// As [`lift_comes`]; `recorded` is whether the program has an alarm for the lift (a worker that was stopped has none).
pub fn lift_comes_by(world: &mut World, before: u64, recorded: bool) -> Check {
    let at = world
        .limit_lifts_at
        .ok_or_else(|| wrong("the provider named no time"))?;
    let by = at.saturating_sub(world.now_secs()).saturating_sub(before);
    if recorded {
        world.pass_asleep(secs(by))
    } else {
        world.pass(secs(by))
    }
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
                    w.d.terminal(&["worker".into(), "resume".into(), a.get(1).into()])?;
                w.extra_terminals.push(terminal);
            }
            w.d.assert_something_runs("two resumes to reach their moment")?;
            w.d.wait_held(&moment, 2)
        },
    );
    sentence(
        t,
        r"the daemon is frozen, so that nothing can reach it",
        |w, _| {
            let daemons: Vec<u32> = w.d.daemons().into_iter().map(|p| p.pid).collect();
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
        r"a daemon that speaks the same protocol can be reached again",
        |w, _| {
            let all: Vec<u32> = w.d.live().into_iter().map(|p| p.pid).collect();
            World::signal(&all, libc::SIGCONT);
            let _ = w.d.moments.release("daemon-starting");
            w.cmd("ctxloom worker list")?;
            crate::sentences::when::expect_daemon(w)
        },
    );
    sentence(
        t,
        r"the send has been made again over a new connection",
        |w, _| {
            // The cut happened where the scenario said, the command went on to succeed, and a daemon serves that was not killed.
            let cut = [
                moments::daemon_took_message(),
                moments::runner_took_message(),
            ]
            .into_iter()
            .any(|m| {
                w.armed.iter().any(|a| a == m)
                    && w.d
                        .test
                        .join("moments")
                        .join(format!("{m}.killed"))
                        .exists()
            });
            expect(cut, || {
                "no process reached the moment at which the connection was to be cut".into()
            })?;
            let ran = w.last()?.clone();
            expect(ran.succeeded(), || {
                format!("`{}` did not go on to succeed: {}", ran.line, ran.said())
            })?;
            expect(w.d.daemon_serves(), || "no daemon serves again".into())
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
        r#"(?:another worker, not its orchestrator, sends it the wake @Q)"#,
        |w, a| {
            let name = w.cur.clone();
            send_by_other(w, &name, a.get(1))
        },
    );
    sentence(t, r#""([^"]*)" waits for @Q"#, |w, a| {
        // Waiting is not a thing to see, but a thing that has not happened: the worker's agent has not received it.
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
        w.cmd(&format!("ctxloom worker stop {}", a.get(1)))
    });
    sentence(t, r#"Alice stops @Q, and its runner is let go"#, |w, a| {
        // The stop is started and not waited for: the runner that is held has recorded an end that the worker does not know, and the stop
        // ends when the runner is let go.
        w.start_cmd(&format!("ctxloom worker stop {}", a.get(1)))?;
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
            w.agent(a.get(1)).order(&json!({"op":"mcp","server":"","tool":"child_stop","args":{"child":a.get(2)},"label":"stop"})).map_err(|e| wrong(e.to_string()))?;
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
            w.resume_from_another_terminal(&name)?;
            let ran = w.last()?.clone();
            expect(!ran.succeeded(), || {
                "the resume of a worker in use was not refused".into()
            })
        },
    );
    sentence(
        t,
        r#"the daemon has exited, and nothing says it serves"#,
        |w, _| {
            // A daemon that never served has not exited: the daemon that did is gone, and nothing serves in its place.
            expect(!w.daemon_pids.is_empty(), || {
                "no daemon was seen serving, so none can have exited".into()
            })?;
            for pid in w.daemon_pids.clone() {
                expect(w.d.wait_gone(pid, crate::agent_handle::deadline()), || {
                    format!("the daemon {pid} still runs")
                })?;
            }
            expect(!w.d.daemon_serves(), || "a daemon still serves".into())
        },
    );
    sentence(
        t,
        r#"the agents of @Q and @Q (?:are running, and nothing asked them to end|have exited)"#,
        |w, a| {
            let running = a.get(0).contains("are running");
            for worker in [a.get(1), a.get(2)] {
                let run = w
                    .runs_of(worker)
                    .last()
                    .cloned()
                    .ok_or_else(|| wrong(format!("no agent of {worker} was started")))?;
                let pid = u32::try_from(run.pid).unwrap_or(0);
                let gone = w.d.wait_gone(
                    pid,
                    if running {
                        std::time::Duration::from_millis(1)
                    } else {
                        crate::agent_handle::deadline()
                    },
                );
                expect(gone != running, || {
                    format!(
                        "the agent of {worker} {}",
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
            let number = Regex::new(&format!(r"\b{}\b", a.get(1))).expect("regex");
            expect(
                number.is_match(&ran.said()) && ran.said().contains("running"),
                || {
                    format!(
                        "it does not say that {} agents are running: {}",
                        a.get(1),
                        ran.said()
                    )
                },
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
            w.cmd(&format!("ctxloom worker resume {name}"))
        },
    );
    sentence(
        t,
        r#"it has been stopped, and Alice resumes it without naming a role"#,
        |w, _| {
            let name = w.cur.clone();
            w.cmd(&format!("ctxloom worker stop {name}"))?;
            w.cmd(&format!("ctxloom worker resume {name}"))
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
    sentence(
        t,
        r#"its agent runs with the program, the model, the permissions and the guidance of @Q"#,
        |w, a| runs_as_role(w, a.get(1)),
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
            // The agent has one turn at a time: its Nth beginning is the Nth end. The turn on the task is the one whose beginning holds it.
            let events = w.agent(&name).events();
            let begun: Vec<&Value> = events.iter().filter(|e| e["ev"] == "turn-begun").collect();
            let ended: Vec<&Value> = events.iter().filter(|e| e["ev"] == "turn-ended").collect();
            let nth = begun.iter().position(|e| {
                e["texts"].as_array().is_some_and(|t| {
                    t.iter()
                        .filter_map(Value::as_str)
                        .any(|t| t.contains(a.get(1)))
                })
            });
            let how = nth
                .and_then(|n| ended.get(n))
                .and_then(|e| e["how"].as_str().map(String::from));
            let wanted_cut = a.get(0).ends_with("was cut");
            expect(
                how.as_deref()
                    .is_some_and(|h| (h == "interrupted") == wanted_cut),
                || format!("the turn on {} ended as {how:?}", a.get(1)),
            )
        },
    );
    sentence(
        t,
        r#"the turn on @Q (goes on|has ended, cut off)"#,
        |w, a| {
            let name = w.cur.clone();
            let is_cut = |ev: &[Value]| {
                ev.iter()
                    .any(|e| e["ev"] == "turn-ended" && e["how"] == "interrupted")
            };
            // A cut is waited for, since it comes of a message that is on its way; that a turn goes on cannot be.
            if a.get(2) == "has ended, cut off" {
                let _ = w.wait_agent(&name, "have its turn cut", |ev| is_cut(ev));
            }
            let cut = is_cut(&w.agent(&name).events());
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
    // What a program's own record of its conversation lets ctxloom read is the program's: the test takes the file away.
    sentence(t, r#"its conversation cannot be read"#, |w, _| {
        let name = w.cur.clone();
        let path = w
            .agent(&name)
            .events_of("conversation-file")
            .last()
            .and_then(|e| e["path"].as_str().map(std::path::PathBuf::from))
            .ok_or_else(|| wrong("the agent names no file for its conversation"))?;
        std::fs::remove_file(&path).map_err(|e| wrong(format!("{}: {e}", path.display())))
    });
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
            // The new run follows the time that was to pass, and its agent starts a moment later: it is waited for, and then a second
            // one that would be a repeat is given the time it takes to come ("once" is a claim about the end of it).
            let _ = w.agent(a.get(1)).wait("a new run's start", |events| {
                crate::world::runs_from(events).len() >= 2
            });
            w.settle();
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
                        crate::agent_handle::deadline(),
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
            // The scenario names no times; short ones keep the passing of them short. [inferred]
            let give_up = 1200;
            for (words, seconds) in [
                (
                    "the time after which a child that keeps crashing is given up",
                    give_up,
                ),
                ("the longest wait before a new start", 60),
            ] {
                let key =
                    time_key(words).ok_or_else(|| wrong(format!("no setting for: {words}")))?;
                w.set_setting(key, seconds);
            }
            // It crashes in every turn on the task, is sent the task, and is tried after each of its waits until it is given up.
            let (worker, task) = (a.get(1).to_string(), a.get(2).to_string());
            w.plan(&worker)["crashes_in_turn"] = json!(true);
            w.agent(&worker)
                .configure(&w.plan(&worker).clone())
                .map_err(|e| wrong(e.to_string()))?;
            // The agent that runs was started before, with its plan as it was: it is ended, and the next run's agent is the one that
            // crashes. An idle child is not started again by its end (WORKER-LOST), but by the message that follows.
            if let Some(run) = w.runs_of(&worker).last() {
                let pid = u32::try_from(run.pid).unwrap_or(0);
                World::signal(&[run.pid.try_into().unwrap_or(0)], libc::SIGKILL);
                let _ = w.d.wait_gone(pid, w.exit_wait);
            }
            w.cmd(&format!("ctxloom worker send {worker} wake \"{task}\""))?;
            w.pass_each_wait(&worker, secs(give_up + 1))?;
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
            let name = w.cur.clone();
            w.pass_each_wait(&name, secs(total))?;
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

/// What was said to whoever asked for the run that was refused: on the terminal, or to the agent whose tool asked.
fn said_at_refusal(w: &mut World) -> String {
    // A launch by an agent's tool says its refusal in the tool's answer, whatever terminals the scenario has.
    if let Some(answer) = &w.last_launch {
        return [answer["text"].as_str(), answer["error"].as_str()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n");
    }
    if let Some(terminal) = w.workers.values().find_map(|s| s.terminal.as_ref()) {
        terminal.screen()
    } else {
        let answered = w.agent(&w.cur.clone()).events_of("mcp-answered");
        answered
            .iter()
            .filter_map(|e| {
                e["text"]
                    .as_str()
                    .or_else(|| e["error"].as_str())
                    .map(String::from)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn refusals(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"it is refused, saying that the role @Q has to name the host or a container"#,
        |w, a| {
            let said = said_at_refusal(w);
            expect(
                [a.get(1), "host", "container"]
                    .iter()
                    .all(|word| said.contains(word)),
                || format!("the refusal did not name the role and both places: {said:?}"),
            )
        },
    );
    sentence(
        t,
        r#"it is refused, saying that the role @Q needs a container and none can be had"#,
        |w, a| {
            let said = said_at_refusal(w);
            expect(
                said.contains(a.get(1)) && said.contains("container"),
                || format!("the refusal did not name the role and the container: {said:?}"),
            )
        },
    );
    sentence(t, r#"no agent was started"#, |w, _| {
        let started: usize = w.workers.keys().map(|s| w.runs_of(s).len()).sum();
        expect(started == w.runs_before, || {
            format!("{} agents were started", started - w.runs_before)
        })
    });
    sentence(
        t,
        r#"no message from @Q reaches their orchestrator"#,
        |w, a| no_message_from(w, a.get(1)),
    );
    sentence(t, r#"no (new )?run of @Q was started"#, |w, a| {
        let n = w.runs_of(a.get(2)).len();
        // "no new run" has the first run behind it: a worker that never started proves nothing.
        expect(n == usize::from(!a.get(1).is_empty()), || {
            format!("{n} runs of {} were started", a.get(2))
        })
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
            // The key is the run's: the daemon writes it into the run's record, for the runner alone, where the runner's talk to the
            // daemon begins. What the agent was given is what it recorded at its start (its arguments and its environment) and what its
            // home holds.
            let worker = w.cur.clone();
            let keys = keys_of(&w.d.data.join("daemon").join("session-doors"), &worker);
            expect(!keys.is_empty(), || {
                format!("the daemon made no key for a run of {worker}")
            })?;
            let starts = w.agent(&worker).events_of("start");
            expect(!starts.is_empty(), || "no agent was started".into())?;
            let given = serde_json::to_string(&starts).unwrap_or_default();
            // The home has files, or a key that is in none of them proves nothing.
            let home = crate::places::home_dir(w, &worker)?;
            crate::places::files_under(&home)?;
            for key in &keys {
                expect(!given.contains(key.as_str()), || {
                    "the key is in the arguments or the environment that the agent was started with"
                        .into()
                })?;
                if let Some(file) = file_holding(&home, key) {
                    return Err(wrong(format!(
                        "the key is in a file that the agent was given: {}",
                        file.display()
                    )));
                }
            }
            Ok(())
        },
    );
    sentence(
        t,
        r#"each of them does one of these, and each of these is offered:"#,
        |_, _| {
            Err(Failure::new(Why::NotBuilt, "door-proto has no service of the agent's door yet (A4): there are no calls to list"))
        },
    );
}
