//! The sentences of `isolation.feature` that `container build` and `container check` make true: a container runtime whose wall holds,
//! leaves a hole, or cannot be judged (a stand-in runtime, which runs the script of a box here, so that what it reaches is what a box
//! with that wall would), and a project whose dev container is made of services. The runtime of the real machines is tried by hand
//! (`tests/real_containers.rs`): these are the program's own words and its refusals, not the runtime's.

use crate::reasons::{expect, wrong, Check};
use crate::stand_in::runtime::{install, Reaches};
use crate::world::World;

use super::{sentence, Sentence};

/// The words of a runtime's wall, as the scenarios say them, and what the stand-in does for them.
fn reaches_of(wall: &str) -> Option<Reaches> {
    match wall {
        "holds" => Some(Reaches::OnlyWithoutTheWall),
        "leaves an address of the machine open to containers" => Some(Reaches::Everything),
        "cannot be judged, as nothing is reached without the wall either" => Some(Reaches::Nothing),
        _ => None,
    }
}

/// What the last command said, both streams.
fn said(w: &World) -> Result<(Option<i32>, String), crate::reasons::Failure> {
    let ran = w.said()?;
    Ok((ran.code, format!("{}\n{}", ran.stdout, ran.stderr)))
}

fn the_wall_holds(w: &mut World) -> Check {
    let (code, said) = said(w)?;
    // The wall holds; where the way out has not been tried (no proxy image yet) the command does not say yes as a whole and exits not 0,
    // and says what to run: that is no wall that does not hold.
    let way_unknown = said.contains("way out: not tried");
    expect(
        said.contains("holds the wall") && (code == Some(0) || way_unknown),
        || format!("the check did not say that the wall holds (code {code:?}): {said}"),
    )?;
    // How many attempts were refused: a number, of a number that is more than none.
    let refused = said
        .split_whitespace()
        .zip(said.split_whitespace().skip(2))
        .find(|(_, of)| *of == "attempts")
        .and_then(|(n, _)| n.parse::<usize>().ok());
    let counted = said.contains(" of ") && said.contains(" attempts refused");
    expect(counted && refused.is_none_or(|n| n > 0), || {
        format!("the check did not say how many attempts were refused: {said}")
    })
}

fn the_wall_does_not_hold(w: &mut World) -> Check {
    let (code, said) = said(w)?;
    expect(
        code != Some(0) && said.contains("the wall does not hold") && said.contains("reached:"),
        || {
            format!("the check did not say that the wall does not hold and what was reached (code {code:?}): {said}")
        },
    )?;
    let reached = said.split("reached:").nth(1).unwrap_or_default();
    expect(reached.chars().any(|c| c.is_ascii_digit()), || {
        format!("the check named no address that was reached: {said}")
    })
}

fn the_check_proves_nothing(w: &mut World) -> Check {
    let (code, said) = said(w)?;
    expect(
        code != Some(0)
            && said.contains("the check proves nothing")
            && said.contains("containers are refused"),
        || {
            format!("the check did not say that it proves nothing and that containers are refused (code {code:?}): {said}")
        },
    )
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
        r"a container runtime whose wall (holds|leaves an address of the machine open to containers|cannot be judged, as nothing is reached without the wall either)",
        |w, a| {
            let reaches = reaches_of(a.get(1))
                .ok_or_else(|| wrong(format!("no runtime has a wall that {}", a.get(1))))?;
            install(&w.d.bin, reaches).map_err(|e| wrong(e.to_string()))?;
            Ok(())
        },
    );
    // Only the words of the check: another rule's "it says that ..." is its own.
    sentence(
        t,
        r"it says that (the wall holds, and how many attempts were refused|the wall does not hold, and what was reached|the check proves nothing, and containers are refused)",
        |w, a| match a.get(1) {
            "the wall holds, and how many attempts were refused" => the_wall_holds(w),
            "the wall does not hold, and what was reached" => the_wall_does_not_hold(w),
            _ => the_check_proves_nothing(w),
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
