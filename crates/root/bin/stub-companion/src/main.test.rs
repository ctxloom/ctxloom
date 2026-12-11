use super::*;

/// Files by suffix beside the program `/x/reprise` or the prefix `/d/acme`.
fn beside<'a>(files: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |path| {
        files
            .iter()
            .find(|(suffix, _)| {
                path.ends_with(&format!(".{suffix}")) && !path.contains("elsewhere")
            })
            .map(|(_, text)| (*text).to_string())
    }
}

fn args(of: &[&str]) -> Vec<String> {
    of.iter().map(ToString::to_string).collect()
}

/// `version` answers JSON naming the program as invoked, with the stub version.
#[test]
fn version_answers_json_named_for_the_program() {
    let reply = answer(
        "/bin/ctxloom-companion-stub",
        &args(&["version", "--format", "json"]),
        &beside(&[]),
    );
    assert_eq!(reply.code, 0);
    assert_eq!(
        reply.stdout,
        "{\"name\":\"ctxloom-companion-stub\",\"version\":\"0.0.0-stub\"}\n"
    );
}

/// `loadout` prints the program's loadout file verbatim.
#[test]
fn loadout_prints_the_loadout_file_verbatim() {
    let files = [("loadout", "run:\n  version: 1\n")];
    let reply = answer(
        "/x/reprise",
        &args(&["loadout", "--format", "yaml"]),
        &beside(&files),
    );
    assert_eq!(
        (reply.code, reply.stdout.as_str()),
        (0, "run:\n  version: 1\n")
    );
}

/// With no loadout file, `loadout` succeeds and prints nothing.
#[test]
fn loadout_without_a_file_is_a_clean_nothing() {
    let reply = answer(
        "/x/reprise",
        &args(&["loadout", "--format", "yaml"]),
        &beside(&[]),
    );
    assert_eq!((reply.code, reply.stdout.as_str()), (0, ""));
}

/// An exit file beside the program makes `loadout` fail with the code it holds and print nothing.
#[test]
fn an_exit_file_makes_the_loadout_fail_with_that_code() {
    let files = [("loadout", "run:\n"), ("exit", "7\n")];
    let reply = answer(
        "/x/reprise",
        &args(&["loadout", "--format", "yaml"]),
        &beside(&files),
    );
    assert_eq!((reply.code, reply.stdout.as_str()), (7, ""));
}

/// The loadout probe must be asked for yaml: any other form is a usage error.
#[test]
fn the_probe_must_be_asked_for_yaml() {
    let files = [("loadout", "run:\n")];
    for asked in [
        &["loadout"][..],
        &["loadout", "--format", "json"],
        &["loadout", "yaml"],
    ] {
        let reply = answer("/x/reprise", &args(asked), &beside(&files));
        assert_eq!(reply.code, 2, "{asked:?}");
    }
}

/// No arguments, or any other command, is a usage error.
#[test]
fn anything_else_is_a_usage_error() {
    assert_eq!(answer("/x/p", &args(&[]), &beside(&[])).code, 2);
    assert_eq!(answer("/x/p", &args(&["serve"]), &beside(&[])).code, 2);
}

/// A hang file beside the program makes the stub hang rather than answer.
#[test]
fn a_hang_file_never_answers() {
    let files = [("hang", "")];
    let reply = answer(
        "/x/p",
        &args(&["loadout", "--format", "yaml"]),
        &beside(&files),
    );
    assert!(reply.hang);
}

/// The program name is the last path segment, or the whole text when there is none.
#[test]
fn the_program_name_is_the_last_segment() {
    assert_eq!(
        program_name("/a/b/ctxloom-companion-stub"),
        "ctxloom-companion-stub"
    );
    assert_eq!(program_name("reprise"), "reprise");
}

/// `--files <prefix>` says where the control files are and names the program by the prefix's last segment, and only files under that prefix are read.
#[test]
fn files_prefix_names_where_the_files_are_and_the_program() {
    let seen = std::cell::RefCell::new(Vec::new());
    let read = |path: &str| {
        seen.borrow_mut().push(path.to_string());
        (path == "/d/acme.loadout").then(|| "run:\n".to_string())
    };
    let reply = answer(
        "/target/stub",
        &args(&["--files", "/d/acme", "loadout", "--format", "yaml"]),
        &read,
    );
    assert_eq!((reply.code, reply.stdout.as_str()), (0, "run:\n"));
    let version = answer(
        "/target/stub",
        &args(&["--files", "/d/acme", "version"]),
        &read,
    );
    assert!(
        version.stdout.contains("\"name\":\"acme\""),
        "{}",
        version.stdout
    );
    assert!(
        seen.borrow().iter().all(|p| p.starts_with("/d/acme.")),
        "{:?}",
        seen.borrow()
    );
}

/// `--files` with no prefix after it is a usage error.
#[test]
fn a_files_flag_with_nothing_after_it_is_a_usage_error() {
    assert_eq!(answer("/x/p", &args(&["--files"]), &beside(&[])).code, 2);
}
