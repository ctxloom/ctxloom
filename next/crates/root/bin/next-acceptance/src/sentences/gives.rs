//! The sentences of the rules about what a role gives that read what the agent's home holds: its servers and its commands. What the
//! scenario sets up is the project's library as files (`library_fixture`), and what the agent was given is what its program's home has.

use super::library::{alice_trusts_her_project, files_of, start_own, text_of};
use super::{sentence, Sentence};
use crate::reasons::{expect, wrong};
use crate::world::World;

/// Every file of the home of the worker `name`, by its path under the home.
fn home_files(w: &World, name: &str) -> Vec<String> {
    let home = w.d.data.join("workers").join(name).join("home");
    let mut found = Vec::new();
    let mut todo = vec![home.clone()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            match path.is_dir() {
                true => todo.push(path),
                false => found.push(
                    path.strip_prefix(&home)
                        .unwrap_or(&path)
                        .display()
                        .to_string(),
                ),
            }
        }
    }
    found
}

/// The servers that the agent's program was given, by name.
fn servers_of(w: &World, name: &str) -> Vec<String> {
    let file =
        w.d.data
            .join("workers")
            .join(name)
            .join("home/ctxloom-mcp.json");
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|doc| doc.get("mcpServers").and_then(|s| s.as_object().cloned()))
        .map(|servers| servers.keys().cloned().collect())
        .unwrap_or_default()
}

pub fn add(t: &mut Vec<Sentence>) {
    profiles(t);
    commands(t);
    crash(t);
}

/// A role with profiles that reach bundles, single items, tags and parents.
fn profiles(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the bundle @Q with the fragments @Q, @Q and @Q, and the server @Q"#,
        |w, a| {
            w.d.library = Default::default();
            for name in [a.get(2), a.get(3), a.get(4)] {
                w.d.library.fragment(a.get(1), name, &text_of(name));
            }
            w.d.library
                .servers
                .push((a.get(1).to_owned(), a.get(5).to_owned()));
            Ok(())
        },
    );
    sentence(
        t,
        r#"a profile @Q that names the bundle @Q and leaves out its fragment @Q"#,
        |w, a| {
            w.d.library.profiles.push((
                a.get(1).to_owned(),
                format!(
                    "bundles: [{}]\nexclude_fragments: [{}#fragments/{}]\n",
                    a.get(2),
                    a.get(2),
                    a.get(3)
                ),
            ));
            Ok(())
        },
    );
    sentence(
        t,
        r#"a profile @Q with the parent @Q, which names the fragment @Q of @Q and the tag @Q"#,
        |w, a| {
            w.d.library.profiles.push((
                a.get(1).to_owned(),
                format!(
                    "parents: [{}]\nfragments:\n  - {}#fragments/{}\nselect_tags: [{}]\n",
                    a.get(2),
                    a.get(4),
                    a.get(3),
                    a.get(5)
                ),
            ));
            Ok(())
        },
    );
    sentence(
        t,
        r#"Alice starts a worker of her own in a role with the profile @Q"#,
        |w, a| {
            w.d.library
                .role_profiles
                .push(("developer".to_owned(), vec![a.get(1).to_owned()]));
            w.d.library.role("developer", &[]);
            w.write_library("developer")?;
            w.library_before = files_of(&w.d.project);
            // The project is her own, made by her: she has said yes to what it would run, so its server is given.
            alice_trusts_her_project(w)?;
            start_own(w, "developer")
        },
    );
    what_was_given(t);
}

/// What the agent of a role with profiles was, and was not, given.
fn what_was_given(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the agent was given @Q, @Q, @Q and the server @Q, each once"#,
        |w, a| {
            let given = w.given_to(&w.cur.clone())?;
            for name in [a.get(1), a.get(2), a.get(3)] {
                let times = given.matches(&text_of(name)).count();
                expect(times == 1, || {
                    format!("the text of {name} was given {times} times: {given}")
                })?;
            }
            let servers = servers_of(w, &w.cur.clone());
            let times = servers.iter().filter(|s| *s == a.get(4)).count();
            expect(times == 1, || {
                format!(
                    "the server {} was given {times} times: {servers:?}",
                    a.get(4)
                )
            })
        },
    );
    sentence(t, r#"it was not given @Q or @Q"#, |w, a| {
        let given = w.given_to(&w.cur.clone())?;
        for name in [a.get(1), a.get(2)] {
            expect(!given.contains(&text_of(name)), || {
                format!("{name} was given: {given}")
            })?;
        }
        Ok(())
    });
    sentence(t, r#"the files of the bundle @Q are unchanged"#, |w, a| {
        let mark = format!("v2/{}/", a.get(1));
        let (before, now) = (files_of(&w.d.project), &w.library_before);
        let of = |files: &[(std::path::PathBuf, Vec<u8>)]| {
            files
                .iter()
                .filter(|(p, _)| p.display().to_string().contains(&mark))
                .cloned()
                .collect::<Vec<_>>()
        };
        expect(of(&before) == of(now), || {
            format!("a file of the bundle {} changed", a.get(1))
        })
    });
}

/// A role whose profiles pick commands.
fn commands(t: &mut Vec<Sentence>) {
    sentence(t, r#"the bundle @Q with the commands @Q and @Q"#, |w, a| {
        if a.get(1) == "house" {
            w.d.library = Default::default();
        }
        w.d.library.bundle(a.get(1));
        for command in [a.get(2), a.get(3)] {
            w.d.library
                .commands
                .push((a.get(1).to_owned(), command.to_owned()));
        }
        Ok(())
    });
    sentence(
        t,
        r#"a profile @Q that names the bundle @Q and, of it, the command @Q only"#,
        |w, a| {
            w.d.library.profiles.push((
                a.get(1).to_owned(),
                format!(
                    "bundles: [{}]\ncommands: [{}#commands/{}]\n",
                    a.get(2),
                    a.get(2),
                    a.get(3)
                ),
            ));
            Ok(())
        },
    );
    sentence(t, r#"a profile @Q that names the bundle @Q"#, |w, a| {
        w.d.library
            .profiles
            .push((a.get(1).to_owned(), format!("bundles: [{}]\n", a.get(2))));
        Ok(())
    });
    sentence(t, r#"a role @Q with the profiles @Q and @Q"#, |w, a| {
        w.d.library.role_profiles.push((
            a.get(1).to_owned(),
            vec![a.get(2).to_owned(), a.get(3).to_owned()],
        ));
        w.d.library.role(a.get(1), &[]);
        w.write_library(a.get(1))?;
        w.library_before = files_of(&w.d.project);
        // The project is her own, made by her: she has said yes to what it would run, so what can run (its commands) is given.
        alice_trusts_her_project(w)?;
        Ok(())
    });
    sentence(
        t,
        r#"the agent was given the commands @Q, @Q and @Q"#,
        |w, a| {
            let files = home_files(w, &w.cur.clone());
            for command in [a.get(1), a.get(2), a.get(3)] {
                expect(
                    files.iter().any(|f| {
                        f.starts_with("commands/") && f.ends_with(&format!("-{command}.md"))
                    }),
                    || format!("the command {command} was not given: {files:?}"),
                )?;
            }
            Ok(())
        },
    );
    sentence(t, r#"it was not given the command @Q"#, |w, a| {
        let files = home_files(w, &w.cur.clone());
        let name = a.get(1);
        expect(
            !files
                .iter()
                .any(|f| f.starts_with("commands/") && f.ends_with(&format!("-{name}.md"))),
            || format!("the command {name} was given: {files:?}"),
        )
    });
}

/// A child that goes on after a crash, when what its role gives has changed since it was opened.
fn crash(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a child @Q in a role whose profile names the fragments @Q and @Q"#,
        |w, a| {
            w.d.library = Default::default();
            for name in [a.get(2), a.get(3)] {
                w.d.library.fragment("house", name, &text_of(name));
            }
            w.d.library.role("developer", &["house"]);
            w.d.library.profile_extra.push((
                "developer".to_owned(),
                format!(
                    "fragments:\n  - house#fragments/{}\n  - house#fragments/{}\n",
                    a.get(2),
                    a.get(3)
                ),
            ));
            w.write_library("developer")?;
            w.cur = a.get(1).to_owned();
            Ok(())
        },
    );
    sentence(t, r#"the fragment @Q has been removed since"#, |w, a| {
        let file = w.d.project.join(format!(
            ".ctxloom/content/bundles/v2/house/fragments/{}.md",
            a.get(1)
        ));
        std::fs::remove_file(&file).map_err(|e| wrong(e.to_string()))
    });
    sentence(
        t,
        r#"a new run of @Q was started, whose agent was given @Q"#,
        |w, a| {
            let _ = w.agent(a.get(1)).wait("a new run's start", |events| {
                crate::world::runs_from(events).len() >= 2
            });
            w.settle();
            let given = w.given_to(a.get(1))?;
            expect(
                w.runs_of(a.get(1)).len() >= 2 && given.contains(&text_of(a.get(2))),
                || {
                    format!(
                        "{} runs; the last was given: {given}",
                        w.runs_of(a.get(1)).len()
                    )
                },
            )
        },
    );
    sentence(
        t,
        r#"Alice's inbox says that @Q goes on without @Q"#,
        |w, a| {
            let until = std::time::Instant::now() + w.list_wait;
            loop {
                let entries = w.inbox()?;
                let found = entries.iter().any(|e| {
                    e.from == a.get(1)
                        && e.what.contains("goes on without")
                        && e.what.contains(a.get(2))
                });
                if found || std::time::Instant::now() >= until {
                    return expect(found, || {
                        format!(
                            "the inbox does not say it: {:?}",
                            entries.iter().map(|e| e.what.clone()).collect::<Vec<_>>()
                        )
                    });
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        },
    );
}
