//! The programs that a companion's hooks and servers call, which must be in the box: they run inside. A program that is not there is
//! said at the start; one that a guard needs (`on_failure: deny`) refuses the start, since the guard would not hold.
//!
//! ctxloom's own program is not among them: its hooks and tools are not part of a container.

use std::path::PathBuf;
use std::time::Duration;

use container_ports::{BoxNetwork, BoxRun, ContainerRuntime, LABEL_OWNER};

/// A program that a hook or a server of a companion calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Needed {
    /// What calls it, as the person reads it: `hook ltk/pre_tool`, `server taskloom`.
    pub by: String,
    /// The command, as the entry spells it.
    pub program: String,
    /// The entry's failure is a no (`on_failure: deny`): without the program it would not hold.
    pub guard: bool,
}

/// The program that a command calls: its first word. A hook's command is a line (`ltk evaluate`), and what has to be in the box is the
/// program.
pub(crate) fn program_of(command: &str) -> String {
    command
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// What the start says of the programs that are not in the box, and its refusal when one of them is a guard's.
pub(crate) fn judge(
    needs: &[Needed],
    companions: &[(String, PathBuf)],
    missing_in_image: &[String],
) -> (Vec<String>, Option<String>) {
    let mut said = Vec::new();
    let mut guards = Vec::new();
    for need in needs {
        let name = need.program.rsplit('/').next().unwrap_or(&need.program);
        let mounted = companions.iter().any(|(n, _)| n == name);
        if mounted || !missing_in_image.contains(&need.program) {
            continue;
        }
        said.push(format!(
            "not there: {} calls {}, which the box does not have",
            need.by, need.program
        ));
        if need.guard {
            guards.push(format!("{} ({})", need.program, need.by));
        }
    }
    let refusal = (!guards.is_empty()).then(|| {
        format!(
            "{} is a guard (on_failure: deny) whose program is not in the box, so it would not hold; the start is refused",
            guards.join(", ")
        )
    });
    (said, refusal)
}

/// Which of the programs in `needs` the image does not have: asked of the image in a box with no network. Companions' programs are
/// mounted at the box's path and are not asked. An image that could not be asked is an error with its cause, never "nothing is missing".
pub(crate) fn missing_in(
    runtime: &dyn ContainerRuntime,
    image: &str,
    owner: &str,
    needs: &[Needed],
    companions: &[(String, PathBuf)],
) -> Result<Vec<String>, String> {
    let asked: Vec<String> = needs
        .iter()
        .map(|n| n.program.clone())
        .filter(|p| {
            let name = p.rsplit('/').next().unwrap_or(p);
            !companions.iter().any(|(n, _)| n == name)
        })
        .collect();
    if asked.is_empty() {
        return Ok(Vec::new());
    }
    let mut command = vec![
        "sh".to_owned(),
        "-c".to_owned(),
        "for p in \"$@\"; do command -v \"$p\" >/dev/null 2>&1 || echo \"$p\"; done".to_owned(),
        "sh".to_owned(),
    ];
    command.extend(asked);
    let out = runtime
        .run_box(&BoxRun {
            name: format!("ctxloom-next-{owner}-programs"),
            image: image.to_owned(),
            network: BoxNetwork::Nothing,
            host_name: false,
            command,
            labels: vec![(LABEL_OWNER.to_owned(), owner.to_owned())],
            wait: Duration::from_secs(60),
        })
        .map_err(|e| format!("the programs that hooks and servers call could not be looked for in the image: {e}"))?;
    match out.exit {
        Some(0) => Ok(out.stdout.lines().map(str::to_owned).collect()),
        other => Err(format!(
            "the look for the programs that hooks and servers call in the image ended with {}",
            other.map_or("a signal".to_owned(), |c| format!("code {c}"))
        )),
    }
}

#[cfg(test)]
#[path = "needs.test.rs"]
mod tests;
