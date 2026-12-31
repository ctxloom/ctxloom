//! The policy of a git that runs nothing of a project: one list, for every caller that asks for it ([`crate::Runner::contained`]).
//!
//! A repository, the person's git configuration and the environment can each name a program that git runs on an ordinary call: a hook,
//! a file-system monitor (`core.fsmonitor`), a filter (`filter.<n>.clean`, `smudge`, `process`) that an attribute selects, a converter
//! or an external diff, a merge driver, a signing or a credential program, an editor, a pager, a transport's command. An agent that
//! works in the repository can write every one of them. The policy sets the fixed ones off, asks git which filters, converters and
//! drivers are named and sets each of those off too, and takes the variables that name a program out of the environment.
//!
//! What a filter is for is lost with it: a file that the repository stores through one (a large file kept as a pointer) is read as the
//! bytes that lie in the folder, and a checkout leaves what is stored. A filter is never run to make a content right.
//!
//! Not covered: a program that the repository's configuration names and that is changed between the question and the call (a window of
//! milliseconds; a hostile agent is the container's to stop), and the git program itself.

use std::ffi::OsString;

/// What git is asked, without running anything: the keys that name a program of a filter, a converter or a driver.
pub(crate) const DRIVERS_ASKED: [&str; 5] = [
    "config",
    "--name-only",
    "-z",
    "--get-regexp",
    r"^(filter\..+\.(clean|smudge|process|required)|diff\..+\.(command|textconv)|merge\..+\.driver)$",
];

/// The null device: a hooks path that holds no hook, and that nobody can write one into.
fn no_hooks() -> &'static str {
    match os::host().flavor() {
        os::Flavor::Unix => "/dev/null",
        _ => "NUL",
    }
}

/// The settings that are always set, whatever the repository says.
fn fixed() -> Vec<(String, String)> {
    [
        ("core.hooksPath", no_hooks()),
        ("core.fsmonitor", "false"),
        ("core.untrackedCache", "false"),
        ("commit.gpgsign", "false"),
        ("tag.gpgsign", "false"),
        ("tag.forceSignAnnotated", "false"),
        ("push.gpgSign", "false"),
        ("diff.external", ""),
        ("credential.helper", ""),
        ("core.askPass", ""),
        ("core.sshCommand", "false"),
        ("core.editor", "true"),
        ("sequence.editor", "true"),
        ("core.pager", "cat"),
        ("gc.auto", "0"),
        ("maintenance.auto", "false"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect()
}

/// Each key that git named (`stdout` of [`DRIVERS_ASKED`], separated by NUL), with what sets it off: a filter that is required is not,
/// a converter is the identity, the others are empty.
pub(crate) fn blanked(stdout: &[u8]) -> Vec<(String, &'static str)> {
    stdout
        .split(|b| *b == 0)
        .filter(|key| !key.is_empty())
        .map(|key| {
            let key = String::from_utf8_lossy(key).into_owned();
            let off = if key.ends_with(".required") {
                "false"
            // An empty converter is a program with no name, which git fails to run; `cat` hands the file on as it is.
            } else if key.ends_with(".textconv") {
                "cat"
            } else {
                ""
            };
            (key, off)
        })
        .collect()
}

/// What is set in git's environment (`Some`) or taken out of it (`None`): the fixed and the blanked settings, as `GIT_CONFIG_COUNT` and
/// its numbered pairs (a key of any characters, and above any file), and the variables that name a program.
pub(crate) fn environment_changes(
    blanked: &[(String, &'static str)],
) -> Vec<(OsString, Option<OsString>)> {
    let settings: Vec<(String, String)> = fixed()
        .into_iter()
        .chain(blanked.iter().map(|(k, v)| (k.clone(), (*v).to_owned())))
        .collect();
    let mut changes: Vec<(OsString, Option<OsString>)> = vec![(
        "GIT_CONFIG_COUNT".into(),
        Some(settings.len().to_string().into()),
    )];
    for (n, (key, value)) in settings.into_iter().enumerate() {
        changes.push((format!("GIT_CONFIG_KEY_{n}").into(), Some(key.into())));
        changes.push((format!("GIT_CONFIG_VALUE_{n}").into(), Some(value.into())));
    }
    for (name, value) in [
        // The agent can write refs/replace: an object that it replaced is not read as its replacement.
        ("GIT_NO_REPLACE_OBJECTS", "1"),
        ("GIT_PAGER", "cat"),
        ("GIT_EDITOR", "true"),
        ("GIT_SEQUENCE_EDITOR", "true"),
    ] {
        changes.push((name.into(), Some(value.into())));
    }
    for name in [
        "GIT_EXTERNAL_DIFF",
        "GIT_SSH",
        "GIT_SSH_COMMAND",
        "GIT_PROXY_COMMAND",
    ] {
        changes.push((name.into(), None));
    }
    changes
}
