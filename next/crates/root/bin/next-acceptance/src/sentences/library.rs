//! The sentences of library.feature that ctxloom-next fulfils so far: a project's library is files that a scenario writes (as Alice's editor
//! does), a worker is started in a role of its `agents:`, and what its agent was given is read from the stand-in that received it.

use super::{sentence, Sentence};
use crate::reasons::{expect, wrong, Check};
use crate::world::World;

pub(super) const OWN: &str = "amber-quiet-heron";
const CHILD: &str = "brisk-copper-moth";

/// The text each fragment has in these scenarios, and the text Alice leaves it with when she edits it.
pub(super) fn text_of(name: &str) -> String {
    format!("TEXT-OF-{}", name.to_uppercase())
}

pub(super) fn edited_text_of(name: &str) -> String {
    format!("TEXT-OF-{}-AS-ALICE-LEFT-IT", name.to_uppercase())
}

impl World {
    /// Writes the project's library, whole, and says that its role is the project's and no file of the data directory's.
    pub(super) fn write_library(&mut self, role: &str) -> Check {
        self.d.ensure_project();
        self.role(role);
        if !self.d.library_roles.iter().any(|r| r == role) {
            self.d.library_roles.push(role.to_owned());
        }
        self.d.library.write(&self.d.project);
        Ok(())
    }

    fn commit_all(&self, message: &str) -> Check {
        self.d.git(&self.d.project, &["add", "-A"])?;
        self.d
            .git(&self.d.project, &["commit", "-q", "-m", message])
            .map(|_| ())
    }

    /// The text of what the agent of `worker` was given at its start, as its last life says it.
    pub(super) fn given_to(&self, worker: &str) -> Result<String, crate::reasons::Failure> {
        let runs = self.runs_of(worker);
        let run = runs
            .last()
            .ok_or_else(|| wrong(format!("the agent of {worker} was never started")))?;
        Ok(run.guidance.join("\n"))
    }
}

/// The blocks of a text that was given, as `(name, text)`: `<fragment name="...">`, a newline, the text, a newline, `</fragment>`.
pub(super) fn blocks(given: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = given;
    while let Some(at) = rest.find("<fragment name=\"") {
        let after = &rest[at + "<fragment name=\"".len()..];
        let Some((name, body)) = after.split_once("\">\n") else {
            break;
        };
        // The text ends at the first end mark that is a line of its own: a mark inside the text is escaped.
        let Some((text, tail)) = body.split_once("\n</fragment>") else {
            break;
        };
        found.push((name.to_owned(), text.to_owned()));
        rest = tail;
    }
    found
}

/// The part of a block's name that names the fragment: after `#`, without the folder `fragments/` of a full reference.
pub(super) fn item_of(name: &str) -> &str {
    let item = name.rsplit_once('#').map_or(name, |(_, item)| item);
    item.strip_prefix("fragments/").unwrap_or(item)
}

fn project_kind(w: &mut World, kind: &str) -> Check {
    match kind {
        "a project under version control" => w.commit_all("the library"),
        "a project whose version control ignores \".ctxloom\"" => {
            std::fs::write(w.d.project.join(".gitignore"), ".ctxloom/\n")
                .map_err(|e| wrong(e.to_string()))?;
            w.commit_all("ignore the library")
        }
        _ => {
            w.d.without_version_control();
            Ok(())
        }
    }
}

pub(super) fn start_own(w: &mut World, role: &str) -> Check {
    w.cur = OWN.to_owned();
    w.start_own_asking(OWN, role)
}

pub(super) fn edit(w: &mut World, fragment: &str) -> Check {
    let text = edited_text_of(fragment);
    for (_, fragments) in &mut w.d.library.bundles {
        for f in fragments.iter_mut().filter(|f| f.name == fragment) {
            f.text = text.clone();
        }
    }
    w.d.library.write(&w.d.project);
    Ok(())
}

pub fn add(t: &mut Vec<Sentence>) {
    given(t);
    when(t);
    then(t);
}

fn given(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a role @Q with the fragments @Q and @Q, and the file of @Q has the premise @Q"#,
        |w, a| {
            let (role, first, second, premised, premise) = (
                a.get(1),
                a.get(2),
                a.get(3),
                a.get(4).to_owned(),
                a.get(5).to_owned(),
            );
            w.d.library = Default::default();
            for name in [first, second] {
                w.d.library.fragment("house", name, &text_of(name));
            }
            if let Some((_, fragments)) = w.d.library.bundles.iter_mut().find(|(n, _)| n == "house")
            {
                for f in fragments.iter_mut().filter(|f| f.name == premised) {
                    f.premise = Some(premise.clone());
                }
            }
            w.d.library.role(role, &["house"]);
            w.write_library(role)
        },
    );
    sentence(
        t,
        r#"(a project under version control|a project whose version control ignores "\.ctxloom"|a project without version control) with a role @Q that has the fragment @Q"#,
        |w, a| {
            let (kind, role, fragment) = (a.get(1).to_owned(), a.get(2), a.get(3));
            w.d.library = Default::default();
            w.d.library.fragment("house", fragment, &text_of(fragment));
            w.d.library.role(role, &["house"]);
            w.write_library(role)?;
            project_kind(w, &kind)
        },
    );
    sentence(
        t,
        r#"Alice's own worker @Q that was started in the folder of that project"#,
        |w, a| {
            if a.get(1) != OWN {
                return Err(wrong(format!(
                    "the scenario's worker is {OWN}, not {}",
                    a.get(1)
                )));
            }
            start_own(w, "developer")
        },
    );
    sentence(
        t,
        r#"Alice's own worker @Q in a project whose role @Q has the fragment @Q"#,
        |w, a| {
            let (role, fragment) = (a.get(2).to_owned(), a.get(3).to_owned());
            w.d.library = Default::default();
            w.d.library
                .fragment("house", &fragment, &text_of(&fragment));
            w.d.library.role(&role, &["house"]);
            w.write_library(&role)?;
            w.commit_all("the library")?;
            start_own(w, &role)
        },
    );
    sentence(
        t,
        r#"the bundle @Q with the fragments @Q and @Q, and the bundle @Q with the fragment @Q"#,
        |w, a| {
            w.d.library = Default::default();
            for (bundle, fragment) in [(1, 2), (1, 3), (4, 5)] {
                let (bundle, fragment) = (a.get(bundle).to_owned(), a.get(fragment).to_owned());
                // The same fragment name in two bundles has a text of its own in each.
                let text = format!("{}-IN-{}", text_of(&fragment), bundle.to_uppercase());
                w.d.library.fragment(&bundle, &fragment, &text);
            }
            Ok(())
        },
    );
    sentence(
        t,
        r#"a role @Q with a profile that names both bundles"#,
        |w, a| {
            let names: Vec<String> = w.d.library.bundles.iter().map(|(n, _)| n.clone()).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            w.d.library.role(a.get(1), &names);
            w.write_library(a.get(1))
        },
    );
    sentence(
        t,
        r#"a role @Q with the fragments @Q, whose text has @Q in the middle, and @Q"#,
        |w, a| {
            w.d.library = Default::default();
            let middle = a.get(3).to_owned();
            w.d.library
                .fragment("house", a.get(2), &format!("BEFORE {middle} AFTER"));
            w.d.library.fragment("house", a.get(4), &text_of(a.get(4)));
            w.d.library.role(a.get(1), &["house"]);
            w.write_library(a.get(1))
        },
    );
}

fn when(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"Alice edits @Q by hand, and starts a worker of her own in the role @Q"#,
        |w, a| {
            edit(w, a.get(1))?;
            start_own(w, a.get(2))
        },
    );
    sentence(
        t,
        r#"Alice edits @Q by hand there, and does not commit it"#,
        |w, a| edit(w, a.get(1)),
    );
    sentence(
        t,
        r#"the agent of @Q launches (a|another) child in the role @Q"#,
        |w, a| {
            if a.get(1) != OWN {
                return Err(wrong(format!("the scenario's orchestrator is {OWN}")));
            }
            w.try_launch_child(CHILD, a.get(3), "stand by")?;
            // "Its agent" is the child's from here.
            w.cur = CHILD.to_owned();
            Ok(())
        },
    );
    sentence(
        t,
        r#"a child @Q of it has changed @Q in its own worktree, and committed that"#,
        |w, a| {
            w.cur = a.get(1).to_owned();
            w.try_launch_child(a.get(1), "developer", "stand by")?;
            let folder = child_folder(w, a.get(1))?;
            let file = folder.join(format!(
                ".ctxloom/content/bundles/v2/house/fragments/{}.md",
                a.get(2)
            ));
            expect(file.exists(), || {
                format!("the child's worktree has no library at {}", file.display())
            })?;
            std::fs::write(&file, format!("{}\n", "TEXT CHANGED BY THE CHILD"))
                .map_err(|e| wrong(e.to_string()))?;
            w.d.git(&folder, &["add", "-A"])?;
            w.d.git(&folder, &["commit", "-q", "-m", "the child's change"])
                .map(|_| ())
        },
    );
}

/// Where the child works: the folder its agent was started in.
fn child_folder(w: &World, name: &str) -> Result<std::path::PathBuf, crate::reasons::Failure> {
    let starts = w.agent(name).events_of("start");
    let cwd = starts
        .last()
        .and_then(|e| e["cwd"].as_str())
        .ok_or_else(|| wrong(format!("the agent of {name} said no working folder")))?;
    Ok(std::path::PathBuf::from(cwd))
}

/// Every file under `.ctxloom` of the project, with what it holds: to see that nothing of the project was changed.
pub(super) fn files_of(project: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut found = Vec::new();
    let mut todo = vec![project.join(".ctxloom")];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            match path.is_dir() {
                true => todo.push(path),
                false => found.push((path.clone(), std::fs::read(&path).unwrap_or_default())),
            }
        }
    }
    found.sort();
    found
}

/// The settings of the home, as Alice's own: which projects they name as trusted.
fn trusted_projects(w: &World) -> Vec<String> {
    let text = std::fs::read_to_string(w.d.data.join("config.json")).unwrap_or_default();
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v["trust.projects"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|e| e["path"].as_str().map(str::to_owned))
        .collect()
}

/// Alice answers `project trust` for the project that she made herself, as she would: the command shows what the project would run and she
/// says yes.
pub(super) fn alice_trusts_her_project(w: &mut World) -> Check {
    let deadline = crate::driver::deadline();
    let terminal = w.d.terminal(&["project".into(), "trust".into()])?;
    w.extra_terminals.push(terminal);
    let terminal = w.extra_terminals.last_mut().expect("just pushed");
    terminal
        .wait(deadline, |s| s.contains("[y/N]"))
        .map_err(wrong)?;
    terminal.type_line("y").map_err(|e| wrong(e.to_string()))?;
    let pid = terminal.child.id();
    expect(w.d.wait_gone(pid, deadline), || {
        "`project trust` did not end after the answer".to_owned()
    })?;
    w.extra_terminals.pop();
    Ok(())
}

fn trust_given(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a cloned project that Alice does not trust, whose role @Q brings a hook and the server @Q"#,
        |w, a| {
            w.d.library = Default::default();
            w.d.library.fragment("house", "naming", &text_of("naming"));
            w.d.library.role(a.get(1), &["house"]);
            // What they would run is a command that leaves a mark: a mark that is there means that it ran.
            let mark = |what: &str| w.d.test.join(format!("ran-{what}")).display().to_string();
            w.d.library.hook = Some(("touch".to_owned(), mark("hook")));
            w.d.library.server = Some((a.get(2).to_owned(), "touch".to_owned(), mark("server")));
            w.write_library(a.get(1))?;
            w.library_before = files_of(&w.d.project);
            Ok(())
        },
    );
    sentence(t, r#"Alice runs "ctxloom project trust""#, |w, _| {
        let terminal = w.d.terminal(&["project".into(), "trust".into()])?;
        w.extra_terminals.push(terminal);
        let terminal = w.extra_terminals.last().expect("just pushed");
        terminal
            .wait(crate::driver::deadline(), |s| s.contains("[y/N]"))
            .map(|_| ())
            .map_err(wrong)
    });
    sentence(
        t,
        r#"the output shows what the hook and the server would run"#,
        |w, _| {
            let screen = w
                .extra_terminals
                .last()
                .map(|t| t.screen())
                .unwrap_or_default();
            expect(
                screen.contains("hook pre_shell: touch") && screen.contains("server search: touch"),
                || format!("it showed: {screen}"),
            )
        },
    );
    sentence(t, r#"neither of them has run"#, |w, _| {
        let ran: Vec<_> = ["ran-hook", "ran-server"]
            .into_iter()
            .filter(|m| w.d.test.join(m).exists())
            .collect();
        expect(ran.is_empty(), || format!("they ran: {ran:?}"))
    });
    sentence(t, r#"Alice (agrees|refuses)"#, |w, a| {
        let answer = if a.get(1) == "agrees" { "y" } else { "n" };
        let deadline = crate::driver::deadline();
        let terminal = w
            .extra_terminals
            .last_mut()
            .ok_or_else(|| wrong("Alice has no terminal of `project trust`"))?;
        terminal
            .type_line(answer)
            .map_err(|e| wrong(e.to_string()))?;
        let pid = terminal.child.id();
        expect(w.d.wait_gone(pid, deadline), || {
            "`project trust` did not end after the answer".to_owned()
        })?;
        // The command is over, and its end is no failure of what comes next: the terminal goes.
        let screen = w
            .extra_terminals
            .last()
            .map(|t| t.screen())
            .unwrap_or_default();
        w.extra_terminals.pop();
        if a.get(1) == "agrees" {
            expect(screen.contains("Trusted:"), || {
                format!("`project trust` did not say that it trusted the project: {screen}")
            })?;
        }
        Ok(())
    });
    sentence(t, r#"Alice has trusted the project"#, |w, _| {
        alice_trusts_her_project(w)
    });
    sentence(
        t,
        r#"the hook of the role @Q is changed to run another program"#,
        |w, a| {
            let mark = w.d.test.join("ran-later").display().to_string();
            w.d.library.hook = Some(("touch".to_owned(), mark));
            w.write_library(a.get(1))
        },
    );
    sentence(t, r#"Alice takes back her yes"#, |w, _| {
        let file = w.d.data.join("config.json");
        let text = std::fs::read_to_string(&file).map_err(|e| wrong(e.to_string()))?;
        let mut settings: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| wrong(e.to_string()))?;
        settings["trust.projects"] = serde_json::json!([]);
        std::fs::write(&file, settings.to_string()).map_err(|e| wrong(e.to_string()))
    });
    sentence(
        t,
        r#"she starts a worker of her own in the role @Q"#,
        |w, a| start_own(w, a.get(1)),
    );
}

fn then(t: &mut Vec<Sentence>) {
    trust_given(t);
    then_given(t);
    sentence(
        t,
        r#"its agent (was|was not) given the hook and the server @Q"#,
        |w, a| {
            let worker = w.cur.clone();
            let starts = w.agent(&worker).events_of("start");
            let args: Vec<String> = starts
                .last()
                .and_then(|e| e["args"].as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let after = |flag: &str| {
                args.iter()
                    .position(|a| a == flag)
                    .and_then(|i| args.get(i + 1))
                    .and_then(|file| std::fs::read_to_string(file).ok())
                    .unwrap_or_default()
            };
            let (hooks, servers) = (after("--settings"), after("--mcp-config"));
            let given = hooks.contains("touch") && servers.contains(a.get(2));
            expect(given == (a.get(1) == "was"), || {
                format!(
                    "the agent {} the hook and the server; the projects her settings name: {:?}; its hooks: {hooks}; its servers: {servers}",
                    if given { "was given" } else { "was not given" },
                    trusted_projects(w)
                )
            })
        },
    );
    sentence(
        t,
        r#"its agent was given the hook as it is now and the server @Q"#,
        |w, a| {
            let worker = w.cur.clone();
            let starts = w.agent(&worker).events_of("start");
            let args: Vec<String> = starts
                .last()
                .and_then(|e| e["args"].as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let after = |flag: &str| {
                args.iter()
                    .position(|a| a == flag)
                    .and_then(|i| args.get(i + 1))
                    .and_then(|file| std::fs::read_to_string(file).ok())
                    .unwrap_or_default()
            };
            let (hooks, servers) = (after("--settings"), after("--mcp-config"));
            expect(
                hooks.contains("ran-later") && servers.contains(a.get(1)),
                || format!("its hooks: {hooks}; its servers: {servers}"),
            )
        },
    );
    sentence(
        t,
        r#"Alice's own settings (name|do not name) the project as trusted"#,
        |w, a| {
            let named = trusted_projects(w)
                .iter()
                .any(|p| p.ends_with("project/.ctxloom"));
            expect(named == (a.get(1) == "name"), || {
                format!("her settings name {:?}", trusted_projects(w))
            })
        },
    );
    sentence(t, r#"the files of the project are unchanged"#, |w, _| {
        expect(files_of(&w.d.project) == w.library_before, || {
            "a file of the project's library changed".to_owned()
        })
    });
}

fn then_given(t: &mut Vec<Sentence>) {
    then_blocks(t);
    sentence(
        t,
        r#"the agent was given the texts of @Q and @Q, each once"#,
        |w, a| {
            let given = w.given_to(&w.cur.clone())?;
            for name in [a.get(1), a.get(2)] {
                let text = text_of(name);
                let times = given.matches(&text).count();
                expect(times == 1, || {
                    format!("the text of {name} ({text}) was given {times} times: {given}")
                })?;
            }
            Ok(())
        },
    );
    sentence(
        t,
        r#"(?:the|its) agent was given @Q as (?:she|Alice) left it"#,
        |w, a| {
            let given = w.given_to(&w.cur.clone())?;
            let (new, old) = (edited_text_of(a.get(1)), text_of(a.get(1)));
            expect(given.contains(&new), || {
                format!("{} was not given as Alice left it: {given}", a.get(1))
            })?;
            // The old text is no part of the new one: the text is a prefix of the edited one, so it is counted once.
            expect(
                given.matches(&old).count() == given.matches(&new).count(),
                || {
                    format!(
                        "{} was given as it was before the edit too: {given}",
                        a.get(1)
                    )
                },
            )
        },
    );
    sentence(t, r#"the child works in a worktree of its own"#, |w, _| {
        let folder = child_folder(w, CHILD)?;
        expect(
            folder != w.d.project && folder.starts_with(&w.d.data),
            || {
                format!(
                    "the child works in {}, not in a worktree of its own under {}",
                    folder.display(),
                    w.d.data.display()
                )
            },
        )
    });
    sentence(
        t,
        r#"the agent of that child was given @Q as it is in the folder of @Q"#,
        |w, a| {
            let given = w.given_to(CHILD)?;
            let text = text_of(a.get(1));
            expect(
                given.contains(&text) && !given.contains("CHANGED BY THE CHILD"),
                || format!("the child was given {given}"),
            )
        },
    );
}

fn then_blocks(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the agent was given the text of @Q in a block named @Q"#,
        |w, a| {
            let given = w.given_to(&w.cur.clone())?;
            let text = text_of(a.get(1));
            let found = blocks(&given);
            expect(
                found
                    .iter()
                    .any(|(name, body)| body.contains(&text) && item_of(name) == a.get(2)),
                || format!("no block named {} holds {text}: {found:?}", a.get(2)),
            )
        },
    );
    sentence(
        t,
        r#"it was given the two texts @Q in blocks of their own, whose names also say @Q and @Q"#,
        |w, a| {
            let given = w.given_to(&w.cur.clone())?;
            let found = blocks(&given);
            let of = |bundle: &str| {
                found
                    .iter()
                    .find(|(_, body)| {
                        body.contains(&format!(
                            "{}-IN-{}",
                            text_of(a.get(1)),
                            bundle.to_uppercase()
                        ))
                    })
                    .map(|(name, _)| name.clone())
            };
            let (first, second) = (of(a.get(2)), of(a.get(3)));
            expect(
                matches!((&first, &second), (Some(f), Some(s)) if f != s && f.contains(a.get(2)) && s.contains(a.get(3))),
                || {
                    format!(
                        "the two texts of {} were in blocks {first:?} and {second:?}: {found:?}",
                        a.get(1)
                    )
                },
            )
        },
    );
    sentence(
        t,
        r#"the whole text of @Q stands in the block named @Q, with that mark escaped"#,
        |w, a| {
            let given = w.given_to(&w.cur.clone())?;
            let found = blocks(&given);
            let want = "BEFORE &lt;/fragment> AFTER".to_string();
            expect(
                found
                    .iter()
                    .any(|(name, body)| item_of(name) == a.get(2) && *body == want),
                || format!("no block named {} holds {want:?}: {found:?}", a.get(2)),
            )
        },
    );
    sentence(
        t,
        r#"the block named @Q holds the text of @Q and nothing else"#,
        |w, a| {
            let given = w.given_to(&w.cur.clone())?;
            let found = blocks(&given);
            let want = text_of(a.get(2));
            expect(
                found
                    .iter()
                    .any(|(name, body)| item_of(name) == a.get(1) && *body == want),
                || {
                    format!(
                        "no block named {} holds exactly {want:?}: {found:?}",
                        a.get(1)
                    )
                },
            )
        },
    );
}
