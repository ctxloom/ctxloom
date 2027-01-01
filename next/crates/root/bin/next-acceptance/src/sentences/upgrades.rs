//! Damaged run records and set-aside (WORKER-STORE), and what an upgrade does to a runner (RUN-PLACE-005).

use serde_json::json;

use super::{sentence, Sentence};
use crate::reasons::{expect, wrong, Check};
use crate::said::KIND_NOTICE;
use crate::world::{Damaged, World};

/// Until the first run of `worker` is shown ended, or the lists' deadline.
fn wait_run_ended(w: &mut World, worker: &str) -> Check {
    let until = std::time::Instant::now() + w.list_wait;
    loop {
        let ended = w
            .worker_info(worker)
            .map(|i| i.runs.first().is_some_and(|r| r.ended()))
            .unwrap_or(false);
        if ended || std::time::Instant::now() >= until {
            return expect(ended, || format!("the run of {worker} is not shown ended"));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

pub fn add(t: &mut Vec<Sentence>) {
    records(t);
    unheard_damage(t);
    set_aside(t);
    daemon(t);
    disk(t);
    old_agent(t);
}

/// What a file of a process of the worker's runner may grow to. A disk with no room is made for that process alone, by a limit on the
/// size of a file (`RLIMIT_FSIZE`), since a small file system cannot be had without rights. It shows what a write that is refused
/// does to the runner, and not what a real disk does besides (a medium that is full for everybody, a file that is cut short half
/// way): a write that begins beyond the limit is refused whole, and ends with an error and no signal (the signal is ignored there).
fn limit_files(pids: &[u32], to: libc::rlim_t) -> Check {
    for pid in pids {
        let limit = libc::rlimit {
            rlim_cur: to,
            rlim_max: libc::RLIM_INFINITY,
        };
        // SAFETY: `prlimit` reads the limit it is given and writes nothing back (the old one is not asked for); the process is
        // one of this test home's own.
        let done = unsafe {
            libc::prlimit(
                libc::pid_t::try_from(*pid).unwrap_or(0),
                libc::RLIMIT_FSIZE,
                &limit,
                std::ptr::null_mut(),
            )
        };
        expect(done == 0, || {
            format!("the limit of the files of process {pid} could not be set")
        })?;
    }
    Ok(())
}

/// The size, in bytes, from which a file cannot grow: smaller than any record of a run, so that nothing is added to one.
const NO_ROOM: libc::rlim_t = 4096;

fn disk(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the disk has no room left for the run's record"#,
        |w, _| {
            let worker = w.cur.clone();
            let pids = w.require_runner(&worker)?;
            limit_files(&pids, NO_ROOM)
        },
    );
    sentence(t, r#"the disk has room again"#, |w, _| {
        let worker = w.cur.clone();
        let pids = w.runner_of(&worker);
        limit_files(&pids, libc::RLIM_INFINITY)
    });
}

/// The runner that learns it cannot talk to its daemon is the old runner's (`runner/upgrade.rs`); the new runner has no upgrade yet, so the
/// moment that a step of an incompatible upgrade would wait for is never reached. Until upgrades are built such a step is undecided, and
/// does not wait.
pub fn incompatible_upgrade_is_out() -> crate::reasons::Failure {
    crate::reasons::undecided(
        "an incompatible upgrade is out until upgrades are built: a daemon of an incompatible version ends such a run, and the worker rests",
    )
}

fn daemon(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the daemon is replaced by a version that does not speak the protocol of (?:the child's|the worker's) runner"#,
        |_, _| Err(incompatible_upgrade_is_out()),
    );
    sentence(
        t,
        r#"the daemon is replaced by a version that does not speak the protocol of the child's runner, and the time that a turn has to finish passes"#,
        |_, _| {
            Err(crate::reasons::undecided(
                "the setting upgrade.turn-wait is out until upgrades are built: a daemon of an incompatible version ends such a run, and the worker rests",
            ))
        },
    );
    sentence(
        t,
        r#"the daemon is replaced by a newer version that speaks the same protocol"#,
        |w, _| {
            // The daemon ends, the agents go on; the next command starts the new daemon, which speaks the same words.
            w.cmd("ctxloom daemon stop")?;
            let ran = w.last()?.clone();
            expect(ran.succeeded(), || {
                format!("`{}` failed: {}", ran.line, ran.said())
            })
        },
    );
    sentence(
        t,
        r#"@Q is not given again when the worker goes on"#,
        |w, a| {
            let worker = w.cur.clone();
            let before = w.runs_of(&worker).len();
            if w.workers.get(&worker).is_none_or(|s| s.own) {
                super::when::resume(w, &worker)?;
            } else {
                // A child that was ended for an upgrade, with nothing waiting, goes on with the next message.
                w.cmd(&format!("ctxloom worker send {worker} wake \"carry on\""))?;
                w.wait_agent(&worker, "a new run's start", |ev| {
                    crate::world::runs_from(ev).len() > before
                })?;
            }
            w.wait_agent(&worker, "the new run to be ready", |ev| {
                crate::world::runs_from(ev).len() > before
            })?;
            let run = w
                .runs_of(&worker)
                .last()
                .cloned()
                .ok_or_else(|| wrong("no agent was started"))?;
            // What the new agent has been given is looked at after what it is to be given is there: a repeat is on its way, if any.
            w.settle();
            let run = w.runs_of(&worker).last().cloned().unwrap_or(run);
            expect(!run.received.iter().any(|r| r == a.get(1)), || {
                format!(
                    "the new agent was given {:?} again: {:?}",
                    a.get(1),
                    run.received
                )
            })
        },
    );
    sentence(
        t,
        r#"Alice runs "ctxloom worker resume ([^"]*)" in that terminal"#,
        |w, a| super::when::resume(w, a.get(1)),
    );
}

/// The bytes a record is spoilt with: no database, and long enough to be the header of one.
const GARBAGE: &[u8] =
    b"this is not a database, and it is long enough to be taken for the header of one";

/// The worker's agent and runner are killed outright, and the daemon with them: a daemon that lived would settle the run at once, and
/// its settling would open the record before the scenario has spoilt it. The next command starts a daemon, which finds the lost run.
pub fn kill_agent_and_runner(w: &mut World, worker: &str) -> Check {
    let run = w.runs_of(worker).last().cloned().ok_or_else(|| {
        wrong(format!(
            "no agent of {worker} was started, so there is nothing to kill"
        ))
    })?;
    let agent = u32::try_from(run.pid).unwrap_or(0);
    // The supervisor goes first: it starts a killed daemon again after five seconds of the machine's time, and that daemon would settle
    // the run before the scenario has spoilt its record.
    let supervisors: Vec<u32> = w.d.runs("supervise").iter().map(|p| p.pid).collect();
    World::signal(&supervisors, libc::SIGKILL);
    for pid in &supervisors {
        expect(w.d.wait_gone(*pid, crate::agent_handle::deadline()), || {
            format!("the supervisor {pid} was not killed")
        })?;
    }
    let mut all: Vec<u32> = w.d.daemons().iter().map(|p| p.pid).collect();
    all.extend(w.runner_of(worker));
    all.push(agent);
    World::signal(&all, libc::SIGKILL);
    for pid in all {
        expect(w.d.wait_gone(pid, crate::agent_handle::deadline()), || {
            format!("the process {pid} of {worker} was not killed")
        })?;
    }
    Ok(())
}

/// The newest run record of the worker, whose runner has gone (which is when its record is let go of), is overwritten with bytes that
/// are no database.
pub fn spoil(w: &mut World, worker: &str) -> Check {
    let dir = crate::places::runs_dir(w, worker)?;
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| wrong(format!("{}: {e}", dir.display())))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "db"))
        .collect();
    files.sort();
    let file = files
        .pop()
        .ok_or_else(|| wrong(format!("{worker} has no run record in {}", dir.display())))?;
    for extra in ["-wal", "-shm"] {
        let mut beside = file.clone().into_os_string();
        beside.push(extra);
        let _ = std::fs::remove_file(beside);
    }
    std::fs::write(&file, GARBAGE).map_err(|e| wrong(e.to_string()))?;
    w.damaged.insert(
        worker.to_owned(),
        Damaged {
            file,
            bytes: GARBAGE.to_vec(),
        },
    );
    Ok(())
}

fn damaged_of<'a>(w: &'a World, worker: &str) -> Result<&'a Damaged, crate::reasons::Failure> {
    w.damaged
        .get(worker)
        .ok_or_else(|| wrong(format!("no run record of {worker} was spoilt")))
}

fn records(t: &mut Vec<Sentence>) {
    sentence(t, r#"its orchestrator sends @Q a wake"#, |w, a| {
        let worker = a.get(1);
        let boss = w
            .workers
            .get(worker)
            .and_then(|s| s.orchestrator.clone())
            .ok_or_else(|| wrong(format!("{worker} has no orchestrator")))?;
        w.cur = worker.to_owned();
        w.agent(&boss)
            .order(&json!({"op":"mcp","server":"","tool":"message_send","args":{"to":worker,"text":"now the docs","way":"wake"},"label":"wake-damaged"}))
            .map_err(|e| wrong(e.to_string()))?;
        w.wait_agent(&boss, "have the answer to message_send", |ev| {
            ev.iter()
                .any(|e| e["ev"] == "mcp-answered" && e["label"] == "wake-damaged")
        })
        .map(|_| ())
    });
    sentence(
        t,
        r#"Alice is told that the run record of @Q cannot be opened"#,
        |w, a| {
            let worker = a.get(1);
            let until = std::time::Instant::now() + w.list_wait;
            let mut entries;
            loop {
                entries = w.inbox_of(KIND_NOTICE, worker)?;
                let told = entries.iter().any(|e| e.what.contains("cannot be opened"));
                if told || std::time::Instant::now() >= until {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let told = entries
                .iter()
                .find(|e| e.what.contains("cannot be opened"))
                .ok_or_else(|| wrong(format!("the inbox does not say that the record of {worker} cannot be opened: {entries:?}")))?;
            // The list cuts a long line; `inbox show` has the whole: where the record lies, and what to do.
            let whole = w.json(&format!("inbox show {}", told.name))?;
            let detail = whole["detail"].as_str().unwrap_or_default().to_owned();
            let file = damaged_of(w, worker)
                .map_or_else(|_| String::new(), |d| d.file.display().to_string());
            expect(
                detail.contains(&file) && detail.contains("set-aside-record"),
                || format!("the entry does not say where the record is, and what to do: {detail}"),
            )?;
            // A worker of her own is resumed on her terminal, which says it too.
            if w.workers.get(worker).is_some_and(|s| s.own) {
                let screen = w
                    .workers
                    .get(worker)
                    .and_then(|s| s.terminal.as_ref())
                    .map(crate::driver::Terminal::screen)
                    .unwrap_or_default();
                expect(screen.contains("cannot be opened"), || {
                    format!("her terminal does not say that the record cannot be opened: {screen}")
                })?;
            }
            Ok(())
        },
    );
}

/// A worker that has not yet heard that its record is damaged (the policy that tells it is held), and what her command says then.
fn unheard_damage(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the worker @Q is held from hearing that its run record is damaged"#,
        |w, a| {
            w.cur = a.get(1).to_owned();
            let moment = crate::driver::layout::moments::damage_told().to_owned();
            w.d.moments
                .hold(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            w.armed.push(moment);
            Ok(())
        },
    );
    sentence(
        t,
        r#"the worker @Q is let hear that its run record is damaged"#,
        |w, _| {
            let moment = crate::driver::layout::moments::damage_told().to_owned();
            w.d.moments
                .release(&moment)
                .map_err(|e| wrong(e.to_string()))?;
            // The worker has heard once the list shows it damaged: what she does next finds the worker holding the damage itself.
            let worker = w.cur.clone();
            let until = std::time::Instant::now() + w.list_wait;
            loop {
                let row = w.worker_row(&worker)?;
                let heard = row.kind == "damaged" || row.state.contains("damaged");
                if heard || std::time::Instant::now() >= until {
                    return expect(heard, || {
                        format!("the worker {worker} has not heard of the damage: {row:?}")
                    });
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        },
    );
    sentence(
        t,
        r#"her command says that the run record of @Q cannot be opened"#,
        |w, a| {
            let worker = a.get(1);
            let screen = w
                .workers
                .get(worker)
                .and_then(|s| s.terminal.as_ref())
                .map(crate::driver::Terminal::screen)
                .unwrap_or_default();
            expect(screen.contains("cannot be opened"), || {
                format!("her command does not say that the record cannot be opened: {screen}")
            })
        },
    );
}

fn set_aside(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the damaged record is unchanged and in its place"#,
        |w, _| {
            let worker = w.cur.clone();
            let d = damaged_of(w, &worker)?;
            let now =
                std::fs::read(&d.file).map_err(|e| wrong(format!("{}: {e}", d.file.display())))?;
            expect(now == d.bytes, || {
                format!("{} is not as it was", d.file.display())
            })
        },
    );
    sentence(
        t,
        r#"Alice has the run record of @Q set aside, and resumes @Q"#,
        |w, a| {
            let worker = a.get(1).to_owned();
            w.cmd(&format!("ctxloom worker set-aside-record {worker}"))?;
            let ran = w.last()?.clone();
            expect(ran.succeeded(), || {
                format!("`{}` failed: {}", ran.line, ran.said())
            })?;
            w.aside_said = ran.stdout.clone();
            let kept = w.damaged.get(&worker).cloned();
            // The record is aside now: a resume goes on as any other.
            w.damaged.remove(&worker);
            if let Some(d) = kept {
                w.damaged.insert(format!("{worker} (set aside)"), d);
            }
            super::when::resume(w, &worker)
        },
    );
    sentence(t, r#"its run is on record in a new record"#, |w, _| {
        let worker = w.cur.clone();
        let old = damaged_of_aside(w, &worker)?;
        let files: Vec<String> = std::fs::read_dir(crate::places::runs_dir(w, &worker)?)
            .map_err(|e| wrong(e.to_string()))?
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".db"))
            .collect();
        let old_name = old
            .file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        expect(files.iter().any(|n| Some(n) != old_name.as_ref()), || {
            format!("no new record beside the old one: {files:?}")
        })
    });
    sentence(
        t,
        r#"the damaged record is unchanged, and Alice was told where it is"#,
        |w, _| {
            let worker = w.cur.clone();
            let old = damaged_of_aside(w, &worker)?;
            let dir = crate::places::runs_dir(w, &worker)?;
            let name = old
                .file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let aside: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
                .map_err(|e| wrong(e.to_string()))?
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name().is_some_and(|n| {
                        n.to_string_lossy()
                            .starts_with(&format!("{name}.set-aside-"))
                    })
                })
                .collect();
            expect(aside.len() == 1, || {
                format!("the record was set aside {} times: {aside:?}", aside.len())
            })?;
            let moved = std::fs::read(&aside[0]).map_err(|e| wrong(e.to_string()))?;
            expect(moved == old.bytes, || {
                "the set-aside record is not as it was".to_owned()
            })?;
            let at = aside[0].display().to_string();
            expect(w.aside_said.contains(&at), || {
                format!("Alice was not told where it is ({at}): {}", w.aside_said)
            })
        },
    );
}

fn damaged_of_aside<'a>(
    w: &'a World,
    worker: &str,
) -> Result<&'a Damaged, crate::reasons::Failure> {
    w.damaged
        .get(&format!("{worker} (set aside)"))
        .ok_or_else(|| wrong(format!("no run record of {worker} was set aside")))
}

/// The agent of the worker's newest run, as a process: the one that its runner left behind.
fn old_agent_pid(w: &World, worker: &str) -> Result<u32, crate::reasons::Failure> {
    let run = w
        .runs_of(worker)
        .last()
        .cloned()
        .ok_or_else(|| wrong(format!("no agent of {worker} was started")))?;
    u32::try_from(run.pid).map_err(|_| wrong("the agent's number is none"))
}

fn old_agent(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"its old agent runs where ctxloom cannot end it, and has written nothing for 3 hours"#,
        |w, _| {
            let worker = w.cur.clone();
            let pid = old_agent_pid(w, &worker)?;
            let dir = w.d.test.join("cannot-end");
            std::fs::create_dir_all(&dir).map_err(|e| wrong(e.to_string()))?;
            std::fs::write(dir.join(pid.to_string()), "").map_err(|e| wrong(e.to_string()))?;
            w.old_agents.insert(worker.clone());
            expect(w.d.is_alive(pid), || {
                format!("the old agent of {worker} does not run")
            })?;
            // It is silent (held), and three hours go by on ctxloom's clock: what is waited for is its exit, and its silence says
            // nothing. A worker of a person has nothing that sleeps on the clock, and no time can be waited out there.
            if w.workers.get(&worker).is_some_and(|s| !s.own) {
                // The loss is on record first, and the alarm for the new start is set after it: time that passes before is time that the
                // start is then due after (any other sleeper on the clock satisfies `pass`, so a pass that does not wait for the alarm races
                // with the daemon, and under load the clock has gone three hours when the alarm is set).
                wait_run_ended(w, &worker)?;
                w.pass_asleep(std::time::Duration::from_secs(3 * 3600))?;
            }
            Ok(())
        },
    );
    sentence(t, r#"the daemon has noticed the loss"#, |w, _| {
        // The run's end is on record: the loss was seen by the lock, and not by any silence.
        let worker = w.cur.clone();
        wait_run_ended(w, &worker)
    });
    sentence(
        t,
        r#"Alice is told that the old agent of @Q is still running, and where"#,
        |w, a| {
            let worker = a.get(1);
            let pid = old_agent_pid(w, worker)?;
            let until = std::time::Instant::now() + w.list_wait;
            let mut told;
            loop {
                told = w
                    .inbox_of(KIND_NOTICE, worker)?
                    .into_iter()
                    .find(|e| e.what.contains("still runs"));
                if told.is_some() || std::time::Instant::now() >= until {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let told = told.ok_or_else(|| {
                wrong(format!(
                    "the inbox does not say that the old agent of {worker} still runs"
                ))
            })?;
            let whole = w.json(&format!("inbox show {}", told.name))?;
            let detail = whole["detail"].as_str().unwrap_or_default().to_owned();
            expect(detail.contains(&format!("process {pid}")), || {
                format!("the entry does not say where the old agent runs (process {pid}): {detail}")
            })?;
            if w.workers.get(worker).is_some_and(|s| s.own) {
                let screen = w
                    .workers
                    .get(worker)
                    .and_then(|s| s.terminal.as_ref())
                    .map(crate::driver::Terminal::screen)
                    .unwrap_or_default();
                expect(screen.contains("still runs"), || {
                    format!("her terminal does not say that the old agent still runs: {screen}")
                })?;
            }
            Ok(())
        },
    );
    sentence(t, r#"the old agent exits"#, |w, _| {
        let worker = w.cur.clone();
        let pid = old_agent_pid(w, &worker)?;
        World::signal(&[pid], libc::SIGKILL);
        expect(w.d.wait_gone(pid, crate::agent_handle::deadline()), || {
            format!("the old agent of {worker} did not exit")
        })?;
        w.old_agents.remove(&worker);
        // It is gone, and no longer out of anybody's reach.
        let _ = std::fs::remove_file(w.d.test.join("cannot-end").join(pid.to_string()));
        Ok(())
    });
    sentence(t, r#"the daemon has noticed the exit"#, |w, _| {
        // It looks again after the wait that follows what it found: the time comes, and the new agent starts.
        w.pass(std::time::Duration::from_secs(600))
    });
}
