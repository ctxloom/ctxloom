//! The `station` commands on a fake daemon: what each asks of it and how each says its answer.

use std::cell::RefCell;

use cli_support::Exit;
use ctxloom_presentation::Speaker;
use daemon_proto::v1;
use presentation::Format;

use super::{commands, run, Call, Failure, Served};

/// The daemon as the commands ask it: what it was asked, and what it answers.
struct Fake {
    status: v1::GetSiteStatusResponse,
    running: Option<bool>,
    asked: RefCell<Vec<String>>,
}

impl Served for Fake {
    fn status(&self, site: Option<&str>) -> Result<v1::GetSiteStatusResponse, Failure> {
        self.asked.borrow_mut().push(format!("status {site:?}"));
        Ok(self.status.clone())
    }

    fn running(&self, _: Option<&str>) -> Option<bool> {
        self.running
    }
}

fn held() -> v1::GetSiteStatusResponse {
    v1::GetSiteStatusResponse {
        site: "site-1".to_string(),
        attached_at: Some(Default::default()),
        ..v1::GetSiteStatusResponse::default()
    }
}

fn fake() -> Fake {
    Fake {
        status: held(),
        running: Some(true),
        asked: RefCell::default(),
    }
}

/// Run `ctxloom <args>` on `uses`: the answer, or the failure.
fn go(uses: &Fake, args: &[&str], explicit: Option<Format>) -> (Result<Exit, Failure>, String) {
    let matches = clap::Command::new("ctxloom")
        .subcommands(commands::nouns())
        .get_matches_from(std::iter::once("ctxloom").chain(args.iter().copied()));
    let call = Call::new(&matches, explicit, Format::Json);
    let catalog = presentation::Catalog::en_us(&[crate::EN_US]).unwrap();
    let speaker = Speaker::new(call.format(), &catalog);
    let mut out = Vec::new();
    let result = run(uses, &call, &speaker, &mut out);
    (result, String::from_utf8(out).unwrap())
}

/// `station status` says whether a station holds the site and whether one is running, in words.
#[test]
fn test_status_says_who_holds_the_site_and_whether_one_runs() {
    let (result, out) = go(&fake(), &["station", "status"], Some(Format::Text));
    assert_eq!(result.unwrap(), Exit::OK);
    assert!(out.contains("a station holds it"), "{out}");
    assert!(out.contains("station: running"), "{out}");
}

/// A site nothing attached to says so, and a machine with no station running says that apart: the
/// record and the probe are two things.
#[test]
fn test_status_says_an_unattached_site_and_no_station_running_apart() {
    let mut uses = fake();
    uses.status = v1::GetSiteStatusResponse {
        site: "site-1".to_string(),
        ..v1::GetSiteStatusResponse::default()
    };
    uses.running = Some(false);
    let (_, out) = go(&uses, &["station", "status"], Some(Format::Text));
    assert!(out.contains("no station holds it"), "{out}");
    assert!(out.contains("none running"), "{out}");
}

/// A record that says held while no station runs here is said as both: a station killed outright.
#[test]
fn test_status_says_a_held_record_with_no_station_running() {
    let mut uses = fake();
    uses.running = Some(false);
    let (_, out) = go(&uses, &["station", "status"], Some(Format::Text));
    assert!(out.contains("a station holds it"), "{out}");
    assert!(out.contains("none running"), "{out}");
}

/// In JSON the answer is the daemon's record and the probe beside it, each a field of one document.
#[test]
fn test_status_in_json_holds_the_daemons_record_and_the_probe() {
    let (result, out) = go(&fake(), &["station", "status"], Some(Format::Json));
    assert_eq!(result.unwrap(), Exit::OK);
    let document: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(document["type"], "ctxloom.cli.v1.StationStatus");
    let value = &document["value"];
    assert!(value.get("attached").is_none(), "{value}");
    assert!(!value["attached_at"].is_null(), "{value}");
    assert_eq!(value["running"], true);
}

/// `--site` names the site asked about, and none asks about the host's.
#[test]
fn test_the_site_flag_names_the_site_asked_about() {
    let uses = fake();
    let _ = go(&uses, &["station", "status"], None);
    let _ = go(&uses, &["station", "status", "--site", "site-9"], None);
    assert_eq!(
        *uses.asked.borrow(),
        ["status None", "status Some(\"site-9\")"]
    );
}

/// The station has no takeover verb: the lock decides who the station is, and a hung one is ended by
/// killing it.
#[test]
fn test_the_station_noun_has_no_takeover_verb() {
    let refused = clap::Command::new("ctxloom")
        .subcommands(commands::nouns())
        .try_get_matches_from(["ctxloom", "station", "takeover"]);
    assert_eq!(
        refused.unwrap_err().kind(),
        clap::error::ErrorKind::InvalidSubcommand
    );
}

/// The bare noun prints help naming its verb, which is prose: a machine-readable format asked of it is refused.
#[test]
fn test_the_bare_noun_prints_help_naming_its_verb() {
    let (result, out) = go(&fake(), &["station"], Some(Format::Text));
    assert_eq!(result.unwrap(), Exit::OK);
    assert!(out.contains("status"), "status in {out}");
    let (refused, _) = go(&fake(), &["station"], Some(Format::Json));
    assert_eq!(
        refused.unwrap_err().cause.code(),
        "station-cli-help-not-payload"
    );
}
