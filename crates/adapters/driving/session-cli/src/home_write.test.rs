//! The `home-write` noun over a fake daemon: the set listed in text and as
//! JSON, an entry disabled and enabled, and the line's shape.

use std::cell::RefCell;

use daemon_api_client::{CallError, HomeWrites};
use daemon_proto::v1;
use presentation::Format;

use super::{home_write, noun, verb_of, HomeWriteVerb};

/// A daemon holding the one-entry set, which `disabled` narrows.
struct Fake {
    disabled: bool,
    calls: RefCell<Vec<String>>,
}

impl HomeWrites for Fake {
    async fn list_home_writes(&self) -> Result<v1::ListHomeWritesResponse, CallError> {
        self.calls.borrow_mut().push("list".to_string());
        Ok(v1::ListHomeWritesResponse {
            home_writes: vec![v1::HomeWrite {
                name: "distill-target".to_string(),
                ops: vec!["replace-file".to_string()],
                max_changes: 1,
                disabled: self.disabled,
            }],
        })
    }

    async fn update_home_write(
        &self,
        entry: &str,
        disabled: bool,
    ) -> Result<v1::UpdateHomeWriteResponse, CallError> {
        self.calls
            .borrow_mut()
            .push(format!("update {entry} {disabled}"));
        Ok(v1::UpdateHomeWriteResponse {
            entry: entry.to_string(),
            disabled,
        })
    }
}

fn parsed(args: &[&str]) -> HomeWriteVerb {
    let matches = noun()
        .try_get_matches_from(std::iter::once("home-write").chain(args.iter().copied()))
        .expect("the line parses");
    verb_of(&matches)
}

fn ran(args: &[&str], fake: &Fake, format: Format) -> String {
    let mut out = Vec::new();
    home_write(&parsed(args), fake, &crate::speaker(format), &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

fn fake(disabled: bool) -> Fake {
    Fake {
        disabled,
        calls: RefCell::new(Vec::new()),
    }
}

/// The bare noun and `list` both list the set.
#[test]
fn the_bare_noun_lists() {
    assert_eq!(parsed(&[]), HomeWriteVerb::List);
    assert_eq!(parsed(&["list"]), HomeWriteVerb::List);
}

/// `disable` and `enable` each take the entry they name.
#[test]
fn disable_and_enable_name_an_entry() {
    assert_eq!(
        parsed(&["disable", "distill-target"]),
        HomeWriteVerb::Disable("distill-target".to_string())
    );
    assert_eq!(
        parsed(&["enable", "distill-target"]),
        HomeWriteVerb::Enable("distill-target".to_string())
    );
}

/// `disable` and `enable` without an entry do not parse.
#[test]
fn an_update_without_an_entry_does_not_parse() {
    assert!(noun()
        .try_get_matches_from(["home-write", "disable"])
        .is_err());
}

/// The listing says each entry's ops, its limit and whether it is enabled.
#[test]
fn the_listing_says_enabled_or_disabled() {
    assert_eq!(
        ran(&["list"], &fake(false), Format::Text),
        "distill-target  replace-file  limit 1 per run  enabled\n"
    );
    assert_eq!(
        ran(&[], &fake(true), Format::Text),
        "distill-target  replace-file  limit 1 per run  disabled\n"
    );
}

/// The listing as JSON is the daemon's answer whole.
#[test]
fn the_listing_as_json_is_the_daemons_answer() {
    let out = ran(&["list"], &fake(true), Format::Json);
    let document: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(document["type"], "ctxloom.v2.ListHomeWritesResponse");
    let entry = &document["value"]["home_writes"][0];
    assert_eq!(entry["name"], "distill-target");
    assert_eq!(entry["disabled"], true);
    assert_eq!(entry["max_changes"], 1);
}

/// `disable` sends the narrowing and says where the entry stands; `enable` the widening.
#[test]
fn disable_and_enable_send_the_update_and_say_where_the_entry_stands() {
    let daemon = fake(false);
    assert_eq!(
        ran(&["disable", "distill-target"], &daemon, Format::Text),
        "distill-target: disabled, for runs enqueued from now on\n"
    );
    assert_eq!(
        ran(&["enable", "distill-target"], &daemon, Format::Text),
        "distill-target: enabled\n"
    );
    assert_eq!(
        *daemon.calls.borrow(),
        ["update distill-target true", "update distill-target false"]
    );
}

/// An update as JSON is the daemon's answer.
#[test]
fn an_update_as_json_is_the_daemons_answer() {
    let out = ran(&["disable", "distill-target"], &fake(false), Format::Json);
    let document: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(document["type"], "ctxloom.v2.UpdateHomeWriteResponse");
    assert_eq!(document["value"]["entry"], "distill-target");
    assert_eq!(document["value"]["disabled"], true);
}
