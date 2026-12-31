//! The sentences of the rules that are about changing the library by command: one that holds a file while an editor is open (LIB-FILES-003),
//! one that says first what a removal takes (LIB-REMOVE-001), and the names that are kept (LIB-NAME-001).

use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};

use super::library::{files_of, text_of};
use super::{sentence, Sentence};
use crate::driver::{deadline, Ran};
use crate::reasons::{expect, wrong, Check, Failure};
use crate::world::World;

/// A command of Alice's whose editor waits on a pipe until she lets it go, and writes `HERS` then.
pub struct HeldEdit {
    child: Child,
    go: std::fs::File,
    line: String,
}

/// The writing end of `pipe`, once the editor has opened it to read: the command has read the file then, and waits for her. A program
/// that ends without having opened an editor, or opens none in time, is said to: it does not hold the run.
fn editor_opened(child: &mut Child, pipe: &Path) -> Result<std::fs::File, Failure> {
    let until = std::time::Instant::now() + deadline();
    loop {
        // Without a reader an opening that does not block is refused (ENXIO).
        let refused = match std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(pipe)
        {
            Ok(go) => return Ok(go),
            Err(e) => e,
        };
        let ended = child.try_wait().map_err(|e| wrong(e.to_string()))?;
        let late = std::time::Instant::now() >= until;
        if refused.raw_os_error() == Some(libc::ENXIO) && ended.is_none() && !late {
            std::thread::sleep(std::time::Duration::from_millis(20));
            continue;
        }
        let _ = child.kill();
        let _ = child.wait();
        return Err(wrong(match ended {
            Some(status) => format!("the command ended without opening her editor: {status}"),
            None => format!("her editor was not opened: {refused}"),
        }));
    }
}

fn fragment_file(w: &World, bundle: &str, name: &str) -> PathBuf {
    w.d.project.join(format!(
        ".ctxloom/content/bundles/v2/{bundle}/fragments/{name}.md"
    ))
}

fn bundle_dir(w: &World, name: &str) -> PathBuf {
    w.d.project
        .join(format!(".ctxloom/content/bundles/v2/{name}"))
}

/// A project whose role `developer` is given the bundle `house`, which has `items`.
fn house(w: &mut World, items: &[&str]) -> Check {
    w.d.library = Default::default();
    for item in items {
        w.d.library.fragment("house", item, &text_of(item));
    }
    w.d.library.role("developer", &["house"]);
    w.write_library("developer")
}

/// The files of the project's library, as they are, to see that a command changed none.
fn remember(w: &mut World) {
    w.library_before = files_of(&w.d.project);
}

pub fn add(t: &mut Vec<Sentence>) {
    recording(t);
    committing(t);
    editing(t);
    removing(t);
    names(t);
}

#[allow(
    clippy::too_many_lines,
    reason = "one sentence after another, each of a few lines"
)]
fn editing(t: &mut Vec<Sentence>) {
    sentence(t, r#"a fragment @Q"#, |w, a| house(w, &[a.get(1)]));
    sentence(t, r#"a bundle @Q"#, |w, a| {
        let name = a.get(1).to_owned();
        w.d.library = Default::default();
        w.d.library.fragment(&name, "plum", &text_of("plum"));
        w.d.library.role("developer", &[&name]);
        w.write_library("developer")
    });
    sentence(
        t,
        r#"Alice opens @Q with ctxloom's edit command"#,
        |w, a| {
            let name = a.get(1).to_owned();
            let pipe = w.d.test.join("editor-go");
            let script = w.d.test.join("editor.sh");
            let _ = std::fs::remove_file(&pipe);
            let made = std::process::Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .map_err(|e| wrong(e.to_string()))?;
            expect(made.success(), || {
                "the pipe of the editor was not made".to_owned()
            })?;
            std::fs::write(
                &script,
                format!(
                    "#!/bin/sh\nread go < '{}'\nprintf 'HERS\\n' > \"$1\"\n",
                    pipe.display()
                ),
            )
            .map_err(|e| wrong(e.to_string()))?;
            std::os::unix::fs::PermissionsExt::set_mode(
                &mut std::fs::metadata(&script)
                    .map_err(|e| wrong(e.to_string()))?
                    .permissions(),
                0o755,
            );
            std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .map_err(|e| wrong(e.to_string()))?;
            w.d.ensure_project();
            w.d.write_files();
            let program = w.d.program_path()?.to_owned();
            let reference = format!("house#fragments/{name}");
            let mut child = std::process::Command::new(program)
                .args(["fragment", "edit", &reference])
                .env_clear()
                .envs(w.d.env())
                .env("EDITOR", &script)
                .current_dir(&w.d.project)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| wrong(format!("cannot start the program: {e}")))?;
            let go = editor_opened(&mut child, &pipe)?;
            w.held_edit = Some(HeldEdit {
                child,
                go,
                line: format!("ctxloom fragment edit {reference}"),
            });
            Ok(())
        },
    );
    sentence(
        t,
        r#"somebody else changes the file of @Q while her editor is open"#,
        |w, a| {
            std::fs::write(fragment_file(w, "house", a.get(1)), "THEIRS\n")
                .map_err(|e| wrong(e.to_string()))
        },
    );
    sentence(t, r#"she saves and closes her editor"#, |w, _| {
        let mut held = w
            .held_edit
            .take()
            .ok_or_else(|| wrong("no editor of hers is open"))?;
        held.go
            .write_all(b"go\n")
            .map_err(|e| wrong(e.to_string()))?;
        drop(held.go);
        let out = held
            .child
            .wait_with_output()
            .map_err(|e| wrong(e.to_string()))?;
        w.last = Some(Ran {
            line: held.line,
            code: out.status.code(),
            signal: None,
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        });
        Ok(())
    });
    sentence(
        t,
        r#"the command is refused, saying that @Q has changed since"#,
        |w, a| {
            let ran = w.last()?;
            let said = ran.stderr.clone();
            expect(
                ran.code != Some(0)
                    && said.contains("has changed since it was read")
                    && said.contains(&format!("fragments/{}.md", a.get(1))),
                || {
                    format!(
                        "the command was not refused for a changed file: {:?} {said}",
                        ran.code
                    )
                },
            )
        },
    );
    sentence(
        t,
        r#"the file has the other change, and not hers"#,
        |w, _| {
            let text =
                std::fs::read_to_string(fragment_file(w, "house", "rules")).unwrap_or_default();
            expect(text == "THEIRS\n", || format!("the file holds {text:?}"))
        },
    );
    sentence(
        t,
        r#"Alice edits the bundle @Q by command, giving the description that it has"#,
        |w, a| {
            // The description the bundle has now: the fixture's envelope has none, so it is given as the empty one it has.
            remember(w);
            w.cmd(&format!(
                "ctxloom bundle edit {} --description ''",
                a.get(1)
            ))
        },
    );
    sentence(
        t,
        r#"the command succeeds, and says that nothing was changed"#,
        |w, _| {
            let ran = w.last()?;
            expect(
                ran.code == Some(0) && ran.stdout.contains("nothing was changed"),
                || format!("{:?} {} {}", ran.code, ran.stdout, ran.stderr),
            )
        },
    );
    sentence(t, r#"no file has changed"#, |w, _| {
        expect(files_of(&w.d.project) == w.library_before, || {
            "a file of the project's library changed".to_owned()
        })
    });
}

fn removing(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a bundle @Q with two items, and a profile @Q that names it"#,
        |w, a| {
            w.d.library = Default::default();
            for item in ["plum", "pear"] {
                w.d.library.fragment(a.get(1), item, &text_of(item));
            }
            w.d.library.role(a.get(2), &[a.get(1)]);
            w.write_library(a.get(2))
        },
    );
    sentence(t, r#"Alice removes @Q by command"#, |w, a| {
        w.cmd(&format!("ctxloom bundle remove {}", a.get(1)))
    });
    sentence(
        t,
        r#"the output names both items and the profile @Q, and how to go ahead"#,
        |w, a| {
            let ran = w.last()?;
            let shown = format!("{}{}", ran.stdout, ran.stderr);
            expect(
                ran.code != Some(0)
                    && shown.contains("plum.md")
                    && shown.contains("pear.md")
                    && shown.contains(&format!("used by profile {}", a.get(1)))
                    && shown.contains("--yes"),
                || format!("it does not name both items, the profile and the way: {shown}"),
            )
        },
    );
    sentence(t, r#"@Q is still there"#, |w, a| {
        expect(bundle_dir(w, a.get(1)).join("bundle.yaml").exists(), || {
            format!("{} is gone", a.get(1))
        })
    });
    sentence(t, r#"Alice does as the output says"#, |w, _| {
        let shown = w.last()?.stdout.clone();
        let apply = shown
            .lines()
            .find_map(|line| {
                line.split_once("To go ahead: ")
                    .map(|(_, rest)| rest.trim().to_owned())
            })
            .ok_or_else(|| wrong("the output has no command to go ahead with"))?;
        w.cmd(&apply.replacen("ctxloom-next", "ctxloom", 1))
    });
    sentence(t, r#"@Q is gone"#, |w, a| {
        expect(!bundle_dir(w, a.get(1)).exists(), || {
            format!("{} is still there", a.get(1))
        })
    });
}

fn names(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a trusted project without bundles of its own"#,
        |w, _| {
            w.d.library = Default::default();
            w.d.library.role("developer", &[]);
            w.write_library("developer")?;
            super::library::alice_trusts_her_project(w)
        },
    );
    sentence(t, r#"Alice changes the bundle @Q by command"#, |w, a| {
        w.cmd(&format!(
            "ctxloom bundle edit {} --description changed",
            a.get(1)
        ))
    });
    sentence(
        t,
        r#"it is refused, saying how to make a copy in the project"#,
        |w, _| {
            let ran = w.last()?;
            expect(
                ran.code != Some(0) && ran.stderr.contains("bundle copy ctxloom"),
                || format!("{:?} {}", ran.code, ran.stderr),
            )
        },
    );
    sentence(t, r#"she makes that copy and changes it"#, |w, _| {
        w.cmd("ctxloom bundle copy ctxloom")?;
        expect(w.last()?.code == Some(0), || {
            "the copy was not made".to_owned()
        })?;
        w.cmd("ctxloom bundle edit ctxloom --description 'her own copy'")?;
        expect(w.last()?.code == Some(0), || {
            "the copy was not changed".to_owned()
        })
    });
    sentence(t, r#"@Q shows her copy"#, |w, a| {
        w.cmd(a.get(1))?;
        let shown = w.last()?.stdout.clone();
        expect(
            shown.lines().any(|l| {
                let mut cells = l.split_whitespace();
                cells.next() == Some("ctxloom") && cells.next() == Some("project")
            }),
            || format!("it shows {shown}"),
        )
    });
}

/// The folder of Alice's home library: where her own settings keep it.
fn home_library(w: &World) -> PathBuf {
    w.d.home.join(".ctxloom/library")
}

/// How many commits the repository at `tree` has, none where it has no repository.
fn commits(w: &World, tree: &std::path::Path) -> usize {
    w.d.git(tree, &["rev-list", "--count", "HEAD"])
        .ok()
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0)
}

#[allow(
    clippy::too_many_lines,
    reason = "one sentence after another, each of a few lines"
)]
fn committing(t: &mut Vec<Sentence>) {
    sentence(t, r#"a home library that ctxloom created"#, |w, _| {
        house(w, &["rules"])?;
        // ctxloom makes it with the first change that lands there: none is there before, and what it makes is not written over.
        let _ = std::fs::remove_dir_all(home_library(w));
        w.d.leave_home_library = true;
        w.cmd("ctxloom role create first --engine claude-code --home")?;
        expect(w.last()?.code == Some(0), || {
            format!(
                "the home library was not made: {}",
                w.last().map_or(String::new(), |r| r.stderr.clone())
            )
        })?;
        let tree = home_library(w);
        w.changing = Some((tree.clone(), commits(w, &tree)));
        Ok(())
    });
    sentence(
        t,
        r#"a home library in a repository of Alice's own"#,
        |w, _| {
            house(w, &["rules"])?;
            w.d.leave_home_library = true;
            let tree = home_library(w);
            std::fs::create_dir_all(&tree).map_err(|e| wrong(e.to_string()))?;
            std::fs::write(tree.join("config.yaml"), "schema_version: 11\n")
                .map_err(|e| wrong(e.to_string()))?;
            w.d.git(&tree, &["init", "-q", "--initial-branch=main"])?;
            w.d.git(&tree, &["add", "-A"])?;
            w.d.git(&tree, &["commit", "-q", "-m", "alice's own"])?;
            w.changing = Some((tree.clone(), commits(w, &tree)));
            Ok(())
        },
    );
    sentence(
        t,
        r#"the library of a project under version control"#,
        |w, _| {
            house(w, &["rules"])?;
            // The library as the generation that this program writes, so that a role can be made in it; then it is Alice's, committed.
            std::fs::write(
            w.d.project.join(".ctxloom/config.yaml"),
            "schema_version: 11\nagents:\n  developer:\n    engine:\n      use: claude-code\n    profiles: [developer]\n    runtime:\n      use: host\n",
        )
        .map_err(|e| wrong(e.to_string()))?;
            w.d.git(&w.d.project, &["add", "-A"])?;
            w.d.git(&w.d.project, &["commit", "-q", "-m", "the library"])?;
            let tree = w.d.project.clone();
            w.changing = Some((tree.clone(), commits(w, &tree)));
            Ok(())
        },
    );
    sentence(
        t,
        r#"Alice creates a role with a command that writes there"#,
        |w, _| {
            let (tree, _) = w
                .changing
                .clone()
                .ok_or_else(|| wrong("no library was named"))?;
            let home = if tree == home_library(w) {
                " --home"
            } else {
                ""
            };
            w.cmd(&format!(
                "ctxloom role create alices --engine claude-code{home}"
            ))
        },
    );
    sentence(t, r#"the role is in its files"#, |w, _| {
        let (tree, _) = w
            .changing
            .clone()
            .ok_or_else(|| wrong("no library was named"))?;
        let config = if tree == w.d.project {
            tree.join(".ctxloom/config.yaml")
        } else {
            tree.join("config.yaml")
        };
        let text = std::fs::read_to_string(&config).unwrap_or_default();
        expect(text.contains("alices:"), || {
            format!(
                "{}: {text}",
                w.last().map_or(String::new(), |r| r.stderr.clone())
            )
        })
    });
    sentence(
        t,
        r#"version control there has (one new commit, by ctxloom|no new commit)"#,
        |w, a| {
            let (tree, before) = w
                .changing
                .clone()
                .ok_or_else(|| wrong("no library was named"))?;
            let now = commits(w, &tree);
            let by =
                w.d.git(&tree, &["log", "-1", "--format=%an"])
                    .unwrap_or_default();
            match a.get(1) {
                "no new commit" => expect(now == before, || format!("{before} commits, now {now}")),
                _ => expect(now == before + 1 && by.trim() == "ctxloom", || {
                    format!("{before} commits, now {now}, the last by {by:?}")
                }),
            }
        },
    );
}

/// What the daemon holds of the library's changes: each event of its record, as the bytes of its page, in order. Read from the
/// new core's own store (`sessions.db`), which only the program writes.
fn record_of(w: &World) -> Vec<Vec<u8>> {
    use angzarr_store_sqlite::sqlx::{self, sqlite::SqliteConnectOptions, Row, SqlitePool};
    let file = w.d.data.join("daemon/sessions.db");
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return Vec::new();
    };
    runtime.block_on(async {
        let Ok(pool) =
            SqlitePool::connect_with(SqliteConnectOptions::new().filename(&file).read_only(true)).await
        else {
            return Vec::new();
        };
        sqlx::query("SELECT page FROM events WHERE domain = 'library-changes' ORDER BY recorded_at, sequence")
            .fetch_all(&pool)
            .await
            .map(|rows| rows.iter().map(|r| r.get::<Vec<u8>, _>(0)).collect())
            .unwrap_or_default()
    })
}

fn has(page: &[u8], needle: &[u8]) -> bool {
    page.windows(needle.len()).any(|w| w == needle)
}

/// The changes on record: the events that are a change, not the first sight.
fn changes_of(w: &World) -> Vec<Vec<u8>> {
    record_of(w)
        .into_iter()
        .filter(|page| has(page, b"library.changes.v1.ChangeRecorded"))
        .collect()
}

/// A look at the library by a command that changes nothing: it is the reading that the daemon is told of.
fn read_it(w: &mut World) -> Check {
    w.cmd("ctxloom bundle edit house --description ''")?;
    expect(w.last()?.code == Some(0), || {
        "the library was not read".to_owned()
    })
}

#[allow(
    clippy::too_many_lines,
    reason = "one sentence after another, each of a few lines"
)]
fn recording(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a bundle @Q with the fragment @Q, which ctxloom has read"#,
        |w, a| {
            let (bundle, fragment) = (a.get(1).to_owned(), a.get(2).to_owned());
            w.d.library = Default::default();
            w.d.library
                .fragment(&bundle, &fragment, &text_of(&fragment));
            w.d.library.role("developer", &[&bundle]);
            w.write_library("developer")?;
            w.d.git(&w.d.project, &["add", "-A"])?;
            w.d.git(&w.d.project, &["commit", "-q", "-m", "the library"])?;
            read_it(w)?;
            w.record_before = changes_of(w).len();
            Ok(())
        },
    );
    sentence(
        t,
        r#"(an edit with ctxloom's command|an edit by hand|a change to another branch) puts @Q into @Q"#,
        |w, a| {
            let (kind, text, fragment) = (
                a.get(1).to_owned(),
                a.get(2).to_owned(),
                a.get(3).to_owned(),
            );
            let file = fragment_file(w, "house", &fragment);
            match kind.as_str() {
                "an edit by hand" => {
                    std::fs::write(&file, format!("{text}\n")).map_err(|e| wrong(e.to_string()))
                }
                "a change to another branch" => {
                    w.d.git(&w.d.project, &["checkout", "-q", "-b", "other"])?;
                    std::fs::write(&file, format!("{text}\n")).map_err(|e| wrong(e.to_string()))?;
                    w.d.git(&w.d.project, &["add", "-A"])?;
                    w.d.git(&w.d.project, &["commit", "-q", "-m", "the other branch"])
                        .map(drop)
                }
                _ => {
                    let script = w.d.test.join("editor-plum.sh");
                    std::fs::write(&script, format!("#!/bin/sh\nprintf '{text}\\n' > \"$1\"\n"))
                        .map_err(|e| wrong(e.to_string()))?;
                    std::fs::set_permissions(
                        &script,
                        std::os::unix::fs::PermissionsExt::from_mode(0o755),
                    )
                    .map_err(|e| wrong(e.to_string()))?;
                    w.d.extra_env
                        .push(("EDITOR".to_owned(), script.display().to_string()));
                    w.cmd(&format!("ctxloom fragment edit house#fragments/{fragment}"))
                }
            }
        },
    );
    sentence(t, r#"the library is read twice"#, |w, _| {
        read_it(w)?;
        read_it(w)
    });
    sentence(
        t,
        r#"the record has one new change, of the file of @Q, made by (ctxloom|somebody else)"#,
        |w, a| {
            let (fragment, whom) = (a.get(1).to_owned(), a.get(2).to_owned());
            let changes = changes_of(w);
            let new = &changes[w.record_before.min(changes.len())..];
            let by: &[u8] = if whom == "ctxloom" {
                b"\x12\x07ctxloom"
            } else {
                b"\x12\x05other"
            };
            expect(
                new.len() == 1
                    && has(&new[0], format!("fragments/{fragment}.md").as_bytes())
                    && has(&new[0], by),
                || {
                    format!(
                        "{} new changes on record, expected one by {whom}",
                        new.len()
                    )
                },
            )
        },
    );
    sentence(t, r#"no record holds @Q"#, |w, a| {
        let held = record_of(w)
            .iter()
            .any(|page| has(page, a.get(1).as_bytes()));
        expect(!held, || format!("a record holds {}", a.get(1)))
    });
}
