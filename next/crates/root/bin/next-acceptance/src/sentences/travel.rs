//! The sentences of LIB-TRAVEL-001 and of the import of LIB-REMOVE-001: a bundle with an item of each kind is exported and imported in
//! another project, or moved there, and what arrives is compared with what was sent, file by file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{sentence, Sentence};
use crate::reasons::{expect, wrong, Check};
use crate::world::World;

fn bundle_dir(project: &Path, name: &str) -> PathBuf {
    project.join(".ctxloom/content/bundles/v2").join(name)
}

fn put(path: &Path, text: &str) -> Check {
    std::fs::create_dir_all(path.parent().expect("a file has a folder"))
        .and_then(|()| std::fs::write(path, text))
        .map_err(|e| wrong(e.to_string()))
}

/// Every file below `dir`, by path below it.
fn files_below(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, below: &str, into: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = format!("{below}{}", entry.file_name().to_string_lossy());
            match entry.path().is_dir() {
                true => walk(&entry.path(), &format!("{name}/"), into),
                false => {
                    into.insert(name, std::fs::read(entry.path()).unwrap_or_default());
                }
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(dir, "", &mut found);
    found
}

/// The other project, with a library of its own and nothing in it.
fn elsewhere(w: &World) -> Result<PathBuf, crate::reasons::Failure> {
    let other = w.d.test.join("elsewhere");
    put(
        &other.join(".ctxloom/config.yaml"),
        "schema_version: 10\nagents: {}\n",
    )?;
    Ok(other)
}

/// A command of the person's, run in `folder`.
fn cmd_in(w: &mut World, folder: &Path, line: &str) -> Check {
    w.d.works_in = Some(folder.to_path_buf());
    let ran = w.cmd(line);
    w.d.works_in = None;
    ran
}

fn out_dir(w: &World) -> PathBuf {
    w.d.test.join("sent")
}

fn exported(w: &mut World, name: &str) -> Check {
    let out = out_dir(w);
    w.cmd(&format!(
        "ctxloom bundle export {name} --to {}",
        out.display()
    ))?;
    let ran = w.last()?;
    expect(ran.code == Some(0), || {
        format!("the export failed: {}{}", ran.stdout, ran.stderr)
    })
}

pub(super) fn add(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a bundle @Q with an item of each kind, one of them a skill with a script that can be run"#,
        |w, a| {
            let bundle = a.get(1).to_owned();
            w.d.library = Default::default();
            w.d.library
                .fragment(&bundle, "plum", &super::library::text_of("plum"));
            w.d.library
                .commands
                .push((bundle.clone(), "brief".to_owned()));
            w.d.library.skills.push((bundle.clone(), "tidy".to_owned()));
            w.d.library
                .servers
                .push((bundle.clone(), "search".to_owned()));
            w.d.library.role("developer", &[&bundle]);
            w.write_library("developer")?;
            w.d.ensure_project();
            let dir = bundle_dir(&w.d.project, &bundle);
            // A hook, and the script of the skill, which the skill's metadata says can be run.
            put(
                &dir.join("hooks/pre_shell/check.yaml"),
                "command: touch\nargs: [never-run]\n",
            )?;
            put(&dir.join("skills/tidy/run.sh"), "#!/bin/sh\necho tidied\n")?;
            put(
                &dir.join("skills/tidy/.meta.yaml"),
                "executable:\n  - run.sh\n",
            )?;
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                dir.join("skills/tidy/run.sh"),
                std::fs::Permissions::from_mode(0o755),
            )
            .map_err(|e| wrong(e.to_string()))?;
            w.travelled = Some((files_below(&dir), PathBuf::new()));
            Ok(())
        },
    );
    sentence(
        t,
        r#"Alice exports @Q to a directory, and imports it elsewhere"#,
        |w, a| {
            let name = a.get(1).to_owned();
            let other = elsewhere(w)?;
            exported(w, &name)?;
            let archive = out_dir(w).join(format!("{name}.zip"));
            // The bundle brings a hook, a server and a skill: it runs something, so she says yes to what is shown.
            cmd_in(
                w,
                &other,
                &format!("ctxloom bundle import {} --yes", archive.display()),
            )?;
            let ran = w.last()?;
            expect(ran.code == Some(0), || {
                format!("the import failed: {}{}", ran.stdout, ran.stderr)
            })?;
            if let Some((_, to)) = w.travelled.as_mut() {
                *to = other;
            }
            Ok(())
        },
    );
    sentence(t, r#"Alice moves @Q to another project"#, |w, a| {
        let name = a.get(1).to_owned();
        let other = elsewhere(w)?;
        w.cmd(&format!(
            "ctxloom bundle move {name} --to {} --yes",
            other.display()
        ))?;
        let ran = w.last()?;
        expect(ran.code == Some(0), || {
            format!("the move failed: {}{}", ran.stdout, ran.stderr)
        })?;
        if let Some((_, to)) = w.travelled.as_mut() {
            *to = other;
        }
        Ok(())
    });
    arrives(t);
    overwriting(t);
}

/// What arrives, and what is left in the old place.
fn arrives(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"every file of @Q is there, byte for byte, and the script can be run"#,
        |w, a| {
            let (before, to) = w
                .travelled
                .clone()
                .ok_or_else(|| wrong("no bundle was sent"))?;
            let dir = bundle_dir(&to, a.get(1));
            let after = files_below(&dir);
            expect(after == before, || {
                format!(
                    "what arrived is not what was sent: sent {:?}, arrived {:?}",
                    before.keys().collect::<Vec<_>>(),
                    after.keys().collect::<Vec<_>>()
                )
            })?;
            let ran = std::process::Command::new(dir.join("skills/tidy/run.sh"))
                .output()
                .map_err(|e| wrong(format!("the script cannot be run: {e}")))?;
            expect(
                String::from_utf8_lossy(&ran.stdout).contains("tidied"),
                || "the script ran and said nothing of what it does".to_owned(),
            )
        },
    );
    sentence(t, r#"@Q is still in its old place"#, |w, a| {
        let dir = bundle_dir(&w.d.project, a.get(1));
        let before = w.travelled.as_ref().map(|(b, _)| b.clone());
        expect(before.is_none_or(|b| files_below(&dir) == b), || {
            format!("{} is not whole in its old place", a.get(1))
        })
    });
    sentence(t, r#"@Q is no longer in its old place"#, |w, a| {
        let dir = bundle_dir(&w.d.project, a.get(1));
        expect(!dir.exists(), || {
            format!("{} is still in its old place", a.get(1))
        })
    });
}

/// An import over a bundle that is there.
fn overwriting(t: &mut Vec<Sentence>) {
    sentence(
        t,
        r#"a bundle @Q that Alice has edited, and an older copy of it that was exported"#,
        |w, a| {
            let name = a.get(1).to_owned();
            w.d.library = Default::default();
            w.d.library
                .fragment(&name, "plum", &super::library::text_of("plum"));
            w.d.library.role("developer", &[&name]);
            w.write_library("developer")?;
            exported(w, &name)?;
            super::library::edit(w, "plum")
        },
    );
    sentence(t, r#"Alice imports that copy"#, |w, _| {
        let archive = out_dir(w).join("house.zip");
        w.cmd(&format!("ctxloom bundle import {}", archive.display()))
    });
    sentence(
        t,
        r#"it is refused, naming @Q and how to overwrite it"#,
        |w, a| {
            let ran = w.last()?;
            let said = format!("{}{}", ran.stdout, ran.stderr);
            expect(
                ran.code != Some(0) && said.contains(a.get(1)) && said.contains("--force"),
                || {
                    format!(
                        "it was not refused naming the bundle and the way: {:?} {said}",
                        ran.code
                    )
                },
            )
        },
    );
    sentence(t, r#"@Q is as she edited it"#, |w, a| {
        let file = bundle_dir(&w.d.project, a.get(1)).join("fragments/plum.md");
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        expect(
            text.contains(&super::library::edited_text_of("plum")),
            || format!("{} is not as she edited it: {text}", a.get(1)),
        )
    });
}
