//! The sentences of LIB-COMPANION-001: a companion is a program that Alice registered (or a trusted project did), found on the path of
//! the runner and asked once for each run for the bundle it brings. The programs are scripts in the folder that the programs of the test
//! are found in, and each marks that it was run.

use super::library::{alice_trusts_her_project, blocks, item_of, text_of, OWN};
use super::{sentence, Sentence};
use crate::library_fixture::{Companion, How};
use crate::reasons::{expect, wrong, Check};
use crate::world::World;

/// The worker that a scenario starts after the first.
const ANOTHER: &str = "brisk-copper-moth";
const THIRD: &str = "calm-silver-fox";
const FOURTH: &str = "dusty-green-owl";

fn companion<'a>(w: &'a mut World, name: &str) -> &'a mut Companion {
    if !w.d.companions.iter().any(|c| c.name == name) {
        w.d.companions.push(Companion::new(name));
    }
    w.d.companions
        .iter_mut()
        .find(|c| c.name == name)
        .expect("just made")
}

fn brings(w: &mut World, name: &str, fragments: &[&str]) {
    let c = companion(w, name);
    c.fragments = fragments
        .iter()
        .map(|f| ((*f).to_owned(), text_of(f)))
        .collect();
}

/// The screen of the terminal that Alice started `worker` in.
fn screen(w: &World, worker: &str) -> String {
    w.workers
        .get(worker)
        .and_then(|s| s.terminal.as_ref())
        .map(crate::driver::Terminal::screen)
        .unwrap_or_default()
}

/// The library that a scenario that says nothing of one has: a role `developer` whose profile names the bundle `house`.
fn default_library(w: &mut World) -> Check {
    if w.d.library.roles.is_empty() {
        w.d.library = Default::default();
        w.d.library.fragment("house", "naming", &text_of("naming"));
        w.d.library.role("developer", &["house"]);
        w.write_library("developer")?;
    }
    Ok(())
}

/// Starts a worker of her own under `name`, in `role`, as the person who asked last.
fn start(w: &mut World, name: &str, role: &str) -> Check {
    w.cur = name.to_owned();
    w.start_own_asking(name, role)
}

/// The fragments that the agent of `worker` was given, by the name of the block and the bundle in it.
fn given(w: &World, worker: &str) -> Result<Vec<(String, String)>, crate::reasons::Failure> {
    Ok(blocks(&w.given_to(worker)?)
        .into_iter()
        .map(|(name, _)| {
            let bundle = name
                .split_once('#')
                .map_or_else(String::new, |(b, _)| b.to_owned());
            (item_of(&name).to_owned(), bundle)
        })
        .collect())
}

fn was_given(w: &World, worker: &str, fragment: &str) -> Result<bool, crate::reasons::Failure> {
    Ok(given(w, worker)?.iter().any(|(name, _)| name == fragment))
}

/// The worker of `w` in `role`, the last that was started there.
fn worker_in(w: &World, role: &str) -> Result<String, crate::reasons::Failure> {
    w.workers
        .iter()
        .filter(|(_, s)| s.role == role)
        .map(|(name, _)| name.clone())
        .max_by_key(|name| w.runs_of(name).len())
        .ok_or_else(|| wrong(format!("no worker was started in the role {role}")))
}

pub fn add(t: &mut Vec<Sentence>) {
    given_sentences(t);
    given_projects(t);
    when_sentences(t);
    then_sentences(t);
    then_who_was_given(t);
    then_agents_and_screens(t);
}

fn given_sentences(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a registered companion @Q that brings the fragment @Q"#,
        |w, a| {
            brings(w, a.get(1), &[a.get(2)]);
            Ok(())
        },
    );
    sentence(
        t,
        r#"a registered companion @Q that brings the fragments @Q and @Q"#,
        |w, a| {
            brings(w, a.get(1), &[a.get(2), a.get(3)]);
            Ok(())
        },
    );
    sentence(
        t,
        r#"a registered companion @Q whose program (is not installed|ends with an error|does not end)"#,
        |w, a| {
            let how = match a.get(2) {
                "is not installed" => How::NotInstalled,
                "ends with an error" => How::Errors,
                _ => How::Hangs,
            };
            let c = companion(w, a.get(1));
            c.how = how;
            c.fragments = vec![("tasks".to_owned(), text_of("tasks"))];
            // A program that does not end is given a second, not the three that are ctxloom's own choice.
            if how == How::Hangs {
                w.d.settings
                    .insert(worker_config::COMPANIONS_WITHIN.to_owned(), "1".to_owned());
            }
            Ok(())
        },
    );
    sentence(
        t,
        r#"the program @Q is installed and not registered"#,
        |w, a| {
            let name = a
                .get(1)
                .strip_prefix("ctxloom-companion-")
                .ok_or_else(|| wrong("the program is not named as a companion's"))?
                .to_owned();
            let c = companion(w, &name);
            c.registered_by_alice = false;
            c.fragments = vec![("tasks".to_owned(), text_of("tasks"))];
            Ok(())
        },
    );
}

fn given_projects(t: &mut Vec<Sentence>) {
    sentence(t, r#"a role @Q whose profile does not name it"#, |w, a| {
        w.d.library = Default::default();
        w.d.library.fragment("house", "naming", &text_of("naming"));
        w.d.library.role(a.get(1), &["house"]);
        w.write_library(a.get(1))
    });
    sentence(
        t,
        r#"roles @Q and @Q, whose profiles do not name it"#,
        |w, a| {
            w.d.library = Default::default();
            w.d.library.fragment("house", "naming", &text_of("naming"));
            w.d.library.role(a.get(1), &["house"]);
            w.d.library.role(a.get(2), &["house"]);
            w.write_library(a.get(1))
        },
    );
    sentence(
        t,
        r#"a trusted project whose file leaves @Q out for its role @Q"#,
        |w, a| {
            w.d.library = Default::default();
            w.d.library.fragment("house", "naming", &text_of("naming"));
            w.d.library.role(a.get(2), &["house"]);
            // The project's own file turns the companion off; the companion is Alice's.
            w.d.library
                .project_companions
                .push((a.get(1).to_owned(), "disabled".to_owned()));
            w.write_library(a.get(2))?;
            alice_trusts_her_project(w)
        },
    );
    sentence(
        t,
        r#"a trusted project whose settings register the companions @Q and @Q, and only @Q is installed"#,
        |w, a| {
            let (first, second, installed) = (a.get(1), a.get(2), a.get(3));
            for name in [first, second] {
                let c = companion(w, name);
                c.registered_by_alice = false;
                c.fragments = vec![("tasks".to_owned(), text_of("tasks"))];
                if name != installed {
                    c.how = How::NotInstalled;
                }
            }
            w.d.library = Default::default();
            w.d.library.fragment("house", "naming", &text_of("naming"));
            w.d.library.role("developer", &["house"]);
            for name in [first, second] {
                w.d.library
                    .project_companions
                    .push((name.to_owned(), "enabled".to_owned()));
            }
            w.write_library("developer")?;
            alice_trusts_her_project(w)
        },
    );
    sentence(t, r#"the bundle @Q with the fragment @Q"#, |w, a| {
        w.d.library = Default::default();
        w.d.library.fragment(a.get(1), a.get(2), &text_of(a.get(2)));
        Ok(())
    });
    sentence(
        t,
        r#"(a profile of the project|Alice's settings for this role) that leaves out the fragment @Q of @Q, and one that leaves out @Q of @Q"#,
        |w, a| {
            let entries = [
                format!("{}#fragments/{}", a.get(3), a.get(2)),
                format!("{}#fragments/{}", a.get(5), a.get(4)),
            ];
            match a.get(1) {
                "a profile of the project" => w.d.library.profile_extra.push((
                    "developer".to_owned(),
                    format!("exclude_fragments: [{}, {}]\n", entries[0], entries[1]),
                )),
                _ => {
                    let table = serde_json::json!({ "developer": entries }).to_string();
                    w.d.settings
                        .insert(worker_config::LEAVE_OUT_BY_ROLE.to_owned(), table);
                }
            }
            Ok(())
        },
    );
}

fn when_sentences(t: &mut Vec<Sentence>) {
    sentence(t, r#"Alice starts a worker of her own"#, |w, _| {
        default_library(w)?;
        start(w, OWN, "developer")
    });
    sentence(
        t,
        r#"Alice starts a worker of her own in a role with a profile that names @Q"#,
        |w, a| {
            // The bundles and the entry that the scenario set are the library; the role is made here.
            w.d.library.role("developer", &[a.get(1)]);
            w.write_library("developer")?;
            start(w, OWN, "developer")
        },
    );
    sentence(
        t,
        r#"@Q is replaced by a version that brings the fragment @Q instead"#,
        |w, a| {
            brings(w, a.get(1), &[a.get(2)]);
            // The program is written where the next start finds it.
            w.d.write_files();
            Ok(())
        },
    );
    sentence(
        t,
        r#"Alice starts another worker in the role @Q"#,
        |w, a| start(w, ANOTHER, a.get(1)),
    );
    sentence(
        t,
        r#"Alice starts a worker of her own in each of the two roles"#,
        |w, _| {
            start(w, OWN, "developer")?;
            start(w, ANOTHER, "reviewer")
        },
    );
    sentence(
        t,
        r#"she starts a worker of her own in each of the two roles again"#,
        |w, _| {
            start(w, THIRD, "developer")?;
            start(w, FOURTH, "reviewer")
        },
    );
    sentence(
        t,
        r#"Alice's own settings leave @Q out for the role @Q"#,
        |w, a| {
            let table = serde_json::json!({ a.get(2): [a.get(1)] }).to_string();
            w.d.settings
                .insert(worker_config::COMPANIONS_LEFT_OUT.to_owned(), table);
            w.d.write_files();
            Ok(())
        },
    );
}

fn then_sentences(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the agent was given @Q, from the bundle @Q"#,
        |w, a| {
            let worker = w.cur.clone();
            let from: Vec<String> = given(w, &worker)?
                .into_iter()
                .filter(|(name, _)| name == a.get(1))
                .map(|(_, bundle)| bundle)
                .collect();
            expect(from == [a.get(2).to_owned()], || {
                format!(
                    "{} was given from {from:?}, not from {}",
                    a.get(1),
                    a.get(2)
                )
            })
        },
    );
    sentence(t, r#"the agent was given @Q"#, |w, a| {
        let worker = w.cur.clone();
        expect(was_given(w, &worker, a.get(1))?, || {
            format!("it was not given {}", a.get(1))
        })
    });
    sentence(t, r#"that agent was given @Q and not @Q"#, |w, a| {
        let worker = w.cur.clone();
        expect(was_given(w, &worker, a.get(1))?, || {
            format!("it was not given {}", a.get(1))
        })?;
        expect(!was_given(w, &worker, a.get(2))?, || {
            format!("it was given {}", a.get(2))
        })
    });
    sentence(t, r#"both agents were given @Q"#, |w, a| {
        for role in ["developer", "reviewer"] {
            let worker = worker_in(w, role)?;
            expect(was_given(w, &worker, a.get(1))?, || {
                format!("the agent in {role} was not given {}", a.get(1))
            })?;
        }
        Ok(())
    });
    sentence(
        t,
        r#"the agent in @Q was given @Q, and the agent in @Q was not"#,
        |w, a| {
            let (first, second) = (worker_in(w, a.get(1))?, worker_in(w, a.get(3))?);
            expect(was_given(w, &first, a.get(2))?, || {
                format!("the agent in {} was not given {}", a.get(1), a.get(2))
            })?;
            expect(!was_given(w, &second, a.get(2))?, || {
                format!("the agent in {} was given {}", a.get(3), a.get(2))
            })
        },
    );
    sentence(
        t,
        r#"her terminal says that a project's files do not say this, and where it belongs"#,
        |w, _| {
            let screen = screen(w, &w.cur);
            expect(
                screen.contains("a project's files do not say this")
                    && screen.contains("companions.left-out"),
                || format!("her terminal does not say it: {screen}"),
            )
        },
    );
}

fn then_who_was_given(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the agent was started, and was given the bundle of @Q"#,
        |w, a| {
            let worker = w.cur.clone();
            expect(!w.runs_of(&worker).is_empty(), || {
                "the agent was not started".to_owned()
            })?;
            let wanted = format!("bin-companion-{}", a.get(1));
            expect(given(w, &worker)?.iter().any(|(_, b)| *b == wanted), || {
                format!("it was not given the bundle {wanted}")
            })
        },
    );
    sentence(
        t,
        r#"her terminal warns that @Q is registered and its program is missing"#,
        |w, a| {
            let screen = screen(w, &w.cur);
            expect(
                screen.contains(a.get(1)) && screen.contains("not installed"),
                || format!("her terminal does not warn of {}: {screen}", a.get(1)),
            )
        },
    );
    sentence(t, r#"the agent was given @Q and @Q, and not @Q"#, |w, a| {
        let worker = w.cur.clone();
        for name in [a.get(1), a.get(2)] {
            expect(was_given(w, &worker, name)?, || {
                format!("it was not given {name}")
            })?;
        }
        expect(!was_given(w, &worker, a.get(3))?, || {
            format!("it was given {}", a.get(3))
        })
    });
    sentence(
        t,
        r#"the entry that found nothing is no error, and the start is not refused"#,
        |w, _| {
            let screen = screen(w, &w.cur);
            expect(!w.runs_of(&w.cur).is_empty(), || {
                format!("the agent was not started: {screen}")
            })?;
            expect(!screen.contains("refused"), || {
                format!("the start was refused: {screen}")
            })
        },
    );
    sentence(
        t,
        r#"@Q is placed among the bundles' fragments, by name, as if @Q were a bundle of the project"#,
        |w, a| {
            let worker = w.cur.clone();
            let order: Vec<String> = given(w, &worker)?.into_iter().map(|(n, _)| n).collect();
            let mut by_name = order.clone();
            by_name.sort();
            expect(
                order == by_name && order.iter().any(|n| n == a.get(1)),
                || format!("the fragments were given in the order {order:?}"),
            )
        },
    );
    sentence(
        t,
        r#"the agent was started, and it was not refused"#,
        |w, _| {
            let screen = screen(w, &w.cur);
            expect(!w.runs_of(&w.cur).is_empty(), || {
                format!("the agent was not started: {screen}")
            })?;
            expect(!screen.contains("refused"), || {
                format!("the start was refused: {screen}")
            })
        },
    );
}

fn then_agents_and_screens(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"her terminal says that the guidance of @Q is missing, and why"#,
        |w, a| {
            let screen = screen(w, &w.cur);
            expect(
                screen.contains(&format!(
                    "the guidance of the companion {} is missing: its program",
                    a.get(1)
                )),
                || format!("her terminal does not say it: {screen}"),
            )
        },
    );
    sentence(t, r#"@Q was not run"#, |w, a| {
        // That nothing ran is only something to say of a start that happened: a program that starts nothing runs no companion either.
        expect(!w.runs_of(&w.cur).is_empty(), || {
            "the agent was not started, so that nothing can be said of what ran".to_owned()
        })?;
        let name = a
            .get(1)
            .strip_prefix("ctxloom-companion-")
            .ok_or_else(|| wrong("the program is not named as a companion's"))?;
        let c =
            w.d.companions
                .iter()
                .find(|c| c.name == name)
                .ok_or_else(|| wrong(format!("no companion {name} was set up")))?;
        expect(!c.ran_file(&w.d.bin).exists(), || {
            format!("{} was run", a.get(1))
        })
    });
}
