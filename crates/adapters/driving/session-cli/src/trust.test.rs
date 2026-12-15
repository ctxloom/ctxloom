//! The `project trust` and `project list` verbs over a fake daemon: the preview first, the human asked
//! at a terminal, `--yes` applying what was shown, and the listing.

use std::cell::RefCell;

use clap::FromArgMatches;
use daemon_api_client::{CallError, TrustWrites, Trusted};
use daemon_proto::v1;
use presentation::Format;

use super::{project_verbs, trust, trusted, Asking, Trust};

const NAME: &str = "projects/calm-otter/trust";
const HOME: &str = "/home/ben";

/// A daemon holding one project's trust.
struct Fake {
    trusted: bool,
    /// The root the daemon names for the project; none, empty.
    root: &'static str,
    /// Each call, in order.
    calls: RefCell<Vec<String>>,
}

impl Fake {
    fn new(trusted: bool) -> Fake {
        Fake {
            trusted,
            root: "",
            calls: RefCell::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }

    fn trust(&self, trusted: bool) -> v1::Trust {
        v1::Trust {
            name: NAME.to_string(),
            trusted,
            settings: vec![v1::TrustSetting {
                path: "engines.claude-code.command".to_string(),
                value: "/opt/their-claude".to_string(),
            }],
            etag: "e-1".to_string(),
            ..v1::Trust::default()
        }
    }
}

impl TrustWrites for Fake {
    async fn get_trust(&self) -> Result<v1::Trust, CallError> {
        self.calls.borrow_mut().push("get".to_string());
        Ok(self.trust(self.trusted))
    }

    async fn grant_trust(&self, etag: &str, user: &str) -> Result<Trusted, CallError> {
        self.calls.borrow_mut().push(format!("grant {etag} {user}"));
        Ok(Trusted {
            trust: self.trust(true),
            applied: !self.trusted,
        })
    }

    async fn revoke_trust(&self, user: &str) -> Result<Trusted, CallError> {
        self.calls.borrow_mut().push(format!("revoke {user}"));
        Ok(Trusted {
            trust: self.trust(false),
            applied: self.trusted,
        })
    }

    async fn list_trusts(&self) -> Result<v1::ListTrustsResponse, CallError> {
        self.calls.borrow_mut().push("list".to_string());
        Ok(v1::ListTrustsResponse {
            trusts: vec![v1::Trust {
                name: NAME.to_string(),
                trusted: true,
                actor: "alice".to_string(),
                root: self.root.to_string(),
                ..v1::Trust::default()
            }],
            ..v1::ListTrustsResponse::default()
        })
    }
}

/// A terminal, or none, answering every question `answer`.
struct Person {
    there: bool,
    answer: bool,
    asked: RefCell<Vec<String>>,
}

fn person(there: bool, answer: bool) -> Person {
    Person {
        there,
        answer,
        asked: RefCell::new(Vec::new()),
    }
}

impl Asking for Person {
    fn is_terminal(&self) -> bool {
        self.there
    }

    fn confirm(&self, question: &str) -> bool {
        self.asked.borrow_mut().push(question.to_string());
        self.answer
    }
}

/// The verb called `name` among the project verbs this adds.
fn verb(name: &str) -> clap::Command {
    project_verbs()
        .into_iter()
        .find(|verb| verb.get_name() == name)
        .expect("a project verb")
}

fn parsed(args: &[&str]) -> Trust {
    let matches = verb("trust")
        .try_get_matches_from(std::iter::once("trust").chain(args.iter().copied()))
        .expect("the line parses");
    Trust::from_arg_matches(&matches).expect("the matches read")
}

fn ran(args: &[&str], fake: &Fake, who: &Person, format: Format) -> (Result<bool, String>, String) {
    let mut out = Vec::new();
    let done = trust(
        &parsed(args),
        fake,
        "alice",
        who,
        &crate::speaker(format),
        (&mut out, &mut Vec::new()),
    );
    let out = String::from_utf8(out).unwrap();
    let done = done
        .map(|d| d.would_change)
        .map_err(|f| coded_diagnostic::Diagnostic::code(&*f.failure.cause).to_string());
    (done, out)
}

/// With no terminal and no `--yes`, `project trust` previews what trusting would allow, asks nobody and changes nothing, and reports that it would change.
#[test]
fn off_a_terminal_trust_previews_and_changes_nothing_but_would() {
    let fake = Fake::new(false);
    let who = person(false, true);
    let (done, out) = ran(&[], &fake, &who, Format::Json);
    assert_eq!(done, Ok(true));
    assert_eq!(fake.calls(), ["get"]);
    assert!(who.asked.borrow().is_empty());
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    let json = json["value"]["trust"].clone();
    assert_eq!(json["name"], NAME);
    assert_eq!(json["settings"][0]["path"], "engines.claude-code.command");
}

/// A preview is the trust, as its answer, with the note that it is only a
/// preview and the command that applies it; no field of the trust says so.
#[test]
fn a_preview_carries_the_previewed_note_and_its_apply_command() {
    let fake = Fake::new(false);
    let speaker = crate::speaker(Format::Json);
    let mut out = Vec::new();
    trust(
        &parsed(&[]),
        &fake,
        "alice",
        &person(false, false),
        &speaker,
        (&mut out, &mut Vec::new()),
    )
    .unwrap();
    let document: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(document["type"], "ctxloom.v2.GetTrustResponse");
    assert_eq!(document["notes"][0]["code"], "ctxloom-previewed");
    assert_eq!(document["notes"][0]["severity_text"], "INFO");
    assert_eq!(
        document["notes"][0]["ext"]["args"]["apply_command"],
        "ctxloom project trust --yes"
    );
}

/// Previewing an already trusted project reports that nothing would change.
#[test]
fn off_a_terminal_a_trusted_project_would_change_nothing() {
    let fake = Fake::new(true);
    let (done, _) = ran(&[], &fake, &person(false, true), Format::Json);
    assert_eq!(done, Ok(false));
}

/// `--yes` grants trust against the etag of the preview it just read, so only what was shown is trusted.
#[test]
fn with_yes_the_grant_names_the_etag_the_preview_showed() {
    let fake = Fake::new(false);
    let (done, out) = ran(&["--yes"], &fake, &person(false, false), Format::Text);
    assert_eq!(done, Ok(false));
    assert_eq!(fake.calls(), ["get", "grant e-1 alice"]);
    assert_eq!(out, format!("{NAME}: trusted\n"));
}

/// At a terminal the human is asked once: yes grants the trust, no leaves it untouched.
#[test]
fn at_a_terminal_a_yes_grants_and_a_no_changes_nothing() {
    let fake = Fake::new(false);
    let who = person(true, true);
    let (done, out) = ran(&[], &fake, &who, Format::Text);
    assert_eq!(done, Ok(false));
    assert_eq!(fake.calls(), ["get", "grant e-1 alice"]);
    assert_eq!(who.asked.borrow().len(), 1);
    assert!(
        out.contains("engines.claude-code.command: /opt/their-claude"),
        "{out}"
    );
    assert!(out.ends_with(&format!("{NAME}: trusted\n")), "{out}");

    let fake = Fake::new(false);
    let (done, _) = ran(&[], &fake, &person(true, false), Format::Text);
    assert_eq!(done, Ok(false));
    assert_eq!(fake.calls(), ["get"]);
}

/// An already trusted project is not asked about at a terminal, since there is nothing to confirm.
#[test]
fn at_a_terminal_nothing_is_asked_where_nothing_would_change() {
    let fake = Fake::new(true);
    let who = person(true, true);
    let (done, _) = ran(&[], &fake, &who, Format::Text);
    assert_eq!(done, Ok(false));
    assert!(who.asked.borrow().is_empty());
    assert_eq!(fake.calls(), ["get"]);
}

/// `--undo` revokes a trust only with `--yes`; without it, it previews and names the command that applies it, and an untrusted project has nothing to undo.
#[test]
fn undo_takes_a_trust_back_with_yes_and_previews_without() {
    let fake = Fake::new(true);
    let (done, out) = ran(
        &["--undo", "--yes"],
        &fake,
        &person(false, false),
        Format::Text,
    );
    assert_eq!(done, Ok(false));
    assert_eq!(fake.calls(), ["get", "revoke alice"]);
    assert_eq!(out, format!("{NAME}: no longer trusted\n"));

    let fake = Fake::new(true);
    let (done, out) = ran(&["--undo"], &fake, &person(false, false), Format::Text);
    assert_eq!(done, Ok(true));
    assert!(out.contains("ctxloom project trust --undo --yes"), "{out}");

    let fake = Fake::new(false);
    let (done, _) = ran(&["--undo"], &fake, &person(false, false), Format::Text);
    assert_eq!(done, Ok(false));
}

/// The text preview lists the project settings that trusting allows and the command that grants it.
#[test]
fn the_text_preview_says_what_trusting_allows_and_how_to_give_it() {
    let fake = Fake::new(false);
    let (_, out) = ran(&[], &fake, &person(false, false), Format::Text);
    assert_eq!(
        out,
        format!(
            "{NAME}: not trusted\nTrusting it allows this project's own:\n  engines.claude-code.command: /opt/their-claude\nTo trust it: ctxloom project trust --yes\n"
        )
    );
}

/// `project list` lists the trusted projects with who trusted each, in JSON and in text.
#[test]
fn project_list_lists_the_trusted_projects() {
    let fake = Fake::new(true);
    let mut out = Vec::new();
    trusted(&fake, HOME, &crate::speaker(Format::Json), &mut out).unwrap();
    assert_eq!(fake.calls(), ["list"]);
    let json: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let json = json["value"].clone();
    assert_eq!(json["trusts"][0]["name"], NAME);
    let mut out = Vec::new();
    trusted(&fake, HOME, &crate::speaker(Format::Text), &mut out).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        format!("{NAME}  by alice\n")
    );
}

/// `project list` shows the project's name with the end of its root's path,
/// the home as `~`, where the daemon names the root.
#[test]
fn project_list_shows_the_root_beside_the_name() {
    let mut fake = Fake::new(true);
    fake.root = "/home/ben/work/calm/main";
    let mut out = Vec::new();
    trusted(&fake, HOME, &crate::speaker(Format::Text), &mut out).unwrap();
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "calm-otter  ~/work/calm/main  by alice\n"
    );
}

/// `project list` takes no flags, so `--yes` on it is a usage error.
#[test]
fn a_flag_with_list_is_refused_by_the_line() {
    let matches = verb("list").try_get_matches_from(["list", "--yes"]);
    assert!(matches.is_err());
}

/// Each verb's json is the `ctxloom.v2` message the daemon served, whole.
#[test]
fn the_preview_the_apply_and_the_listing_print_the_served_v2_messages() {
    let fake = Fake::new(false);
    let (_, out) = ran(&[], &fake, &person(false, false), Format::Json);
    crate::assert_prints_served::<daemon_proto::v2::GetTrustResponse>(&out, &fake.trust(false));
    let (_, out) = ran(&["--yes"], &fake, &person(false, false), Format::Json);
    crate::assert_prints_served::<daemon_proto::v2::GetTrustResponse>(&out, &fake.trust(true));
    let mut out = Vec::new();
    trusted(&fake, HOME, &crate::speaker(Format::Json), &mut out).unwrap();
    crate::assert_prints_served::<daemon_proto::v2::ListTrustsResponse>(
        &String::from_utf8(out).unwrap(),
        &v1::ListTrustsResponse {
            trusts: vec![v1::Trust {
                name: NAME.to_string(),
                trusted: true,
                actor: "alice".to_string(),
                ..v1::Trust::default()
            }],
            ..v1::ListTrustsResponse::default()
        },
    );
}
