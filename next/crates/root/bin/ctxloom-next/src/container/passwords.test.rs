//! The warning of a password in the project's version control settings, over real git in a temporary project.
#![allow(
    clippy::disallowed_methods,
    reason = "the tests write the project's own settings files, as a person would"
)]

use std::path::Path;

use crate::container::test_world::world;

use super::warnings;

fn set(w: &crate::container::test_world::World, project: &Path, args: &[&str]) {
    w.run(project, args);
}

fn warn(w: &crate::container::test_world::World, project: &Path) -> Vec<String> {
    warnings(&w.git, project)
}

/// A password in the address of a remote is warned of, by the remote's name; an address without one is not; the value is nowhere.
#[test]
fn a_password_in_the_address_of_a_remote_is_warned_of_by_the_remotes_name_and_never_the_value() {
    let w = world();
    let project = w.project(&[]);
    set(
        &w,
        &project,
        &[
            "remote",
            "add",
            "mirror",
            "https://alice:made-up@git.example/beta.git",
        ],
    );
    set(
        &w,
        &project,
        &["remote", "add", "plain", "https://git.example/beta.git"],
    );
    let said = warn(&w, &project);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("a password") && said[0].contains("\"mirror\""),
        "{said:?}"
    );
    assert!(!said.join("\n").contains("made-up"), "{said:?}");
    assert!(!said.join("\n").contains("alice"), "{said:?}");
}

/// A name alone in an address may be a token: said as that; an address for ssh has no login that a program can use.
#[test]
fn a_name_alone_in_an_address_may_be_a_token_and_an_address_for_ssh_is_none() {
    let w = world();
    let project = w.project(&[]);
    set(
        &w,
        &project,
        &[
            "remote",
            "add",
            "t",
            "https://a-made-up-name@git.example/beta.git",
        ],
    );
    set(
        &w,
        &project,
        &["remote", "add", "s", "git@git.example:beta.git"],
    );
    let said = warn(&w, &project);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("may be a token") && said[0].contains("\"t\""),
        "{said:?}"
    );
    assert!(!said[0].contains("made-up-name"), "{said:?}");
}

/// A header that logs in is warned of; another header is not; the value is nowhere.
#[test]
fn a_header_that_logs_in_is_warned_of_and_its_value_is_not_said() {
    let w = world();
    let project = w.project(&[]);
    set(
        &w,
        &project,
        &[
            "config",
            "http.extraHeader",
            "Authorization: Basic bWFkZS11cA==",
        ],
    );
    set(
        &w,
        &project,
        &[
            "config",
            "http.https://other.example/.extraHeader",
            "X-Trace: 1",
        ],
    );
    let said = warn(&w, &project);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("header that logs in"), "{said:?}");
    assert!(!said[0].contains("bWFkZS11cA"), "{said:?}");
}

/// What the agent can read counts: a file that the project's settings include from inside the project. One outside it, and the person's
/// own home, are not the box's.
#[test]
fn a_file_included_from_inside_the_project_counts_and_one_outside_it_does_not() {
    let w = world();
    let project = w.project(&[]);
    w.put(
        &project.join("secret.inc"),
        "[remote \"inside\"]\n\turl = https://alice:made-up@git.example/a.git\n",
    );
    let outside = w.root.path().join("outside.inc");
    w.put(
        &outside,
        "[remote \"outside\"]\n\turl = https://alice:made-up@git.example/b.git\n",
    );
    set(
        &w,
        &project,
        &[
            "config",
            "--add",
            "include.path",
            project.join("secret.inc").to_str().unwrap(),
        ],
    );
    set(
        &w,
        &project,
        &["config", "--add", "include.path", outside.to_str().unwrap()],
    );
    let said = warn(&w, &project);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("\"inside\""), "{said:?}");
}

/// What the box names reaches the person with nothing that turns the text.
#[test]
fn a_remote_named_with_a_character_that_turns_text_is_shown_as_its_code() {
    let w = world();
    let project = w.project(&[]);
    set(
        &w,
        &project,
        &[
            "remote",
            "add",
            "evil\u{202e}name",
            "https://a:b@git.example/x.git",
        ],
    );
    let said = warn(&w, &project);
    assert!(
        said[0].contains("\\u{202e}") && !said[0].contains('\u{202e}'),
        "{said:?}"
    );
}

fn said_of(w: &crate::container::test_world::World, project: &Path) -> String {
    warn(w, project).join("\n")
}

/// The settings that the agent can read in a linked worktree's project: the common directory holds them, not `.git` of the project.
#[test]
fn a_project_that_is_a_linked_worktree_is_read_through_its_common_directory() {
    let w = world();
    let main = w.project(&[]);
    set(
        &w,
        &main,
        &[
            "remote",
            "add",
            "mirror",
            "https://alice:made-up@git.example/b.git",
        ],
    );
    let linked = w.root.path().join("linked");
    w.run(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            linked.to_str().unwrap(),
            "-b",
            "linked",
        ],
    );
    let text = said_of(&w, &linked);
    assert!(text.contains("\"mirror\""), "{text}");
    assert!(!text.contains("made-up"), "{text}");
}

/// What else carries a login: an address rewritten by `insteadOf` (the rewritten-to part is in the key), a proxy, a credential helper
/// that holds the password in its line, and headers that carry a token by their name; none of the values is said.
#[test]
fn an_address_rewrite_a_proxy_a_helper_and_a_header_with_a_token_are_warned_of_and_no_value_is_said(
) {
    let w = world();
    let project = w.project(&[]);
    set(
        &w,
        &project,
        &[
            "config",
            "url.https://alice:made-up@git.example/.insteadOf",
            "example:",
        ],
    );
    set(
        &w,
        &project,
        &[
            "config",
            "url.https://bob:made-up@git.example/.pushInsteadOf",
            "pex:",
        ],
    );
    set(
        &w,
        &project,
        &[
            "config",
            "http.proxy",
            "http://carol:made-up@proxy.example:3128",
        ],
    );
    set(
        &w,
        &project,
        &[
            "config",
            "http.https://x.example/.proxy",
            "http://dave:made-up@proxy.example:3128",
        ],
    );
    set(
        &w,
        &project,
        &[
            "config",
            "credential.helper",
            "!f() { echo password=made-up; }; f",
        ],
    );
    set(
        &w,
        &project,
        &["config", "http.extraHeader", "PRIVATE-TOKEN: made-up"],
    );
    set(
        &w,
        &project,
        &[
            "config",
            "http.https://y.example/.extraHeader",
            "X-Api-Key: made-up",
        ],
    );
    set(
        &w,
        &project,
        &[
            "config",
            "http.https://z.example/.extraHeader",
            "Accept: text/plain",
        ],
    );
    let said = warn(&w, &project);
    let text = said.join("\n");
    assert!(!text.contains("made-up"), "{text}");
    for (what, word) in [
        ("insteadOf", "insteadOf"),
        ("pushInsteadOf", "pushInsteadOf"),
        ("http.proxy", "proxy"),
        ("credential helper", "credential helper"),
        ("header", "header"),
    ] {
        assert!(text.contains(word), "{what}: {text}");
    }
    assert_eq!(
        said.iter().filter(|l| l.contains("header")).count(),
        2,
        "the token header and the key header, and not the plain one: {text}"
    );
}

/// A password that holds a slash is still a password; a remote whose own name is an address with a login is not shown by that name.
#[test]
fn a_password_with_a_slash_is_one_and_a_name_that_holds_a_login_is_not_shown() {
    let w = world();
    let project = w.project(&[]);
    set(
        &w,
        &project,
        &[
            "remote",
            "add",
            "slashed",
            "https://alice:made/up@git.example/b.git",
        ],
    );
    set(
        &w,
        &project,
        &[
            "config",
            "remote.https://eve:made-up@git.example/x.url",
            "https://eve:made-up@git.example/x",
        ],
    );
    let said = warn(&w, &project);
    let text = said.join("\n");
    assert!(
        text.contains("\"slashed\"") && text.contains("a password"),
        "{text}"
    );
    assert!(!text.contains("made") && !text.contains("eve"), "{text}");
    assert!(text.contains("not shown"), "{text}");
}

/// A proxy is written without its scheme too (`user:password@host:port`, as git and curl take it): its password is warned of, and one
/// without a login is not.
#[test]
fn a_proxy_written_without_its_scheme_is_warned_of_when_it_holds_a_password() {
    let w = world();
    let project = w.project(&[]);
    set(
        &w,
        &project,
        &["config", "http.proxy", "dave:made-up@proxy.example:3128"],
    );
    let text = warn(&w, &project).join("\n");
    assert!(
        text.contains("proxy") && text.contains("a password"),
        "{text}"
    );
    assert!(
        !text.contains("made-up") && !text.contains("dave"),
        "{text}"
    );
    let w = world();
    let project = w.project(&[]);
    set(
        &w,
        &project,
        &["config", "http.proxy", "proxy.example:3128"],
    );
    assert_eq!(warn(&w, &project), Vec::<String>::new());
}

/// An `@` in the path of an address is no login: it is a name of a tag or a branch. A login that is before the host is one, and a password
/// with a slash in it still is.
#[test]
fn an_at_sign_in_the_path_of_an_address_is_no_login() {
    let w = world();
    let project = w.project(&[]);
    for (name, url) in [
        ("path", "https://git.example/team/repo@v2.git"),
        ("port", "https://git.example:8443/a:b@c"),
        ("v6", "https://[::1]/a:b@c"),
    ] {
        set(&w, &project, &["remote", "add", name, url]);
    }
    assert_eq!(warn(&w, &project), Vec::<String>::new());
    set(
        &w,
        &project,
        &["remote", "add", "named", "https://alice@git.example/x"],
    );
    set(
        &w,
        &project,
        &[
            "remote",
            "add",
            "both",
            "https://alice:made-up@git.example/x@y",
        ],
    );
    let text = warn(&w, &project).join("\n");
    assert!(
        text.contains("\"named\"") && text.contains("may be a token"),
        "{text}"
    );
    assert!(
        text.contains("\"both\"") && text.contains("a password"),
        "{text}"
    );
    assert!(!text.contains("made-up"), "{text}");
}
