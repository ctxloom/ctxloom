//! The `store` command on a fake daemon: what it asks of it, and what it
//! says.

use std::path::Path;
use std::sync::Mutex;

use cli_support::Exit;
use coded_diagnostic::Diagnostic as _;
use ctxloom_presentation::Speaker;
use daemon_api_client::{CallError, StoreWrites};
use daemon_proto::v1;
use presentation::Format;

use super::{command, run, Call, CliFault, Failure};

/// What the fake daemon was asked, the directory or `-` for none;
/// `refusing` makes every ask fail.
#[derive(Default)]
struct Fake {
    asked: Mutex<Vec<String>>,
    refusing: bool,
}

impl StoreWrites for Fake {
    async fn export_store(&self, path: Option<&str>) -> Result<v1::ExportStoreResponse, CallError> {
        self.asked
            .lock()
            .unwrap()
            .push(path.unwrap_or("-").to_string());
        if self.refusing {
            return Err(CallError::Call(daemon_api_client::Called::Failed {
                code: 0,
                detail: "no daemon".to_string(),
            }));
        }
        Ok(v1::ExportStoreResponse {
            path: path
                .unwrap_or("/home/u/.ctxloom/ctxloom.db.export")
                .to_string(),
            files: vec!["store.jsonl".to_string(), "manifest.json".to_string()],
            records: 12,
            streams: 3,
            digested: 2,
        })
    }
}

type Cwd<'a> = Result<&'a Path, &'a std::io::Error>;

/// Run `ctxloom <args>` on `fake` in `cwd`: the exit, and what it said.
fn go(
    fake: &Fake,
    args: &[&str],
    format: Option<Format>,
    cwd: Cwd<'_>,
) -> (Result<Exit, Failure>, String) {
    let matches = clap::Command::new("ctxloom")
        .subcommand(command())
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

/// `store export` with no directory asks the daemon for none (it writes beside the store), and
/// says where the export is and what it holds.
#[test]
fn test_export_with_no_directory_asks_for_none_and_says_where_it_went() {
    let fake = Fake::default();
    let (result, out) = go(&fake, &["store", "export"], Some(Format::Text), Ok(here()));
    assert_eq!(result.unwrap(), Exit::OK);
    assert_eq!(asked(&fake), ["-"]);
    assert_eq!(
        out,
        "Exported the store to /home/u/.ctxloom/ctxloom.db.export: 12 rows of 3 streams, 2 folded (store.jsonl, manifest.json).\n"
    );
}

/// A relative `--to` is made absolute against the directory the command ran in before the daemon
/// sees it, since the daemon's own directory is unrelated; an absolute one is passed as it is.
#[test]
fn test_export_to_a_relative_directory_is_resolved_against_the_commands_directory() {
    let fake = Fake::default();
    let (result, _) = go(
        &fake,
        &["store", "export", "--to", "out"],
        Some(Format::Text),
        Ok(here()),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    let (result, _) = go(
        &fake,
        &["store", "export", "--to", "/abs/out"],
        Some(Format::Text),
        Ok(here()),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    assert_eq!(asked(&fake), ["/work/here/out", "/abs/out"]);
}

/// A relative `--to` with no known working directory is refused with the no-directory fault
/// before any daemon call; an absolute one needs no directory.
#[test]
fn test_export_to_a_relative_directory_with_no_known_directory_is_refused_and_asks_nothing() {
    let fake = Fake::default();
    let broken = std::io::Error::other("gone");
    let (result, _) = go(
        &fake,
        &["store", "export", "--to", "out"],
        Some(Format::Text),
        Err(&broken),
    );
    assert_eq!(
        result.unwrap_err().cause.code(),
        CliFault::NoDirectory {
            dir: String::new(),
            ext_err_txt: String::new(),
        }
        .code()
    );
    assert!(asked(&fake).is_empty());
    let (result, _) = go(
        &fake,
        &["store", "export", "--to", "/abs/out"],
        Some(Format::Text),
        Err(&broken),
    );
    assert_eq!(result.unwrap(), Exit::OK);
}

/// JSON output is the API's response message, its fields as the daemon answered them.
#[test]
fn test_json_answer_is_the_api_message() {
    let fake = Fake::default();
    let (result, out) = go(&fake, &["store", "export"], None, Ok(here()));
    assert_eq!(result.unwrap(), Exit::OK);
    let document: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(document["type"], "ctxloom.v1.ExportStoreResponse");
    assert_eq!(document["value"]["records"], "12");
    assert_eq!(document["value"]["digested"], "2");
}

/// A failed daemon call ends the command with the call's own exit and prints nothing on stdout.
#[test]
fn test_a_failed_call_ends_the_command_with_the_calls_exit_and_prints_nothing() {
    let fake = Fake {
        refusing: true,
        ..Fake::default()
    };
    let (result, out) = go(&fake, &["store", "export"], Some(Format::Text), Ok(here()));
    assert_eq!(result.unwrap_err().exit, Exit::FAILED);
    assert!(out.is_empty(), "{out}");
}

/// The help names the four files, says the store is only read, and lists what is refused.
#[test]
fn test_the_export_help_names_its_files_and_its_refusals() {
    let mut store = command();
    let help = store
        .find_subcommand_mut("export")
        .unwrap()
        .render_long_help()
        .to_string();
    for word in [
        "store.jsonl",
        "digest.jsonl",
        "descriptors.binpb",
        "manifest.json",
        "only read",
        "Refused",
    ] {
        assert!(help.contains(word), "{word}: {help}");
    }
}
