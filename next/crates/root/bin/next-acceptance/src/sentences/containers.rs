//! The sentences of `isolation.feature` that `container build` makes true: a project whose dev container is made of services. The
//! runtime of the real machines is tried by hand (`tests/real_containers.rs`): these are the program's own words and its refusals.

use crate::reasons::{expect, wrong};
use crate::stand_in::runtime::{install, Reaches};
use crate::world::World;

use super::{sentence, Sentence};

/// What the last command said, both streams.
fn said(w: &World) -> Result<(Option<i32>, String), crate::reasons::Failure> {
    let ran = w.said()?;
    Ok((ran.code, format!("{}\n{}", ran.stdout, ran.stderr)))
}

pub fn add(t: &mut Vec<Sentence>) {
    sentence(
        t,
        "an initialized ctxloom project under version control",
        |w, _| {
            w.d.ensure_project();
            Ok(())
        },
    );
    sentence(
        t,
        "a project with a dev container that is made of several services",
        |w, _| {
            install(&w.d.bin, Reaches::Nothing).map_err(|e| wrong(e.to_string()))?;
            // A project that Alice made herself, and has said yes to: its dev container is read, and not held back.
            w.d.library = Default::default();
            w.d.library.role("developer", &[]);
            w.write_library("developer")?;
            let folder = w.d.project.join(".devcontainer");
            std::fs::create_dir_all(&folder).map_err(|e| wrong(e.to_string()))?;
            std::fs::write(
                folder.join("devcontainer.json"),
                r#"{"dockerComposeFile": ["docker-compose.yml"], "service": "app", "runServices": ["app", "db"]}"#,
            )
            .map_err(|e| wrong(e.to_string()))?;
            super::library::alice_trusts_her_project(w)
        },
    );
    sentence(t, "Alice builds the image", |w, _| {
        w.cmd("ctxloom container build")
    });
    sentence(
        t,
        "it is refused, naming the services as what ctxloom does not take, and the setting for ctxloom's own image",
        |w, _| {
            let (code, said) = said(w)?;
            expect(
                code != Some(0)
                    && said.contains("service: app")
                    && said.contains("runServices: app, db")
                    && said.contains("does not take")
                    && said.contains("--ctxloom-image"),
                || format!("the build was not refused as it should be (code {code:?}): {said}"),
            )
        },
    );
}
