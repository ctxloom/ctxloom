//! The ports' default behaviour.

use super::*;

struct NoRootIgnored;

impl ConfigFiles for NoRootIgnored {
    fn source(&self) -> Source {
        Source::Home
    }

    fn app_dir(&self) -> String {
        "/h/.ctxloom".to_string()
    }

    fn layers(&self) -> Result<Vec<LayerText>, Failure> {
        Ok(Vec::new())
    }

    fn layer(&self, _scope: Scope) -> Result<Option<LayerText>, Failure> {
        Ok(None)
    }

    fn layer_path(&self, _scope: Scope) -> String {
        String::new()
    }

    fn write_layer(&self, _scope: Scope, _text: &str) -> Result<(), Failure> {
        Ok(())
    }
}

/// a plain file is not executable
#[test]
fn test_a_put_file_is_plain() {
    let put = Put::file("a/b.md", "x");
    assert_eq!(
        (put.path.as_str(), put.bytes.as_slice(), put.executable),
        ("a/b.md", b"x".as_slice(), false)
    );
}

/// configload: an adapter that never ignores a `CTXLOOM_ROOT` says nothing of
/// one.
#[test]
fn test_a_config_source_ignores_no_root_unless_it_says_so() {
    assert_eq!(NoRootIgnored.ignored_root(), None);
}

/// An adapter that does not tell the project's layer has none to tell.
#[test]
fn test_a_config_source_has_no_project_layer_unless_it_says_so() {
    assert_eq!(NoRootIgnored.project_layer_path(), None);
}

/// A plain relative name is non-empty, relative and has only plain segments,
/// with no empty, `.` or `..` part.
#[test]
fn test_a_plain_relative_name_has_only_plain_segments() {
    for ok in ["a", "a/b", "a.b/c-d", ".hidden/x", "a..b"] {
        assert!(is_plain_relative(ok), "{ok:?}");
    }
    for bad in [
        "", "/", "/a", "a/", "a//b", ".", "..", "a/./b", "a/../b", "../a",
    ] {
        assert!(!is_plain_relative(bad), "{bad:?}");
    }
}

/// The guard is the same on every host: what Windows would read as a
/// separator, a root or a drive is refused on Linux too, so a name that would
/// climb there is refused everywhere.
#[test]
fn test_a_plain_relative_name_has_no_windows_separator_root_or_drive() {
    for bad in [
        "a\\..\\b",
        "..\\a",
        "a\\b",
        "\\a",
        "\\\\server\\share",
        "C:",
        "C:a",
        "c:/a",
        "C:\\a",
        "z:..",
    ] {
        assert!(!is_plain_relative(bad), "{bad:?}");
    }
}

/// NTFS reads `name:stream` as an alternate data stream, a reserved device
/// name (with or without an extension) as the device, and drops a trailing dot
/// or space; none of those is a plain name, on any host.
#[test]
fn test_a_plain_relative_name_has_no_stream_device_or_trailing_dot_or_space() {
    for bad in [
        "a:stream",
        "dir/file.txt:hidden",
        "a/b:$DATA",
        "NUL",
        "nul",
        "a/CON",
        "con.txt",
        "PRN.tar.gz",
        "aux",
        "COM1",
        "com9.log",
        "LPT1",
        "lpt9.x",
        "x/NUL/y",
        "a.",
        "a /b",
        "a/b ",
        "a/b.",
        "a./b",
    ] {
        assert!(!is_plain_relative(bad), "{bad:?}");
    }
    for ok in [
        "nullable",
        "console",
        "COM0",
        "COM10",
        "LPT",
        "com",
        "a b",
        "a.b",
        "auxiliary/x",
        "x.nul",
    ] {
        assert!(is_plain_relative(ok), "{ok:?}");
    }
}

/// D1: a probe site's environment may hold a secret, so its Debug names each
/// variable and shows no value.
#[test]
fn test_a_probe_site_shows_its_variables_names_and_withholds_their_values() {
    let site = ProbeSite {
        env: vec![
            ("PATH".to_string(), "/secret/bin".to_string()),
            ("TOKEN".to_string(), "fixture-not-shown".to_string()),
        ],
        cwd: "/work/project".to_string(),
    };
    let shown = format!("{site:?}");
    assert_eq!(
        shown,
        "ProbeSite { env: [\"PATH\", \"TOKEN\"], cwd: \"/work/project\" }"
    );
}
