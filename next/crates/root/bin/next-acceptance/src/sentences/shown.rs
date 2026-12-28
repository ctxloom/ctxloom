//! What a person reads in the program's output: a run's end, the inbox, the lists, a refusal, the times in `config show`. Each
//! sentence asks `said` for the form and decides nothing about it.

use super::{sentence, Sentence};
use crate::driver::layout::parse_duration;
use crate::reasons::{expect, undecided, wrong, Check, Failure};
use crate::said::{self, Entry, KIND_ASK, KIND_GIVEN_UP, KIND_LOST};
use crate::world::World;

pub fn add(t: &mut Vec<Sentence>) {
    refusals(t);
    runs(t);
    inbox(t);
    lists(t);
}

/// The time at which the newest agent of `worker` began, as a list shows a time.
fn started_at(w: &World, worker: &str) -> Result<String, Failure> {
    let at = w
        .agent(worker)
        .events_of("start")
        .last()
        .and_then(|e| e["at"].as_u64())
        .ok_or_else(|| wrong(format!("no agent of {worker} was started")))?;
    Ok(said::clock_time(at / 1000))
}

fn refusals(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the output says that (.*) is (.*), by ctxloom's own choice"#,
        |w, a| {
            let ran = w.said()?;
            let seconds = parse_duration(a.get(2))
                .ok_or_else(|| wrong(format!("not a time: {}", a.get(2))))?
                .as_secs();
            said::time_is_default(ran, a.get(1), seconds)
        },
    );
    sentence(
        t,
        "the command exits with the code for a refusal",
        |w, _| said::refused(w.said()?, &[]),
    );
    sentence(
        t,
        r#"the output says since when its agent has been running, as its record has it, and that it was started (.*)"#,
        |w, a| {
            let worker = w.cur.clone();
            let ran = w.said()?.clone();
            let since = started_at(w, &worker)?;
            expect(ran.said().contains(&format!("since {since}")), || {
                format!(
                    "it does not say since {since}, when the agent began: {}",
                    ran.said()
                )
            })?;
            match a.get(1).split('"').nth(1) {
                // `as a child, by "amber-quiet-heron"`
                Some(orchestrator) => expect(
                    ran.said()
                        .contains(&format!("as a child of {orchestrator}")),
                    || {
                        format!(
                            "it does not say that it is a child of {orchestrator}: {}",
                            ran.said()
                        )
                    },
                ),
                // `in a terminal`
                None => expect(ran.said().contains("terminal"), || {
                    format!(
                        "it does not say that the worker is Alice's own, in a terminal: {}",
                        ran.said()
                    )
                }),
            }
        },
    );
    sentence(
        t,
        r#"the output names @Q as its orchestrator and @Q as its child"#,
        |w, a| names_family(w, a.get(1), a.get(2)),
    );
    sentence(t, r#"the output names @Q as its child"#, |w, a| {
        names_family(w, "", a.get(1))
    });
}

/// `worker show` of the last command names the orchestrator and the child; the list says that they are what they are called.
fn names_family(w: &mut World, orchestrator: &str, child: &str) -> Check {
    let ran = w.said()?.clone();
    let shown = ran.said();
    for name in [orchestrator, child].into_iter().filter(|n| !n.is_empty()) {
        expect(shown.contains(name), || {
            format!("`{}` does not name {name:?}: {shown}", ran.line)
        })?;
    }
    // The worker that was shown: its orchestrator is the one named, and the child's is it.
    let worker = ran
        .line
        .split_whitespace()
        .skip_while(|word| *word != "show")
        .nth(1)
        .unwrap_or_default()
        .to_string();
    let child_row = w.worker_row(child)?;
    expect(
        child_row.orchestrator.as_deref() == Some(worker.as_str()),
        || {
            format!(
                "the list has {child} under {:?}, not {worker}",
                child_row.orchestrator
            )
        },
    )?;
    if !orchestrator.is_empty() {
        let row = w.worker_row(&worker)?;
        expect(row.orchestrator.as_deref() == Some(orchestrator), || {
            format!(
                "the list has {worker} under {:?}, not {orchestrator}",
                row.orchestrator
            )
        })?;
    }
    Ok(())
}

/// The line of the run that `number` names, or why there is none.
fn run_line(w: &mut World, worker: &str, number: u64) -> Result<said::RunLine, Failure> {
    let info = w.worker_info(worker)?;
    info.runs
        .into_iter()
        .find(|r| r.number == number)
        .ok_or_else(|| wrong(format!("`worker show {worker}` has no run {number}")))
}

fn shown_ended(w: &mut World, worker: &str, number: u64, because: &str, once: bool) -> Check {
    // The lists are read from projections, which may be behind the record by a moment: an end that is on its way is waited for,
    // and one that does not come is the check's to say.
    let until = std::time::Instant::now() + crate::driver::deadline();
    let mut line = run_line(w, worker, number)?;
    while !line.ended() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(50));
        line = run_line(w, worker, number)?;
    }
    expect(line.ended(), || {
        format!("the run {number} of {worker} is not shown ended: {line:?}")
    })?;
    if !because.is_empty() {
        let fits = said::end_matches(&line.how, because)?;
        expect(fits, || {
            format!(
                "the run {number} of {worker} ended as {:?}, not {because:?}",
                line.how
            )
        })?;
    }
    if once {
        // T4. The end is read again after the time a repeat takes to come: it is the same end, how and when, and the run is on the list once.
        w.settle();
        let again = run_line(w, worker, number)?;
        expect(again == line, || {
            format!("the run {number} of {worker} was ended again: {line:?}, then {again:?}")
        })?;
        // A worker that goes on after an end has a next run on record before its agent is started: only this run's end is counted.
        let info = w.worker_info(worker)?;
        expect(
            info.runs.iter().filter(|r| r.number == number).count() == 1,
            || format!("the run {number} of {worker} is on record more than once"),
        )?;
    }
    Ok(())
}

/// The newest agent of `worker` is gone from the machine, as the sentence "its agent has exited" says.
fn agent_has_exited(w: &World, worker: &str) -> Check {
    let run = w
        .runs_of(worker)
        .last()
        .cloned()
        .ok_or_else(|| wrong("no agent was started"))?;
    expect(
        w.d.wait_gone(
            u32::try_from(run.pid).unwrap_or(0),
            crate::agent_handle::deadline(),
        ),
        || format!("the agent of {worker} still runs"),
    )
}

fn not_ended(w: &mut World, worker: &str) -> Check {
    let number = w.runs_of(worker).len().max(1) as u64;
    let line = run_line(w, worker, number)?;
    expect(!line.ended(), || {
        format!("the run {number} of {worker} is shown ended: {line:?}")
    })
}

fn runs(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"(its agent has exited, and )?the run of @Q is shown ended( once)?(?:, (.*))?"#,
        |w, a| {
            let worker = a.get(2).to_string();
            if !a.get(1).is_empty() {
                agent_has_exited(w, &worker)?;
            }
            let number = w.runs_of(&worker).len().max(1) as u64;
            shown_ended(w, &worker, number, a.get(4), !a.get(3).is_empty())
        },
    );
    sentence(
        t,
        r#"the runs of @Q and @Q are shown ended, (because they were stopped)"#,
        |w, a| {
            for worker in [a.get(1), a.get(2)] {
                let number = w.runs_of(worker).len().max(1) as u64;
                shown_ended(w, worker, number, a.get(3), false)?;
            }
            Ok(())
        },
    );
    sentence(
        t,
        r#"its agent has exited, and its run is shown ended once, (because it was stopped)"#,
        |w, a| {
            let worker = w.cur.clone();
            agent_has_exited(w, &worker)?;
            let number = w.runs_of(&worker).len().max(1) as u64;
            shown_ended(w, &worker, number, a.get(1), true)
        },
    );
    sentence(
        t,
        r#"the run that was given @Q is shown ended once, (.*)"#,
        |w, a| {
            let worker = w.cur.clone();
            let index = w
                .runs_of(&worker)
                .iter()
                .position(|r| r.received.iter().any(|m| m == a.get(1)))
                .ok_or_else(|| wrong(format!("no agent of {worker} was given {:?}", a.get(1))))?;
            shown_ended(w, &worker, index as u64 + 1, a.get(2), true)
        },
    );
    sentence(t, r#"the (?:new )?run of @Q has not ended"#, |w, a| {
        not_ended(w, a.get(1))
    });
    sentence(
        t,
        r#"the run of @Q has not ended, and its agent is still in its turn"#,
        |w, a| not_ended(w, a.get(1)),
    );
}

fn say_who(entry: &Entry) -> String {
    format!(
        "{} {} from {}: {}",
        entry.name, entry.kind, entry.from, entry.what
    )
}

fn shows(w: &mut World, kind: &str, from: &str, text: &str) -> Result<usize, Failure> {
    let entries = w.inbox()?;
    Ok(said::entries_with(&entries, kind, from, text))
}

fn inbox(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"Alice's inbox shows @Q for @Q as perhaps lost(?:, and does not show @Q)?"#,
        |w, a| {
            // The inbox is a projection of what the run told the daemon, and the agent that sent the message is told by the daemon's own
            // reactor: the projection may be a moment behind. What is on its way is waited for, the backstop being the lists' deadline.
            let until = std::time::Instant::now() + w.list_wait;
            let (entries, found) = loop {
                let entries = w.inbox()?;
                let found = said::entries_with(&entries, KIND_LOST, a.get(2), a.get(1));
                if found == 1 || std::time::Instant::now() >= until {
                    break (entries, found);
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            };
            expect(found == 1, || {
                format!(
                    "the inbox shows {:?} for {} {found} times: {:?}",
                    a.get(1),
                    a.get(2),
                    entries.iter().map(say_who).collect::<Vec<_>>()
                )
            })?;
            if !a.get(3).is_empty() {
                expect(
                    said::entries_with(&entries, KIND_LOST, a.get(2), a.get(3)) == 0,
                    || format!("the inbox shows {:?} as perhaps lost", a.get(3)),
                )?;
            }
            Ok(())
        },
    );
    sentence(
        t,
        r#"Alice's inbox does not show @Q as perhaps lost"#,
        |w, a| {
            let all = w.inbox()?;
            let n = all
                .iter()
                .filter(|e| e.kind == KIND_LOST && e.what.contains(a.get(1)))
                .count();
            expect(n == 0, || {
                format!("the inbox shows {:?} as perhaps lost", a.get(1))
            })
        },
    );
    sentence(t, r#"Alice's inbox still shows @Q"#, |w, a| {
        let all = w.inbox()?;
        expect(
            all.iter()
                .any(|e| e.kind == KIND_LOST && e.what.contains(a.get(1))),
            || format!("the inbox no longer shows {:?}", a.get(1)),
        )
    });
    sentence(t, r#"Alice's inbox no longer shows @Q"#, |w, a| {
        let all = w.inbox()?;
        expect(
            !all.iter()
                .any(|e| e.kind == KIND_LOST && e.what.contains(a.get(1))),
            || format!("the inbox still shows {:?}", a.get(1)),
        )
    });
    given_up(t);
    sentence(t, r#"no ask of @Q is in Alice's inbox"#, |w, a| {
        let n = shows(w, KIND_ASK, a.get(1), "")?;
        expect(n == 0, || format!("the inbox has {n} asks of {}", a.get(1)))
    });
}

fn given_up(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"Alice's inbox does not show @Q as given up"#,
        |w, a| {
            let n = shows(w, KIND_GIVEN_UP, a.get(1), "")?;
            expect(n == 0, || {
                format!("the inbox shows {} as given up", a.get(1))
            })
        },
    );
    sentence(
        t,
        r#"Alice's inbox no longer shows @Q as given up"#,
        |w, a| {
            let n = shows(w, KIND_GIVEN_UP, a.get(1), "")?;
            expect(n == 0, || {
                format!("the inbox still shows {} as given up", a.get(1))
            })
        },
    );
    sentence(
        t,
        r#"Alice's inbox shows @Q as given up, once, and says @Q"#,
        |w, a| {
            // The entry follows the time that was passed: it is waited for (a short time, in which the daemon records and lists it).
            let mut entries = w.inbox()?;
            for _ in 0..100 {
                if entries
                    .iter()
                    .any(|e| e.kind == KIND_GIVEN_UP && e.from == a.get(1))
                {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
                entries = w.inbox()?;
            }
            let given_up: Vec<&Entry> = entries
                .iter()
                .filter(|e| e.kind == KIND_GIVEN_UP && e.from == a.get(1))
                .collect();
            expect(given_up.len() == 1, || {
                format!(
                    "the inbox shows {} as given up {} times",
                    a.get(1),
                    given_up.len()
                )
            })?;
            // The time as it is set: "90 minutes" or as `config show` prints it, "90m".
            let seconds = parse_duration(a.get(2)).map_or(0, |d| d.as_secs());
            let short = [(86_400, "d"), (3600, "h"), (60, "m")]
                .into_iter()
                .find(|(unit, _)| seconds.is_multiple_of(*unit) && seconds > 0)
                .map(|(unit, name)| format!("{}{name}", seconds / unit))
                .unwrap_or_default();
            let said = &given_up[0].what;
            expect(said.contains(a.get(2)) || said.contains(&short), || {
                format!(
                    "the entry does not say {:?} (or {short:?}): {said}",
                    a.get(2)
                )
            })
        },
    );
}

/// What Alice's terminal of the worker the scenario speaks of shows.
fn screen_of(w: &World) -> Result<String, Failure> {
    let name = w.cur.clone();
    w.workers
        .get(&name)
        .and_then(|s| s.terminal.as_ref())
        .map(crate::driver::Terminal::screen)
        .ok_or_else(|| wrong(format!("{name} has no terminal of Alice's")))
}

fn terminal(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"her terminal says that the worker was ended because of an upgrade"#,
        |w, _| {
            let screen = screen_of(w)?;
            expect(screen.to_lowercase().contains("upgrade"), || {
                format!("her terminal does not say that the worker ended for an upgrade: {screen}")
            })
        },
    );
    sentence(t, r#"her terminal says @Q"#, |w, a| {
        let screen = screen_of(w)?;
        expect(screen.contains(a.get(1)), || {
            format!("her terminal does not say {:?}: {screen}", a.get(1))
        })
    });
    sentence(
        t,
        r#"its agent has exited, and no other agent of @Q was started"#,
        |w, a| {
            agent_has_exited(w, a.get(1))?;
            let n = w.runs_of(a.get(1)).len();
            expect(n == 1, || {
                format!("{n} agents of {} were started", a.get(1))
            })
        },
    );
}

fn lists(t: &mut Vec<Sentence>) {
    terminal(t);
    sentence(t, r"the record of that run says (.*)", |_, a| {
        Err(undecided(format!(
            "what a person reads of what a run was given or where it ran ({}): `worker show` lists a run's times and end, `worker transcript` only finished turns; neither has a line for the guidance, a hook's answer, a message before its turn or the place",
            a.get(1)
        )))
    });
    sentence(t, r#"the worker list shows no worker for it"#, |w, _| {
        let rows = w.worker_rows()?;
        expect(rows.is_empty(), || {
            format!(
                "the worker list has workers: {:?}",
                rows.iter().map(|r| &r.name).collect::<Vec<_>>()
            )
        })
    });
    sentence(t, r#"@Q is shown in the role @Q"#, |w, a| {
        let row = w.worker_row(a.get(1))?;
        expect(row.role == a.get(2), || {
            format!(
                "{} is shown in the role {:?}, not {}",
                a.get(1),
                row.role,
                a.get(2)
            )
        })
    });
    sentence(
        t,
        r#"the worker list shows @Q with the title @Q"#,
        |w, a| {
            let want = a.get(2).to_owned();
            let title = super::titles::title_when(w, a.get(1), |t| t.as_deref() == Some(&want))?;
            expect(title.as_deref() == Some(a.get(2)), || {
                format!("{} has the title {:?}, not {:?}", a.get(1), title, a.get(2))
            })
        },
    );
    sentence(
        t,
        r#"the worker list shows @Q with a title made from @Q"#,
        |w, a| {
            // A title made by a model from a task: the stand-in's title is `re: <task>`, and it must have been made from this one.
            let from = a.get(2).to_owned();
            let title = super::titles::title_when(w, a.get(1), |t| {
                t.as_deref().is_some_and(|t| t.contains(&from))
            })?;
            expect(
                title.as_deref().is_some_and(|t| t.contains(a.get(2))),
                || {
                    format!(
                        "{} has the title {:?}, which is not made from {:?}",
                        a.get(1),
                        title,
                        a.get(2)
                    )
                },
            )
        },
    );
}
