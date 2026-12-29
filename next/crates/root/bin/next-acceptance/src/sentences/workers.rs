//! Where a child works and what it may do there: its worktree, what is left out of it, what happens to it when the child is
//! closed, and the refusal of an agent whose prompts are off. What a person or an agent sees is git's own answer about the
//! folders and branches, and the words an orchestrator's agent is told.

use serde_json::{json, Value};

use super::{sentence, Sentence};
use crate::driver::layout::PROMPTS_OFF_ON_HOST;
use crate::reasons::{expect, wrong};
use crate::world::World;

const CHILDREN: [&str; 2] = ["brisk-copper-moth", "quiet-silver-fern"];

pub fn add(t: &mut Vec<Sentence>) {
    launches(t);
    child_told(t);
    folders(t);
    closing(t);
    ignored_files(t);
    closing_families(t);
    given_up(t);
    prompts(t);
}

/// What the agent of `worker` was told by a tool or by a message, in its own words.
fn told_to(w: &World, worker: &str) -> String {
    told_in(&w.agent(worker).events())
}

/// What the agent was told, by a tool's answer or a message: all of it, in order.
fn told_in(ev: &[Value]) -> String {
    ev.iter()
        .filter(|e| e["ev"] == "mcp-answered" || e["ev"] == "received")
        .filter_map(|e| {
            e["text"]
                .as_str()
                .or_else(|| e["error"].as_str())
                .map(String::from)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn launches(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"its agent launches two children, and each writes a file @Q of its own"#,
        |w, a| {
            let orchestrator = w.cur.clone();
            for child in CHILDREN {
                w.launch_child(child, Some(&orchestrator), "developer", "write notes")?;
                w.agent(child)
                    .order(
                        &json!({"op":"file","name":a.get(1),"text":format!("notes of {child}\n")}),
                    )
                    .map_err(|e| wrong(e.to_string()))?;
                w.wait_event(child, "file-written", 1)?;
            }
            w.cur = orchestrator;
            Ok(())
        },
    );
    sentence(t, r#"its agent launches a child"#, |w, _| {
        let orchestrator = w.cur.clone();
        w.launch_child(
            "brisk-copper-moth",
            Some(&orchestrator),
            "developer",
            "stand by",
        )?;
        w.cur = orchestrator;
        Ok(())
    });
    sentence(
        t,
        r#"its agent launches a child in a role that (says "same folder"|says nothing of this)"#,
        |w, a| {
            let orchestrator = w.cur.clone();
            // A role that says "same folder" is not built until today's ctxloom is gone: `agents:` has no key for it, and the JSON role files
            // that had one are removed. The scenario is @pending for that.
            if a.get(1).contains("same folder") {
                return Err(crate::reasons::Failure::new(
                    crate::reasons::Why::OutOfSlice,
                    "a role that says \"same folder\" is not built until today's ctxloom is gone"
                        .to_owned(),
                ));
            }
            w.launch_child(
                "brisk-copper-moth",
                Some(&orchestrator),
                "developer",
                "stand by",
            )?;
            w.cur = orchestrator;
            Ok(())
        },
    );
}

/// The words a child is told: the Workers design, "What a child is told".
fn child_told(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the guidance of @Q is the approved text for a child of @Q (with a worktree of its own|that shares its folder)"#,
        |w, a| {
            let (child, orchestrator) = (a.get(1), a.get(2));
            let own = a.get(3).starts_with("with");
            let runs = w.runs_of(child);
            let guidance = runs
                .first()
                .ok_or_else(|| wrong(format!("the agent of {child} was never started")))?
                .guidance
                .join("\n")
                // The folder is recorded with a closing slash and the agent's own working folder has none: the same place.
                .replacen("/, ", ", ", 1);
            let folder = w
                .folder_of(child)
                .ok_or_else(|| wrong(format!("the agent of {child} did not say where it works")))?;
            let first = format!(
                "You are {child}, a child of {orchestrator}. Only message_send reaches {orchestrator}: send it your results, questions and blockers. Your plain answers reach nobody."
            );
            let second = if own {
                let branch = w.d.git(&folder, &["rev-parse", "--abbrev-ref", "HEAD"])?;
                format!(
                    "You work in {}, your own git worktree, on branch {branch}.",
                    folder.display()
                )
            } else {
                format!(
                    "You work in {}, which you share with {orchestrator}.",
                    folder.display()
                )
            };
            expect(guidance.starts_with(&format!("{first}\n{second}")), || {
                format!("it was given:\n{guidance}\nand not:\n{first}\n{second}")
            })
        },
    );
}

fn git_head(w: &World, dir: &std::path::Path) -> Result<(String, String), crate::reasons::Failure> {
    Ok((
        w.d.git(dir, &["rev-parse", "HEAD"])?,
        w.d.git(dir, &["rev-parse", "--abbrev-ref", "HEAD"])?,
    ))
}

fn folders(t: &mut Vec<Sentence>) {
    told(t);
    sentence(
        t,
        r#"the two files are in two folders, on two new branches that start at the commit @Q is on"#,
        |w, a| {
            let orchestrator = w.folder_of(a.get(1)).ok_or_else(|| {
                wrong(format!(
                    "the agent of {} did not say where it works",
                    a.get(1)
                ))
            })?;
            let (commit, own_branch) = git_head(w, &orchestrator)?;
            let mut seen: Vec<(std::path::PathBuf, String)> = Vec::new();
            for child in CHILDREN {
                let folder = w.folder_of(child).ok_or_else(|| {
                    wrong(format!("the agent of {child} did not say where it works"))
                })?;
                expect(folder != orchestrator, || {
                    format!("{child} works in the folder of its orchestrator")
                })?;
                expect(folder.join("notes.md").exists(), || {
                    format!("the file of {child} is not in {}", folder.display())
                })?;
                let (head, branch) = git_head(w, &folder)?;
                expect(head == commit, || {
                    format!("the branch of {child} starts at {head}, not at {commit}")
                })?;
                expect(branch != own_branch && branch != "HEAD", || {
                    format!("{child} is on {branch:?}, which is no new branch")
                })?;
                seen.push((folder, branch));
            }
            expect(seen[0].0 != seen[1].0 && seen[0].1 != seen[1].1, || {
                format!("the two children share a folder or a branch: {seen:?}")
            })
        },
    );
    sentence(t, r#"the folder of @Q has no @Q"#, |w, a| {
        let folder = w.folder_of(a.get(1)).ok_or_else(|| {
            wrong(format!(
                "the agent of {} did not say where it works",
                a.get(1)
            ))
        })?;
        expect(!folder.join(a.get(2)).exists(), || {
            format!("{} has a file {}", folder.display(), a.get(2))
        })
    });
}

fn told(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the child's folder does not have that change"#,
        |w, _| {
            let folder = w
                .folder_of("brisk-copper-moth")
                .ok_or_else(|| wrong("the child's agent did not say where it works"))?;
            let own = w.d.project.clone();
            expect(folder != own, || {
                "the child works in its orchestrator's folder".into()
            })?;
            let readme = std::fs::read_to_string(folder.join("README.md")).unwrap_or_default();
            expect(!readme.contains("not committed"), || {
                "the child's folder has the change".into()
            })
        },
    );
    sentence(
        t,
        r#"the agent of @Q is told that changes were left out, and which files"#,
        |w, a| {
            let told = told_to(w, a.get(1)).to_lowercase();
            expect(
                told.contains("readme.md")
                    && ["left out", "not committed", "uncommitted"]
                        .iter()
                        .any(|w| told.contains(w)),
                || format!("it was told: {told}"),
            )
        },
    );
    sentence(t, r#"the child works in the folder of @Q"#, |w, a| {
        let child = w
            .folder_of("brisk-copper-moth")
            .ok_or_else(|| wrong("the child's agent did not say where it works"))?;
        let own = w.folder_of(a.get(1)).ok_or_else(|| {
            wrong(format!(
                "the agent of {} did not say where it works",
                a.get(1)
            ))
        })?;
        expect(child == own, || {
            format!(
                "the child works in {}, not in {}",
                child.display(),
                own.display()
            )
        })
    });
    sentence(t, r#"the agent of @Q is told so, and why"#, |w, a| {
        // The reason is the role's, where the project has version control, and the project's where it has none.
        let reason = if w.d.project.join(".git").exists() {
            "same folder"
        } else {
            "version control"
        };
        // The notice is a message to the orchestrator, which its agent takes when it next takes a prompt: no moment is promised, and
        // the answer to the launch (`{"launched":NAME}`) carries no reason. It is waited for.
        let said = |ev: &[Value]| told_in(ev).to_lowercase().contains(reason);
        let worker = a.get(1).to_string();
        let heard = w.wait_agent(&worker, "be told why the child works in its folder", said);
        let told = told_in(&heard.unwrap_or_else(|_| w.agent(&worker).events())).to_lowercase();
        expect(said(&w.agent(&worker).events()), || {
            format!("it was not told why ({reason:?}): {told}")
        })
    });
}

fn closing(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"its folder is gone, and its branch has the commits"#,
        |w, _| {
            let (folder, branch) = w
                .folders
                .get("brisk-copper-moth")
                .cloned()
                .ok_or_else(|| wrong("the child's folder was not noted"))?;
            expect(!folder.exists(), || {
                format!("{} is still there", folder.display())
            })?;
            let project = w.d.project.clone();
            let log = w.d.git(&project, &["log", "--format=%s", &branch])?;
            expect(log.contains("work of the child"), || {
                format!("the branch {branch} has the commits: {log}")
            })
        },
    );
    sentence(
        t,
        r#"the command succeeds, and says where the folder is and that it holds unsaved work"#,
        |w, _| {
            let (folder, _) = w
                .folders
                .get("brisk-copper-moth")
                .cloned()
                .ok_or_else(|| wrong("the child's folder was not noted"))?;
            let ran = w.said()?.clone();
            expect(ran.succeeded(), || {
                format!("`{}` ended with {:?}: {}", ran.line, ran.code, ran.said())
            })?;
            let said = ran.said().to_lowercase();
            expect(
                said.contains(&folder.display().to_string().to_lowercase()),
                || {
                    format!(
                        "it does not say where the folder is ({}): {said}",
                        folder.display()
                    )
                },
            )?;
            expect(
                ["unsaved", "not committed", "uncommitted"]
                    .iter()
                    .any(|w| said.contains(w)),
                || format!("it does not say that the folder holds unsaved work: {said}"),
            )
        },
    );
    sentence(t, r#"the folder and the change are still there"#, |w, _| {
        let (folder, _) = w
            .folders
            .get("brisk-copper-moth")
            .cloned()
            .ok_or_else(|| wrong("the child's folder was not noted"))?;
        let readme = std::fs::read_to_string(folder.join("README.md")).unwrap_or_default();
        expect(readme.contains("not committed"), || {
            format!("the change in {} is gone", folder.display())
        })
    });
}

fn launch_answer(w: &World) -> Result<(bool, String), crate::reasons::Failure> {
    let answer: &Value = w
        .last_launch
        .as_ref()
        .ok_or_else(|| wrong("no child was launched"))?;
    let text = answer["text"]
        .as_str()
        .or_else(|| answer["error"].as_str())
        .unwrap_or_default()
        .to_string();
    Ok((
        answer["is_error"] == true || answer.get("error").is_some(),
        text,
    ))
}

fn prompts(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"it is refused, naming the role, the reason and the setting"#,
        |w, _| {
            let (refused, text) = launch_answer(w)?;
            expect(refused, || format!("the launch was not refused: {text}"))?;
            let text = text.to_lowercase();
            expect(text.contains("developer"), || {
                format!("the refusal does not name the role: {text}")
            })?;
            expect(
                text.contains("prompt") || text.contains("permission"),
                || format!("the refusal does not give the reason (the prompts are off): {text}"),
            )?;
            expect(text.contains(PROMPTS_OFF_ON_HOST), || {
                format!("the refusal does not name the setting {PROMPTS_OFF_ON_HOST}: {text}")
            })
        },
    );
    sentence(
        t,
        r#"the child runs, and its orchestrator is told that its prompts are off"#,
        |w, _| {
            let (refused, text) = launch_answer(w)?;
            expect(!refused, || format!("the launch was refused: {text}"))?;
            // The file that the program was given says what the role says: its prompts are off there, so the notice is true of it.
            let child = w
                .workers
                .iter()
                .find(|(_, s)| s.orchestrator.is_some() && s.role == "developer")
                .map(|(name, _)| name.clone())
                .ok_or_else(|| wrong("the child of the role was not noted"))?;
            let start = w.agent(&child).events_of("start").last().cloned();
            let mode = start
                .as_ref()
                .map(|e| e["home_settings"]["permissions"]["defaultMode"].clone())
                .unwrap_or_default();
            expect(mode == "bypassPermissions", || {
                format!("the child was not given its prompts off: its settings say {mode}")
            })?;
            let orchestrator = w.cur.clone();
            // The notice is a message to the orchestrator, which its agent takes when it next takes a prompt: no moment is promised, and
            // the child's readiness (what the launch waited for) does not order the two. It is waited for.
            let said = |ev: &[Value]| {
                let told = told_in(ev).to_lowercase();
                told.contains("prompt") && told.contains("off")
            };
            let heard = w.wait_agent(&orchestrator, "be told that the prompts are off", said);
            let told = told_in(&heard.unwrap_or_else(|_| w.agent(&orchestrator).events()));
            expect(said(&w.agent(&orchestrator).events()), || {
                format!("the orchestrator was not told that the prompts are off: {told}")
            })
        },
    );
}

/// Closing a worker with the workers under it.
fn ignored_files(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the command succeeds, and says where the folder is and that it holds small ignored files, naming @Q"#,
        |w, a| {
            let (folder, _) = w
                .folders
                .get("brisk-copper-moth")
                .cloned()
                .ok_or_else(|| wrong("the child's folder was not noted"))?;
            let ran = w.said()?.clone();
            expect(ran.succeeded(), || {
                format!("`{}` ended with {:?}: {}", ran.line, ran.code, ran.said())
            })?;
            let said = ran.said().to_lowercase();
            expect(
                said.contains(&folder.display().to_string().to_lowercase()),
                || {
                    format!(
                        "it does not say where the folder is ({}): {said}",
                        folder.display()
                    )
                },
            )?;
            expect(said.contains("ignore"), || {
                format!("it does not say that ignored files keep it: {said}")
            })?;
            expect(said.contains(&a.get(1).to_lowercase()), || {
                format!("it does not name {}: {said}", a.get(1))
            })
        },
    );
    sentence(
        t,
        r#"the folder and the ignored file @Q are still there"#,
        |w, a| {
            let (folder, _) = w
                .folders
                .get("brisk-copper-moth")
                .cloned()
                .ok_or_else(|| wrong("the child's folder was not noted"))?;
            expect(folder.join(a.get(1)).exists(), || {
                format!("{} is gone", folder.join(a.get(1)).display())
            })
        },
    );
}

fn closing_families(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"the command is refused, naming @Q and the option @Q"#,
        |w, a| {
            let ran = w.said()?.clone();
            expect(!ran.succeeded(), || {
                format!("`{}` was not refused: {}", ran.line, ran.said())
            })?;
            let said = ran.said();
            for part in [a.get(1), a.get(2)] {
                expect(said.contains(part), || {
                    format!("the refusal does not name {part}: {said}")
                })?;
            }
            Ok(())
        },
    );
    sentence(
        t,
        r#"the command succeeds, and names @Q as closed before @Q"#,
        |w, a| {
            let ran = w.said()?.clone();
            expect(ran.succeeded(), || {
                format!("`{}` ended with {:?}: {}", ran.line, ran.code, ran.said())
            })?;
            let said = ran.said();
            let at = |worker: &str| said.find(&format!("closed {worker}"));
            match (at(a.get(1)), at(a.get(2))) {
                (Some(first), Some(second)) => expect(first < second, || {
                    format!("{} is not named before {}: {said}", a.get(1), a.get(2))
                }),
                _ => Err(wrong(format!(
                    "the answer does not name both as closed: {said}"
                ))),
            }
        },
    );
    sentence(
        t,
        r#"the agent of @Q closes @Q and its children with ctxloom's tool"#,
        |w, a| {
            w.agent(a.get(1))
                .order(&json!({"op":"mcp","server":"","tool":"child_close","args":{"child":a.get(2),"with_children":true},"label":"close"}))
                .map_err(|e| wrong(e.to_string()))?;
            w.wait_agent(a.get(1), "have the answer to child_close", |ev| {
                ev.iter()
                    .any(|e| e["ev"] == "mcp-answered" && e["label"] == "close")
            })
            .map(|_| ())
        },
    );
}

/// What the orchestrator of a child that was given up is told.
fn given_up(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"@Q is told once that @Q was given up, because it kept crashing"#,
        |w, a| {
            let (told, child) = (a.get(1), a.get(2).to_owned());
            let said = child.clone();
            // The worker gives up by its own alarm and tells the orchestrator after: it is waited for.
            w.wait_agent(told, "be told that the child was given up", move |events| {
                events.iter().any(|e| {
                    e["ev"] == "received"
                        && e["text"]
                            .as_str()
                            .is_some_and(|t| t.contains(&said) && t.contains("given up"))
                })
            })?;
            let messages: Vec<_> = w
                .runs_of(told)
                .into_iter()
                .flat_map(|r| r.messages)
                .filter(|m| m.body.contains(&child) && m.body.contains("given up"))
                .collect();
            expect(messages.len() == 1, || {
                format!(
                    "{told} was told {} times that {child} was given up",
                    messages.len()
                )
            })?;
            expect(messages[0].body.contains("crashing"), || {
                format!("the message does not say why: {:?}", messages[0].body)
            })
        },
    );
}
