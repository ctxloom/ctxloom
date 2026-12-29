//! The sentences of the scenarios that look at the library (LIB-SHOW-001): the commands that list, find and show the items of each kind,
//! as Alice runs them in her project, and what they print. The library is the files that the scenario writes, as her editor would.

use serde_json::Value;

use super::{sentence, Sentence};
use crate::reasons::{expect, wrong, Check, Failure};
use crate::world::World;

const ROLE: &str = "developer";

/// The kinds of item that these commands serve, as the scenarios name them.
const KINDS: [&str; 4] = ["fragment", "command", "skill", "server"];

impl World {
    /// Writes the library whole, with a role that names its bundles (a library with no role is a fault of its file).
    fn write_looked_library(&mut self) -> Check {
        let names: Vec<String> = self
            .d
            .library
            .bundles
            .iter()
            .map(|(n, _)| n.clone())
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        self.d.library.role(ROLE, &names);
        self.write_library(ROLE)
    }

    /// Runs one command of the person's, in her project, asking for what a reader reads (JSON), or for the text where she says so.
    fn look(&mut self, words: &[&str], format: &str) -> Result<crate::driver::Ran, Failure> {
        let mut args: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
        args.extend(["--format".to_owned(), format.to_owned()]);
        let ran = self.d.run(&args)?;
        self.looking.answers.push((words.join(" "), ran.clone()));
        Ok(ran)
    }

    fn looked_item(&self) -> Result<(String, String), Failure> {
        self.looking
            .item
            .clone()
            .ok_or_else(|| wrong("the scenario names no item to look at"))
    }
}

/// The names that a JSON list or search answer holds, each with its bundle.
fn names_of(answer: &str) -> Result<Vec<(String, String)>, Failure> {
    let value: Value = serde_json::from_str(answer)
        .map_err(|e| wrong(format!("the answer is no JSON ({e}): {answer}")))?;
    let rows = value
        .as_array()
        .ok_or_else(|| wrong(format!("the answer is no list: {answer}")))?;
    Ok(rows
        .iter()
        .map(|row| {
            (
                row["name"].as_str().unwrap_or_default().to_owned(),
                row["bundle"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect())
}

/// Where the file of an item lies in the project, as the library keeps its bundles.
fn file_of(w: &World, kind: &str, bundle: &str, name: &str) -> std::path::PathBuf {
    let below = match kind {
        "fragment" => format!("fragments/{name}.md"),
        "command" => format!("prompts/{name}.md"),
        "skill" => format!("skills/{name}/SKILL.md"),
        _ => format!("mcp/{name}.yaml"),
    };
    w.d.project
        .join(".ctxloom/content/bundles/v2")
        .join(bundle)
        .join(below)
}

pub fn add(t: &mut Vec<Sentence>) {
    given(t);
    when(t);
    then(t);
    roles(t);
    roles_then(t);
    roles_given(t);
    names(t);
}

/// `role show NAME` as a reader reads it: its items.
fn role_items(w: &mut World, role: &str) -> Result<Vec<Value>, Failure> {
    let ran = w.look(&["role", "show", role], "json")?;
    expect(ran.succeeded(), || {
        format!("role show failed: {}", ran.said())
    })?;
    let shown: Value = serde_json::from_str(&ran.stdout)
        .map_err(|e| wrong(format!("role show is no JSON ({e}): {}", ran.stdout)))?;
    Ok(shown["items"].as_array().cloned().unwrap_or_default())
}

fn find<'a>(items: &'a [Value], kind: &str, name: &str) -> Option<&'a Value> {
    items
        .iter()
        .find(|i| i["kind"] == kind && i["name"].as_str().is_some_and(|n| n.ends_with(name)))
}

/// The file that an agent's program was started with after `flag`, as text.
fn started_with(w: &World, worker: &str, flag: &str) -> String {
    let starts = w.agent(worker).events_of("start");
    let args: Vec<String> = starts
        .last()
        .and_then(|e| e["args"].as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .and_then(|file| std::fs::read_to_string(file).ok())
        .unwrap_or_default()
}

/// The files of the home of `worker`, by path under it.
fn home_of(w: &World, worker: &str) -> Vec<String> {
    let home = w.d.data.join("workers").join(worker).join("home");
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

fn roles(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a registered companion @Q that brings a fragment and a hook"#,
        |w, a| {
            if !w.d.companions.iter().any(|c| c.name == a.get(1)) {
                w.d.companions
                    .push(crate::library_fixture::Companion::new(a.get(1)));
            }
            let c =
                w.d.companions
                    .iter_mut()
                    .find(|c| c.name == a.get(1))
                    .expect("just made");
            c.fragments = vec![("tasks".to_owned(), super::library::text_of("tasks"))];
            c.more =
                "  hooks:\n    pre_shell:\n      - command: acme-check\n        args: [--fast]\n"
                    .to_owned();
            Ok(())
        },
    );
    sentence(
        t,
        r#"a role @Q whose profile names a bundle that brings a command, a skill and a server"#,
        |w, a| {
            w.d.library = Default::default();
            w.d.library
                .fragment("house", "naming", &super::library::text_of("naming"));
            w.d.library
                .commands
                .push(("house".to_owned(), "plan".to_owned()));
            w.d.library
                .skills
                .push(("house".to_owned(), "review".to_owned()));
            w.d.library
                .servers
                .push(("house".to_owned(), "search".to_owned()));
            w.d.library.role(a.get(1), &["house"]);
            w.write_library(a.get(1))
        },
    );
}

fn roles_then(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the output lists these five items, each with the bundle it comes from"#,
        |w, _| {
            let items = role_items(w, "developer")?;
            for (kind, name, bundle) in [
                ("fragment", "tasks", "bin-companion-acme"),
                ("hook", "pre_shell/0", "bin-companion-acme"),
                ("command", "plan", "house"),
                ("skill", "review", "house"),
                ("server", "search", "house"),
            ] {
                let item = find(&items, kind, name)
                    .ok_or_else(|| wrong(format!("the {kind} {name} is not listed: {items:?}")))?;
                expect(
                    item["bundle"].as_str().is_some_and(|b| b.ends_with(bundle)),
                    || format!("the {kind} {name} is not of the bundle {bundle}: {item}"),
                )?;
            }
            Ok(())
        },
    );
    sentence(t, r#"it says what the hook and the server run"#, |w, _| {
        let items = role_items(w, "developer")?;
        let runs = |kind: &str, name: &str| {
            find(&items, kind, name)
                .and_then(|i| i["runs"].as_str())
                .map(str::to_owned)
        };
        expect(
            runs("hook", "pre_shell/0").as_deref() == Some("acme-check --fast"),
            || format!("the hook does not say what it runs: {items:?}"),
        )?;
        expect(
            runs("server", "search").as_deref() == Some("touch never-run"),
            || format!("the server does not say what it runs: {items:?}"),
        )
    });
}

fn roles_given(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the agent was given what the output lists, and no more"#,
        |w, _| {
            let worker = w.cur.clone();
            let items = role_items(w, "developer")?;
            let given = |kind: &str| -> Vec<String> {
                items
                    .iter()
                    .filter(|i| i["kind"] == kind && i["state"] == "given")
                    .filter_map(|i| i["name"].as_str().map(str::to_owned))
                    .collect()
            };
            // The fragments: the blocks of its guidance, by their names.
            let text = w.given_to(&worker)?;
            let mut blocks: Vec<String> = super::library::blocks(&text)
                .into_iter()
                .map(|(name, _)| super::library::item_of(&name).to_owned())
                .collect();
            let mut listed = given("fragment");
            blocks.sort();
            listed.sort();
            expect(blocks == listed, || {
                format!("the agent was given the fragments {blocks:?}, the output lists {listed:?}")
            })?;
            // The servers, the hooks, the commands and the skills: what its program's files hold.
            let servers = started_with(w, &worker, "--mcp-config");
            for item in items.iter().filter(|i| i["kind"] == "server") {
                let name = item["name"].as_str().unwrap_or_default();
                expect(
                    servers.contains(&format!("\"{name}\"")) == (item["state"] == "given"),
                    || {
                        format!(
                            "the server {name} is {} and the agent's servers are {servers}",
                            item["state"]
                        )
                    },
                )?;
            }
            let hooks = started_with(w, &worker, "--settings");
            expect(
                hooks.contains("acme-check") != given("hook").is_empty(),
                || {
                    format!(
                        "the hooks listed as given: {:?}; the agent's hooks: {hooks}",
                        given("hook")
                    )
                },
            )?;
            let files = home_of(w, &worker);
            for (kind, folder, name) in [
                ("command", "commands/", "plan"),
                ("skill", "skills/", "review"),
            ] {
                let has = files
                    .iter()
                    .any(|f| f.starts_with(folder) && f.contains(name));
                expect(has != given(kind).is_empty(), || {
                    format!("the {kind} {name}: listed as given {:?}, in the agent's home {has}: {files:?}", given(kind))
                })?;
            }
            Ok(())
        },
    );
    sentence(
        t,
        r#"@Q says that @Q is left out, by her settings"#,
        |w, a| {
            let role = a
                .get(1)
                .strip_prefix("ctxloom role show ")
                .unwrap_or(a.get(1))
                .to_owned();
            let items = role_items(w, &role)?;
            let item = find(&items, "companion", a.get(2)).ok_or_else(|| {
                wrong(format!("{} is not listed as left out: {items:?}", a.get(2)))
            })?;
            expect(
                item["state"] == "left_out"
                    && item["why"].as_str().is_some_and(|w| w.contains("settings")),
                || format!("the companion is not said left out by her settings: {item}"),
            )
        },
    );
}

fn given(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a bundle @Q with the (fragment|command|skill|server) @Q"#,
        |w, a| {
            let (bundle, kind, name) = (
                a.get(1).to_owned(),
                a.get(2).to_owned(),
                a.get(3).to_owned(),
            );
            w.d.library = Default::default();
            w.d.library.bundle(&bundle);
            match kind.as_str() {
                "fragment" => w.d.library.fragment(
                    &bundle,
                    &name,
                    &format!("TEXT-OF-{name}\n\nwith two lines"),
                ),
                "command" => w.d.library.commands.push((bundle.clone(), name.clone())),
                "skill" => w.d.library.skills.push((bundle.clone(), name.clone())),
                _ => w.d.library.servers.push((bundle.clone(), name.clone())),
            }
            w.looking = Default::default();
            w.looking.item = Some((kind, name));
            w.write_looked_library()
        },
    );
    sentence(
        t,
        r#"a fragment @Q that has the tag @Q, and a fragment @Q that has none"#,
        |w, a| {
            w.d.library = Default::default();
            w.d.library.fragment("house", a.get(1), "TEXT-WITH-A-TAG");
            if let Some((_, fragments)) = w.d.library.bundles.iter_mut().find(|(n, _)| n == "house")
            {
                fragments[0].tags = vec![a.get(2).to_owned()];
            }
            w.d.library.fragment("house", a.get(3), "TEXT-WITHOUT-ONE");
            w.looking = Default::default();
            w.write_looked_library()
        },
    );
}

fn when(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"Alice lists the items of that kind, and searches for @Q"#,
        |w, a| {
            let (kind, _) = w.looked_item()?;
            w.looking.answers.clear();
            w.look(&[&kind, "list"], "json")?;
            w.look(&[&kind, "search", a.get(1)], "json")?;
            Ok(())
        },
    );
    sentence(t, r#"Alice searches for the tag @Q"#, |w, a| {
        w.looking.answers.clear();
        w.look(&["fragment", "search", "--tag", a.get(1)], "json")?;
        Ok(())
    });
    sentence(t, r#"Alice searches for @Q"#, |w, a| {
        w.write_looked_library_if_none()?;
        w.looking.answers.clear();
        for kind in KINDS {
            w.look(&[kind, "search", a.get(1)], "text")?;
        }
        Ok(())
    });
}

fn then(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"both answers name the (fragment|command|skill|server) @Q and the bundle @Q"#,
        |w, a| {
            let (kind, name, bundle) = (a.get(1), a.get(2), a.get(3));
            let (looked, _) = w.looked_item()?;
            expect(looked == kind, || {
                format!("the scenario looked at {looked}s, not {kind}s")
            })?;
            expect(w.looking.answers.len() == 2, || {
                format!(
                    "{} answers, not the list and the search",
                    w.looking.answers.len()
                )
            })?;
            for (asked, ran) in &w.looking.answers {
                expect(ran.succeeded(), || {
                    format!("`{asked}` failed: {}", ran.said())
                })?;
                let found = names_of(&ran.stdout)?;
                // The bundle is named as the library names it: by its own name, with the library's prefix before it.
                expect(
                    found.iter().any(|(n, b)| n == name && b.ends_with(bundle)),
                    || {
                        format!(
                            "`{asked}` does not name the {kind} {name} of {bundle}: {}",
                            ran.stdout
                        )
                    },
                )?;
            }
            Ok(())
        },
    );
    sentence(
        t,
        r#"@Q of that item gives what its file has, byte for byte"#,
        |w, a| {
            expect(a.get(1) == "show", || {
                "the scenario says a command other than show".to_owned()
            })?;
            let (kind, name) = w.looked_item()?;
            let bundle =
                w.d.library
                    .bundles
                    .first()
                    .map(|(n, _)| n.clone())
                    .ok_or_else(|| wrong("no bundle was written"))?;
            let file = file_of(w, &kind, &bundle, &name);
            let on_disk = std::fs::read_to_string(&file)
                .map_err(|e| wrong(format!("{}: {e}", file.display())))?;
            let ran = w.look(&[&kind, "show", &name], "text")?;
            expect(ran.succeeded(), || format!("show failed: {}", ran.said()))?;
            expect(ran.stdout == on_disk, || {
                format!(
                    "show does not give {} byte for byte:\n{:?}\nagainst\n{:?}",
                    file.display(),
                    ran.stdout,
                    on_disk
                )
            })
        },
    );
    sentence(t, r#"the answer names @Q and not @Q"#, |w, a| {
        let (_, ran) = w
            .looking
            .answers
            .last()
            .ok_or_else(|| wrong("no search was run"))?;
        expect(ran.succeeded(), || {
            format!("the search failed: {}", ran.said())
        })?;
        let names: Vec<String> = names_of(&ran.stdout)?.into_iter().map(|(n, _)| n).collect();
        expect(names.iter().any(|n| n == a.get(1)), || {
            format!("{} is not found: {names:?}", a.get(1))
        })?;
        expect(!names.iter().any(|n| n == a.get(2)), || {
            format!("{} is found: {names:?}", a.get(2))
        })
    });
    sentence(t, r#"the output says that nothing was found"#, |w, _| {
        expect(!w.looking.answers.is_empty(), || {
            "no search was run".to_owned()
        })?;
        for (asked, ran) in &w.looking.answers {
            expect(ran.succeeded(), || {
                format!(
                    "`{asked}` failed, and finding nothing is no failure: {}",
                    ran.said()
                )
            })?;
            expect(ran.stdout.to_lowercase().contains("nothing found"), || {
                format!(
                    "`{asked}` does not say that nothing was found: {}",
                    ran.stdout
                )
            })?;
        }
        Ok(())
    });
}

impl World {
    /// A scenario that searches before any library was written gets one with a fragment that is not what it looks for.
    fn write_looked_library_if_none(&mut self) -> Check {
        if self.d.library.bundles.is_empty() {
            self.d.library.fragment("house", "plum", "TEXT-OF-PLUM");
            return self.write_looked_library();
        }
        Ok(())
    }
}

/// The sentences of a kept name that is made by command (LIB-NAME-001): refused, and nothing written.
fn names_by_command(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"Alice creates by command a bundle @Q with a hook"#,
        |w, a| {
            // The command is told to make the bundle and nothing else; a hook is no part of it: it is refused first, for its name.
            w.library_before = super::library::files_of(&w.d.project);
            w.cmd(&format!("ctxloom bundle create {}", a.get(1)))
        },
    );
    sentence(t, r#"it is refused, and nothing was written"#, |w, _| {
        let ran = w.last()?;
        expect(
            ran.code != Some(0) && ran.stderr.contains("kept for companions"),
            || {
                format!(
                    "it was not refused for the name: {:?} {}",
                    ran.code, ran.stderr
                )
            },
        )?;
        expect(
            super::library::files_of(&w.d.project) == w.library_before,
            || "a file of the project's library changed".to_owned(),
        )
    });
}

/// The sentences of the names that are kept for companions (LIB-NAME-001), as far as a list says them.
fn names(t: &mut Vec<Sentence>) {
    names_by_command(t);
    sentence(t, r#"no companion @Q is registered"#, |w, a| {
        w.d.companions.retain(|c| c.name != a.get(1));
        Ok(())
    });
    sentence(
        t,
        r#"a role @Q whose profile names the bundles @Q and @Q"#,
        |w, a| {
            w.d.library = Default::default();
            w.d.library
                .fragment(a.get(2), "naming", &super::library::text_of("naming"));
            w.d.library.role(a.get(1), &[a.get(2), a.get(3)]);
            w.write_library(a.get(1))
        },
    );
    sentence(
        t,
        r#"Alice writes by hand a bundle @Q with a hook"#,
        |w, a| {
            let dir =
                w.d.project
                    .join(".ctxloom/content/bundles/v2")
                    .join(a.get(1));
            std::fs::create_dir_all(dir.join("hooks/pre_shell"))
                .map_err(|e| wrong(e.to_string()))?;
            std::fs::write(
                dir.join("bundle.yaml"),
                "schema_version: 4\nversion: 1.0.0\n",
            )
            .map_err(|e| wrong(e.to_string()))?;
            std::fs::write(
                dir.join("hooks/pre_shell/check.yaml"),
                "command: kept-hook\n",
            )
            .map_err(|e| wrong(e.to_string()))
        },
    );
    sentence(
        t,
        r#"@Q says that the name is kept for companions"#,
        |w, a| {
            let words = a
                .get(1)
                .strip_prefix("ctxloom ")
                .unwrap_or(a.get(1))
                .to_owned();
            let words: Vec<&str> = words.split(' ').collect();
            let ran = w.look(&words, "json")?;
            expect(ran.succeeded(), || {
                format!("`{}` failed: {}", a.get(1), ran.said())
            })?;
            expect(ran.stdout.contains("kept for companions"), || {
                format!(
                    "`{}` does not say that the name is kept for companions: {}",
                    a.get(1),
                    ran.stdout
                )
            })
        },
    );
    sentence(
        t,
        r#"Alice starts a worker of her own in the role @Q with @Q"#,
        |w, a| {
            w.cur = super::library::OWN.to_owned();
            w.start_own_with(super::library::OWN, a.get(1), &[a.get(2).trim_matches('"')])
        },
    );
    sentence(
        t,
        r#"her terminal says that the name is kept for companions"#,
        |w, _| {
            let name = w.cur.clone();
            let screen = w
                .workers
                .get(&name)
                .and_then(|s| s.terminal.as_ref())
                .map(crate::driver::Terminal::screen)
                .unwrap_or_default();
            expect(screen.contains("kept for companions"), || {
                format!("her terminal does not say that the name is kept for companions: {screen}")
            })
        },
    );
    sentence(
        t,
        r#"the agent was given the bundle @Q, and not that hook"#,
        |w, a| {
            let worker = w.cur.clone();
            let text = w.given_to(&worker)?;
            expect(text.contains(&super::library::text_of("naming")), || {
                format!("the agent was not given the bundle {}: {text}", a.get(1))
            })?;
            let hooks = started_with(w, &worker, "--settings");
            expect(!hooks.contains("kept-hook"), || {
                format!("the agent was given the hook: {hooks}")
            })
        },
    );
}
