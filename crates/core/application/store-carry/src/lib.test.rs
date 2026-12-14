//! The rewrite on records as the old build exported them.

use coded_diagnostic::Diagnostic as _;
use serde_json::{json, Value};

use super::{diagnostic_samples, retype, retyped, RewriteError, EN_US};

const URL: &str = "type.googleapis.com/";

/// A page record of the export, its event the expanded `Any` `event`.
fn page(event: Value) -> Value {
    json!({"page": {
        "cover": {"domain": "sessions", "root": "AAAAAAAAAAAAAAAAAAAAAA=="},
        "page": {"event": event, "sequence": "3"}
    }})
}

fn event_of(record: &Value) -> &Value {
    &record["page"]["page"]["event"]
}

fn sent(delivery: &str, face: &str) -> Value {
    json!({
        "@type": format!("{URL}ctxloom.sessions.v1.MessageSent"),
        "messageId": "m1",
        "delivery": delivery,
        "text": "the tests pass",
        "face": face,
        "run": 2,
    })
}

/// A message sent is retyped to the frozen v0 name, and its enums, which the frozen type holds as
/// numbers, are written as the numbers of the names the export wrote; the rest is untouched.
#[test]
fn test_a_message_sent_is_retyped_to_the_v0_name_and_its_enums_become_numbers() {
    let retyped = retype(&page(sent("DELIVERY_STEER", "FACE_DRIVEN"))).unwrap();
    assert_eq!(
        event_of(&retyped),
        &json!({
            "@type": format!("{URL}ctxloom.sessions.v0.MessageSent"),
            "messageId": "m1",
            "delivery": 3,
            "text": "the tests pass",
            "face": 2,
            "run": 2,
        })
    );
    assert_eq!(retyped["page"]["cover"], page(json!({}))["page"]["cover"]);
    assert_eq!(retyped["page"]["page"]["sequence"], "3");
}

/// The retired inform, which no current enum names, is the number 1 the old shape held.
#[test]
fn test_the_retired_inform_is_the_number_it_was() {
    let retyped = retype(&page(sent("DELIVERY_INFORM", "FACE_UNSPECIFIED"))).unwrap();
    assert_eq!(event_of(&retyped)["delivery"], 1);
    assert_eq!(event_of(&retyped)["face"], 0);
}

/// A number the export wrote (a value no descriptor named) stays the number.
#[test]
fn test_an_enum_the_export_wrote_as_a_number_stays_that_number() {
    let retyped = retype(&page(sent_numbers(1, 2))).unwrap();
    assert_eq!(
        (
            event_of(&retyped)["delivery"].clone(),
            event_of(&retyped)["face"].clone()
        ),
        (json!(1), json!(2))
    );
}

fn sent_numbers(delivery: i32, face: i32) -> Value {
    let mut event = sent("x", "y");
    event["delivery"] = json!(delivery);
    event["face"] = json!(face);
    event
}

/// A title failure's kind and a mint's origin become numbers likewise.
#[test]
fn test_title_failed_kind_and_session_minted_origin_become_numbers() {
    let failed = retype(&page(json!({
        "@type": format!("{URL}ctxloom.sessions.v1.TitleFailed"),
        "retitle": "r1",
        "kind": "TITLE_FAILURE_KIND_RETRYABLE",
        "attempt": 2,
    })))
    .unwrap();
    assert_eq!(
        event_of(&failed),
        &json!({
            "@type": format!("{URL}ctxloom.sessions.v0.TitleFailed"),
            "retitle": "r1",
            "kind": 1,
            "attempt": 2,
        })
    );
    let minted = retype(&page(json!({
        "@type": format!("{URL}ctxloom.sessions.v1.SessionMinted"),
        "harp": "amber-swift-owl",
        "origin": "ORIGIN_AGENT",
    })))
    .unwrap();
    assert_eq!(
        event_of(&minted),
        &json!({
            "@type": format!("{URL}ctxloom.sessions.v0.SessionMinted"),
            "harp": "amber-swift-owl",
            "origin": 2,
        })
    );
}

/// A library observation is retyped, and what the old shape carried (its field 9, the bytes of
/// each changed file) is kept for the step that drops it.
#[test]
fn test_a_tree_observed_is_retyped_and_its_contents_are_kept() {
    let observed = json!({
        "@type": format!("{URL}ctxloom.library.v1.TreeObserved"),
        "name": "projects/p/checkouts/c/library",
        "changes": [{"path": "a.md", "status": "CHANGE_STATUS_ADDED"}],
        "contents": [{"path": "a.md", "content": "aGk="}],
    });
    let retyped = retype(&page(observed.clone())).unwrap();
    let mut expected = observed;
    expected["@type"] = json!(format!("{URL}ctxloom.library.v0.TreeObserved"));
    assert_eq!(event_of(&retyped), &expected);
}

/// Every other type comes back equal, as does every record that is no page.
#[test]
fn test_every_other_type_comes_back_equal() {
    let records = [
        json!({"header": {"format": "angzarr-store-jsonl", "ledger": [1, 2, 3]}}),
        page(json!({"@type": format!("{URL}ctxloom.sessions.v1.SessionClosed"), "cause": "close"})),
        page(
            json!({"@type": format!("{URL}ctxloom.runs.v1.RunEnded"), "cause": "END_CAUSE_STOPPED"}),
        ),
        json!({"end": {"records": "4", "streams": []}}),
    ];
    for record in records {
        assert_eq!(retype(&record).unwrap(), record);
    }
}

/// An `Any` of an old shape is found wherever the record holds it: a snapshot's state, a dead
/// letter's payload.
#[test]
fn test_an_any_inside_a_dead_letter_or_a_snapshot_is_retyped_too() {
    let record = json!({"deadLetter": {
        "letter": {"rejectedEvents": {"pages": [{"event": sent("DELIVERY_WAKE", "FACE_TERMINAL")}]}}
    }});
    let retyped = retype(&record).unwrap();
    let event = &retyped["deadLetter"]["letter"]["rejectedEvents"]["pages"][0]["event"];
    assert_eq!(
        event["@type"],
        format!("{URL}ctxloom.sessions.v0.MessageSent")
    );
    assert_eq!(
        (event["delivery"].clone(), event["face"].clone()),
        (json!(2), json!(1))
    );
}

/// What is already of a frozen type is left as it is: retyping is idempotent.
#[test]
fn test_retyping_a_v0_page_changes_nothing() {
    let once = retype(&page(sent("DELIVERY_STEER", "FACE_DRIVEN"))).unwrap();
    assert_eq!(retype(&once).unwrap(), once);
}

/// The URL's prefix is kept as written, and a type name with none is retyped too.
#[test]
fn test_the_type_url_keeps_its_prefix() {
    let bare = json!({"@type": "ctxloom.sessions.v1.TitleFailed", "kind": "TITLE_FAILURE_KIND_NEEDS_CHANGE"});
    let retyped = retype(&bare).unwrap();
    assert_eq!(retyped["@type"], "ctxloom.sessions.v0.TitleFailed");
    assert_eq!(retyped["kind"], 2);
}

/// A name no build has known is refused, naming the message, the field and the name: the number
/// the frozen type holds cannot be told, so the carry stops rather than guess.
#[test]
fn test_an_enum_name_that_names_no_value_is_refused() {
    let refused = retype(&page(sent("DELIVERY_UNHEARD_OF", "FACE_DRIVEN"))).unwrap_err();
    assert_eq!(
        refused,
        RewriteError::UnknownEnum {
            message: "ctxloom.sessions.v1.MessageSent".to_string(),
            field: "delivery".to_string(),
            name: "DELIVERY_UNHEARD_OF".to_string(),
        }
    );
    assert_eq!(refused.code(), "store-carry-unknown-enum");
}

/// Every name of every current enum the frozen types hold as a number is the number the enum has.
#[test]
fn test_every_name_of_the_current_enums_is_its_number() {
    use sessions_proto::v1::{Delivery, Face, Origin, TitleFailureKind};
    let delivery = |name: &str| {
        retype(&json!({"@type": "ctxloom.sessions.v1.MessageSent", "delivery": name})).unwrap()
            ["delivery"]
            .clone()
    };
    for value in [
        Delivery::Unspecified,
        Delivery::Wake,
        Delivery::Steer,
        Delivery::Interrupt,
        Delivery::Urgent,
    ] {
        assert_eq!(delivery(value.as_str_name()), json!(i32::from(value)));
    }
    let face = |name: &str| {
        retype(&json!({"@type": "ctxloom.sessions.v1.MessageSent", "face": name})).unwrap()["face"]
            .clone()
    };
    for value in [Face::Unspecified, Face::Terminal, Face::Driven] {
        assert_eq!(face(value.as_str_name()), json!(i32::from(value)));
    }
    let kind = |name: &str| {
        retype(&json!({"@type": "ctxloom.sessions.v1.TitleFailed", "kind": name})).unwrap()["kind"]
            .clone()
    };
    for value in [
        TitleFailureKind::Unspecified,
        TitleFailureKind::Retryable,
        TitleFailureKind::NeedsChange,
    ] {
        assert_eq!(kind(value.as_str_name()), json!(i32::from(value)));
    }
    let origin = |name: &str| {
        retype(&json!({"@type": "ctxloom.sessions.v1.SessionMinted", "origin": name})).unwrap()
            ["origin"]
            .clone()
    };
    for value in [
        Origin::Unspecified,
        Origin::Session,
        Origin::Agent,
        Origin::Oneshot,
    ] {
        assert_eq!(origin(value.as_str_name()), json!(i32::from(value)));
    }
}

/// What is retyped, as the upcasters and the packages name it: each frozen name is `v0` of the
/// current `v1`, and each event that was once recorded in another package is in its package now.
#[test]
fn test_the_retyped_types_are_the_ones_the_upcasters_take_and_the_packages_now_hold() {
    assert_eq!(
        retyped(),
        [
            (
                "ctxloom.sessions.v1.MessageSent",
                "ctxloom.sessions.v0.MessageSent"
            ),
            (
                "ctxloom.sessions.v1.TitleFailed",
                "ctxloom.sessions.v0.TitleFailed"
            ),
            (
                "ctxloom.sessions.v1.SessionMinted",
                "ctxloom.sessions.v0.SessionMinted"
            ),
            (
                "ctxloom.library.v1.TreeObserved",
                "ctxloom.library.v0.TreeObserved"
            ),
            (
                "ctxloom.sessions.v1.ProjectNamed",
                "ctxloom.projects.v1.ProjectNamed"
            ),
            (
                "ctxloom.sessions.v1.ProjectNameClaimed",
                "ctxloom.projects.v1.ProjectNameClaimed"
            ),
            (
                "ctxloom.sessions.v1.PromptSubmitted",
                "ctxloom.runs.v1.PromptSubmitted"
            ),
        ]
    );
}

/// The project events an old store holds under the sessions package (the type URL kept verbatim,
/// with its empty authority) are in the projects package, and nothing else of them changes.
#[test]
fn test_the_project_events_of_the_old_sessions_package_move_to_the_projects_package() {
    let named =
        json!({"@type": "/ctxloom.sessions.v1.ProjectNamed", "projectId": "p", "harp": "h"});
    let claimed = json!({
        "@type": "/ctxloom.sessions.v1.ProjectNameClaimed",
        "harp": "h",
        "projectId": "p",
    });
    let moved = retype(&page(named)).unwrap();
    assert_eq!(
        event_of(&moved),
        &json!({"@type": "/ctxloom.projects.v1.ProjectNamed", "projectId": "p", "harp": "h"})
    );
    let moved = retype(&page(claimed)).unwrap();
    assert_eq!(
        event_of(&moved),
        &json!({
            "@type": "/ctxloom.projects.v1.ProjectNameClaimed",
            "harp": "h",
            "projectId": "p",
        })
    );
}

/// A prompt a session's stream once held under the sessions package is the runs package's now.
#[test]
fn test_a_prompt_submitted_of_the_old_sessions_package_moves_to_the_runs_package() {
    let prompt = json!({
        "@type": "/ctxloom.sessions.v1.PromptSubmitted",
        "promptId": "seed",
        "prompt": "Seeded prompt.",
    });
    let moved = retype(&page(prompt)).unwrap();
    assert_eq!(
        event_of(&moved),
        &json!({
            "@type": "/ctxloom.runs.v1.PromptSubmitted",
            "promptId": "seed",
            "prompt": "Seeded prompt.",
        })
    );
}

/// A type already in its new package is untouched, and so is a move's own result.
#[test]
fn test_a_type_already_in_its_new_package_is_untouched() {
    for url in [
        "/ctxloom.projects.v1.ProjectNamed",
        "type.googleapis.com/ctxloom.runs.v1.PromptSubmitted",
    ] {
        let record = page(json!({"@type": url, "harp": "h"}));
        assert_eq!(retype(&record).unwrap(), record);
    }
}

/// Every error code has an en-US message using exactly its args, and every catalog message
/// belongs to an error.
#[test]
fn test_every_error_has_a_message_that_uses_exactly_its_args() {
    let (name, catalog) = EN_US;
    assert_eq!(name, "store-carry");
    for sample in diagnostic_samples() {
        let code = sample.code();
        assert!(code.starts_with("store-carry-"), "{code} is prefixed");
        let line = catalog
            .lines()
            .find(|l| l.starts_with(&format!("{code} =")))
            .unwrap_or_else(|| panic!("{code} has no message"));
        let mut args: Vec<&str> = sample.args().into_iter().map(|(n, _)| n).collect();
        args.sort_unstable();
        let mut used: Vec<&str> = line
            .split('$')
            .skip(1)
            .map(|rest| {
                rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                    .next()
                    .unwrap()
            })
            .collect();
        used.sort_unstable();
        used.dedup();
        assert_eq!(args, used, "{code} uses exactly its args");
    }
    let codes: Vec<String> = diagnostic_samples()
        .iter()
        .map(|s| s.code().to_string())
        .collect();
    for line in catalog
        .lines()
        .filter(|l| l.contains(" = ") && !l.starts_with('#'))
    {
        let id = line.split(" = ").next().unwrap();
        assert!(codes.iter().any(|c| c == id), "{id} has no sample");
    }
}
