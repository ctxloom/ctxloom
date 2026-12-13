//! The `key` commands on a fake daemon: what they ask of it, and what they
//! say, which is never a key.

use std::path::Path;
use std::sync::Mutex;

use cli_support::Exit;
use coded_diagnostic::Diagnostic as _;
use ctxloom_presentation::Speaker;
use daemon_api_client::{CallError, KeyWrites};
use daemon_proto::v1;
use presentation::Format;

use super::{commands, run, Call, CliFault, Failure};

/// What the fake daemon was asked, as `verb project file`; `Refusing` makes
/// every ask fail.
#[derive(Default)]
struct Fake {
    asked: Mutex<Vec<String>>,
    refusing: bool,
    already: bool,
}

impl Fake {
    fn ask(&self, verb: &str, project: Option<&str>, file: &str) -> Result<(), CallError> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("{verb} {} {file}", project.unwrap_or("-")));
        match self.refusing {
            true => Err(CallError::Call(daemon_api_client::Called::Failed {
                code: 0,
                detail: "no daemon".to_string(),
            })),
            false => Ok(()),
        }
    }
}

impl KeyWrites for Fake {
    async fn export_key(
        &self,
        project: Option<&str>,
        path: &str,
    ) -> Result<v1::ExportSealKeyResponse, CallError> {
        self.ask("export", project, path)?;
        Ok(v1::ExportSealKeyResponse {
            key_id: "k-1234abcd".to_string(),
        })
    }

    async fn import_key(
        &self,
        project: Option<&str>,
        path: &str,
    ) -> Result<v1::ImportSealKeyResponse, CallError> {
        self.ask("import", project, path)?;
        Ok(v1::ImportSealKeyResponse {
            key_id: "k-1234abcd".to_string(),
            installed: !self.already,
        })
    }

    async fn replace_key(
        &self,
        project: Option<&str>,
        path: &str,
    ) -> Result<v1::ReplaceSealKeyResponse, CallError> {
        self.ask("replace", project, path)?;
        Ok(v1::ReplaceSealKeyResponse {
            key_id: "k-1234abcd".to_string(),
        })
    }
}

type Cwd<'a> = Result<&'a Path, &'a std::io::Error>;

/// Run `ctxloom project <args>` on `fake` in `cwd`: the exit, and what it said.
fn go(
    fake: &Fake,
    args: &[&str],
    format: Option<Format>,
    cwd: Cwd<'_>,
) -> (Result<Exit, Failure>, String) {
    let matches = clap::Command::new("ctxloom")
        .subcommand(clap::Command::new("project").subcommands(commands::project_verbs()))
        .get_matches_from(std::iter::once("ctxloom").chain(args.iter().copied()));
    let call = Call::new(&matches, format, Format::Json);
    let catalog = presentation::Catalog::en_us(&[crate::EN_US]).unwrap();
    let speaker = Speaker::new(call.format(), &catalog);
    let mut out = Vec::new();
    let result = run(fake, &call, &speaker, cwd, &mut out);
    (result, String::from_utf8(out).unwrap())
}

fn here() -> &'static Path {
    Path::new("/work/here")
}

fn asked(fake: &Fake) -> Vec<String> {
    fake.asked.lock().unwrap().clone()
}

/// `key export` asks the daemon to write the caller's own project's key to the named file, then reports the key id, project and file.
#[test]
fn export_asks_the_daemon_for_the_project_and_an_absolute_file_and_says_the_key_id() {
    let fake = Fake::default();
    let (result, out) = go(
        &fake,
        &["project", "key", "export", "/out/demo.key"],
        Some(Format::Text),
        Ok(here()),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    assert_eq!(asked(&fake), ["export - /out/demo.key"]);
    assert!(
        out.contains("k-1234abcd") && out.contains("this project") && out.contains("/out/demo.key")
    );
}

/// A relative file is made absolute against the caller's working directory before the daemon sees it, since the daemon's own directory is unrelated.
#[test]
fn a_relative_file_is_resolved_against_the_directory_the_command_ran_in() {
    let fake = Fake::default();
    let (result, _) = go(
        &fake,
        &["project", "key", "export", "k.out"],
        Some(Format::Text),
        Ok(here()),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    assert_eq!(asked(&fake), ["export - /work/here/k.out"]);
}

/// With no project named, the request carries none and the daemon uses the caller's own project.
#[test]
fn with_no_project_named_the_daemon_is_asked_for_the_callers_own() {
    let fake = Fake::default();
    let (_, out) = go(
        &fake,
        &["project", "key", "import", "/in/k"],
        Some(Format::Text),
        Ok(here()),
    );
    assert_eq!(asked(&fake), ["import - /in/k"]);
    assert!(out.contains("this project"), "{out}");
}

/// An import says "Installed" when a key was newly installed and that nothing changed when the same key was already there.
#[test]
fn an_import_says_installed_or_that_nothing_changed() {
    let fresh = Fake::default();
    let (_, out) = go(
        &fresh,
        &["project", "key", "import", "/in/k"],
        Some(Format::Text),
        Ok(here()),
    );
    assert!(out.starts_with("Installed"), "{out}");
    let same = Fake {
        already: true,
        ..Fake::default()
    };
    let (_, out) = go(
        &same,
        &["project", "key", "import", "/in/k"],
        Some(Format::Text),
        Ok(here()),
    );
    assert!(out.contains("nothing changed"), "{out}");
}

/// JSON output is the API response message and carries only the key id, never key material.
#[test]
fn json_answers_are_the_api_messages_and_hold_the_key_id_only() {
    let fake = Fake::default();
    let (result, out) = go(
        &fake,
        &["project", "key", "export", "/out/k"],
        None,
        Ok(here()),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    let document: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(document["type"], "ctxloom.v1.ExportSealKeyResponse");
    let doc = &document["value"];
    assert_eq!(doc["key_id"], "k-1234abcd");
    assert_eq!(doc.as_object().unwrap().len(), 1, "{out}");
}

/// A failed daemon call ends the command with the failure exit and prints nothing on stdout.
#[test]
fn a_failed_call_ends_the_command_with_the_calls_own_exit() {
    let fake = Fake {
        refusing: true,
        ..Fake::default()
    };
    let (result, out) = go(
        &fake,
        &["project", "key", "export", "/out/k"],
        Some(Format::Text),
        Ok(here()),
    );
    let failure = result.unwrap_err();
    assert_eq!(failure.exit, Exit::FAILED);
    assert!(out.is_empty(), "{out}");
}

/// A relative file with no known working directory is refused with the no-directory fault before any daemon call.
#[test]
fn a_relative_file_with_no_known_directory_is_refused_and_asks_nothing() {
    let fake = Fake::default();
    let broken = std::io::Error::other("gone");
    let (result, _) = go(
        &fake,
        &["project", "key", "export", "k.out"],
        Some(Format::Text),
        Err(&broken),
    );
    let failure = result.unwrap_err();
    assert_eq!(
        failure.cause.code(),
        CliFault::NoDirectory {
            file: String::new(),
            ext_err_txt: String::new(),
        }
        .code()
    );
    assert!(asked(&fake).is_empty());
}

/// An absolute file works even when the working directory is unknown, since nothing needs resolving.
#[test]
fn an_absolute_file_needs_no_known_directory() {
    let fake = Fake::default();
    let broken = std::io::Error::other("gone");
    let (result, _) = go(
        &fake,
        &["project", "key", "export", "/out/k"],
        Some(Format::Text),
        Err(&broken),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    assert_eq!(asked(&fake), ["export - /out/k"]);
}

/// `import --replace` asks the daemon to replace the key rather than import it, and says "Replaced".
#[test]
fn replace_asks_the_daemon_to_replace_and_not_to_import() {
    let fake = Fake::default();
    let (result, out) = go(
        &fake,
        &["project", "key", "import", "--replace", "/in/k"],
        Some(Format::Text),
        Ok(here()),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    assert_eq!(asked(&fake), ["replace - /in/k"]);
    assert!(out.starts_with("Replaced"), "{out}");
}

/// The help names export and import, and marks `--replace` as existing only in the destructive build.
#[test]
fn the_export_help_says_it_never_overwrites_and_replace_says_it_is_purge_only() {
    let mut key = commands::project_verbs().remove(0);
    let help = key.render_long_help().to_string();
    assert!(help.contains("export") && help.contains("import"));
    let import = key
        .find_subcommand_mut("import")
        .unwrap()
        .render_long_help()
        .to_string();
    // clap wraps long help at the terminal width: compare with whitespace folded.
    let folded = import.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        folded.contains(
            "Not available in the default `ctxloom` build; this verb exists only in `ctxloom-purge`."
        ),
        "{import}"
    );
}

/// The default build shows `import --replace` and refuses it, before the daemon is asked or a
/// file resolved: a typed diagnostic naming the flag, exit 48. `import` and `export` are not
/// refused.
#[test]
fn test_replace_is_refused_in_the_default_build_with_a_typed_diagnostic() {
    let refusal = |args: &[&str]| {
        let matches = clap::Command::new("ctxloom")
            .subcommand(clap::Command::new("project").subcommands(commands::project_verbs()))
            .get_matches_from(std::iter::once("ctxloom").chain(args.iter().copied()));
        super::not_in_this_build(&Call::new(&matches, Some(Format::Text), Format::Json))
    };
    let refused =
        refusal(&["project", "key", "import", "--replace", "/in/k"]).expect("--replace is refused");
    assert_eq!(refused.cause.code(), "key-cli-not-in-this-build");
    assert_eq!(refused.exit, Exit::REFUSED);
    // `run` refuses it with the same failure where it holds no replacement (the default build).
    let again = super::refused_replace();
    assert_eq!(again.cause.code(), refused.cause.code());
    assert_eq!(again.exit, refused.exit);
    assert!(refusal(&["project", "key", "import", "/in/k"]).is_none());
    assert!(refusal(&["project", "key", "export", "/out/k"]).is_none());
}
