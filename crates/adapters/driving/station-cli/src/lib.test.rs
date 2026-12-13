//! The `station` commands on a fake daemon: what each asks of it and how each says its answer.

use std::cell::RefCell;

use cli_support::Exit;
use ctxloom_presentation::Speaker;
use daemon_proto::v1;
use presentation::Format;

use super::{commands, run, Call, Endpoint, Failure, Served};

/// The daemon as the commands ask it: what it was asked, and what it answers.
struct Fake {
    status: v1::GetSiteStatusResponse,
    taken: Result<v1::TakeOverStationResponse, &'static str>,
    endpoint: Option<Endpoint>,
    asked: RefCell<Vec<String>>,
}

/// A refusal the daemon answered, said in its own code.
#[derive(Debug)]
struct Declined(&'static str);

impl std::fmt::Display for Declined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl coded_diagnostic::Diagnostic for Declined {
    fn code(&self) -> &str {
        self.0
    }

    fn args(&self) -> Vec<(&str, coded_diagnostic::Arg)> {
        Vec::new()
    }
}

impl Served for Fake {
    fn status(&self, site: Option<&str>) -> Result<v1::GetSiteStatusResponse, Failure> {
        self.asked.borrow_mut().push(format!("status {site:?}"));
        Ok(self.status.clone())
    }

    fn take_over(
        &self,
        site: Option<&str>,
        even_if_live: bool,
    ) -> Result<v1::TakeOverStationResponse, Failure> {
        self.asked
            .borrow_mut()
            .push(format!("take-over {site:?} {even_if_live}"));
        self.taken
            .map_err(|code| Failure::new(Declined(code), Exit::REFUSED))
    }

    fn endpoint(&self, _: Option<&str>) -> Option<Endpoint> {
        self.endpoint.clone()
    }
}

fn held_at_epoch_three() -> v1::GetSiteStatusResponse {
    v1::GetSiteStatusResponse {
        site: "site-1".to_string(),
        attached: true,
        epoch: 3,
        ttl_seconds: 30,
        renewed_seconds_ago: Some(4),
        ..v1::GetSiteStatusResponse::default()
    }
}

fn fake() -> Fake {
    Fake {
        status: held_at_epoch_three(),
        taken: Ok(v1::TakeOverStationResponse {
            epoch: 4,
            ended_epoch: Some(3),
            duplicate: false,
            attached: true,
        }),
        endpoint: Some(Endpoint::Listening {
            host: "127.0.0.1".to_string(),
            port: 41234,
        }),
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

/// `station status` says the epoch that holds the site, when its holder last renewed, and what
/// answers at the address it published, in words.
#[test]
fn test_status_says_who_holds_the_site_and_whether_it_answers() {
    let (result, out) = go(&fake(), &["station", "status"], Some(Format::Text));
    assert_eq!(result.unwrap(), Exit::OK);
    assert!(out.contains("epoch 3"), "{out}");
    assert!(out.contains("renewed 4 s ago"), "{out}");
    assert!(out.contains("listening at 127.0.0.1:41234"), "{out}");
}

/// A site nothing attached to says so, and an address nothing answers at says it is stale: the
/// record and the probe are two things and are said apart.
#[test]
fn test_status_says_an_unattached_site_and_a_stale_address_apart() {
    let mut uses = fake();
    uses.status = v1::GetSiteStatusResponse {
        site: "site-1".to_string(),
        ..v1::GetSiteStatusResponse::default()
    };
    uses.endpoint = Some(Endpoint::Stale {
        host: "127.0.0.1".to_string(),
        port: 9,
    });
    let (_, out) = go(&uses, &["station", "status"], Some(Format::Text));
    assert!(out.contains("no station holds it"), "{out}");
    assert!(out.contains("nothing answers at 127.0.0.1:9"), "{out}");
}

/// A holder the daemon has not heard is said silent, and one it never heard since it started is
/// said so rather than given a time.
#[test]
fn test_status_says_a_silent_holder_and_one_not_heard_since_the_daemon_started() {
    let mut uses = fake();
    uses.status.silent = true;
    uses.status.renewed_seconds_ago = None;
    let (_, out) = go(&uses, &["station", "status"], Some(Format::Text));
    assert!(out.contains("silent"), "{out}");
    assert!(out.contains("not heard since the daemon started"), "{out}");
}

/// In JSON the answer is the daemon's record and the probe beside it, each a field of one document.
#[test]
fn test_status_in_json_holds_the_daemons_record_and_the_probe() {
    let (result, out) = go(&fake(), &["station", "status"], Some(Format::Json));
    assert_eq!(result.unwrap(), Exit::OK);
    let document: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(document["type"], "ctxloom.cli.v1.StationStatus");
    let value = &document["value"];
    assert_eq!(value["epoch"], 3);
    assert_eq!(value["attached"], true);
    assert_eq!(value["endpoint"]["state"], "listening");
    assert_eq!(value["endpoint"]["port"], 41234);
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

/// `station takeover` asks the daemon with the flag as given, and says the epoch it attached at and
/// the holder it ended.
#[test]
fn test_takeover_asks_the_daemon_and_says_the_new_epoch_and_the_ended_holder() {
    let uses = fake();
    let (result, out) = go(
        &uses,
        &["station", "takeover", "--even-if-live"],
        Some(Format::Text),
    );
    assert_eq!(result.unwrap(), Exit::OK);
    assert_eq!(*uses.asked.borrow(), ["take-over None true"]);
    assert!(out.contains("epoch 4"), "{out}");
    assert!(out.contains("epoch 3"), "{out}");
}

/// A request that took effect before is answered with the site as it is now, in words that say
/// it was seen before and what the site is: held at an epoch, or no longer held.
#[test]
fn test_a_takeover_seen_before_says_the_site_as_it_is_now() {
    let mut uses = fake();
    uses.taken = Ok(v1::TakeOverStationResponse {
        epoch: 3,
        ended_epoch: None,
        duplicate: true,
        attached: true,
    });
    let (result, out) = go(&uses, &["station", "takeover"], Some(Format::Text));
    assert_eq!(result.unwrap(), Exit::OK);
    assert!(out.contains("seen before"), "{out}");
    assert!(out.contains("held at epoch 3"), "{out}");
    uses.taken = Ok(v1::TakeOverStationResponse {
        epoch: 3,
        ended_epoch: None,
        duplicate: true,
        attached: false,
    });
    let (_, out) = go(&uses, &["station", "takeover"], Some(Format::Text));
    assert!(out.contains("no station holds the site now"), "{out}");
}

/// The daemon's refusal (a holder that still renews) is the command's failure, in the daemon's own code, so
/// its fix line is said.
#[test]
fn test_a_refused_takeover_fails_in_the_daemons_own_code() {
    let mut uses = fake();
    uses.taken = Err("station-held");
    let (result, out) = go(&uses, &["station", "takeover"], None);
    let failure = result.unwrap_err();
    assert_eq!(failure.cause.code(), "station-held");
    assert_eq!(failure.exit, Exit::REFUSED);
    assert!(out.is_empty(), "nothing said: {out}");
}

/// `--even-if-live` is takeover's alone: `status` does not know it.
#[test]
fn test_even_if_live_is_a_takeover_flag_and_status_rejects_it() {
    let refused = clap::Command::new("ctxloom")
        .subcommands(commands::nouns())
        .try_get_matches_from(["ctxloom", "station", "status", "--even-if-live"]);
    assert_eq!(
        refused.unwrap_err().kind(),
        clap::error::ErrorKind::UnknownArgument
    );
}

/// The bare noun prints help naming both verbs, which is prose: a machine-readable format asked of it is refused.
#[test]
fn test_the_bare_noun_prints_help_naming_its_verbs() {
    let (result, out) = go(&fake(), &["station"], Some(Format::Text));
    assert_eq!(result.unwrap(), Exit::OK);
    for verb in ["status", "takeover"] {
        assert!(out.contains(verb), "{verb} in {out}");
    }
    let (refused, _) = go(&fake(), &["station"], Some(Format::Json));
    assert_eq!(
        refused.unwrap_err().cause.code(),
        "station-cli-help-not-payload"
    );
}
