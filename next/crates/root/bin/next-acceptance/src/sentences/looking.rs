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
