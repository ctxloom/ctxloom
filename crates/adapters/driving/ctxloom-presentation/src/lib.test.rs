//! The speaker's two forms: words under text, one document under json.

use cli_support::Exit;
use coded_diagnostic::Report;
use serde_json::{json, Value};

use super::*;

/// The catalog the tests speak from: the note a preview carries, and a
/// refusal's words.
fn catalog() -> Catalog {
    let refusals: presentation::Source = ("refusal", "refusal-refused = refused\n");
    Catalog::en_us(&[crate::EN_US, refusals, cli_support::EN_US]).expect("a catalog")
}

schema!(Counted = "ctxloom.cli.v1.Counted");

#[derive(Serialize)]
struct Count {
    n: u32,
}

fn document(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).expect("one JSON document")
}

/// Under JSON the answer is one envelope document holding the value and its notes, with nothing on the error stream.
#[test]
fn test_json_answers_with_one_document_holding_the_value_and_its_notes() {
    let catalog = catalog();
    let speaker = Speaker::new(Format::Json, &catalog);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    speaker.previewed("ctxloom do it --yes", &mut err);
    speaker
        .document::<Counted, _>(&mut out, &Count { n: 3 }, |_| {
            unreachable!("json says no words")
        })
        .expect("written");
    let doc = document(&out);
    assert_eq!(doc["tidemark"], 1);
    assert_eq!(doc["source"], "ctxloom");
    assert_eq!(doc["type"], "ctxloom.cli.v1.Counted");
    assert_eq!(doc["value"], json!({"n": 3}));
    assert_eq!(doc["notes"][0]["code"], PREVIEWED);
    assert_eq!(doc["notes"][0]["severity_text"], "INFO");
    assert_eq!(
        doc["notes"][0]["ext"]["args"]["apply_command"],
        "ctxloom do it --yes"
    );
    assert!(doc["error"].is_null());
    assert!(err.is_empty(), "nothing on the error stream under json");
}

/// Under JSON, no notes are written as an empty list rather than omitted.
#[test]
fn test_json_with_no_notes_prints_an_empty_list() {
    let catalog = catalog();
    let speaker = Speaker::new(Format::Json, &catalog);
    let mut out = Vec::new();
    speaker
        .document::<Counted, _>(&mut out, &Count { n: 0 }, |_| Ok(()))
        .expect("written");
    assert_eq!(document(&out)["notes"], json!([]));
}

/// Under JSON a failure is the document's error with no value or type, and nothing goes to the error stream.
#[test]
fn test_json_failure_is_the_error_of_the_document_with_no_value() {
    let catalog = catalog();
    let speaker = Speaker::new(Format::Json, &catalog);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let failure = Failure::new(Report::new("refusal-refused"), Exit::REFUSED);
    speaker.failed(&failure, &mut err);
    speaker.close(&mut out).expect("written");
    let doc = document(&out);
    assert!(doc["value"].is_null());
    assert!(doc["type"].is_null());
    assert_eq!(doc["error"]["code"], "refusal-refused");
    assert_eq!(doc["error"]["severity_text"], "ERROR");
    assert!(err.is_empty());
}

/// Under text the answer is the command's words on stdout and its notes go to the error stream.
#[test]
fn test_text_answers_with_its_words_and_says_its_notes_on_the_error_stream() {
    let catalog = catalog();
    let speaker = Speaker::new(Format::Text, &catalog);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    speaker.previewed("ctxloom do it --yes", &mut err);
    speaker
        .document::<Counted, _>(&mut out, &Count { n: 3 }, |out| writeln!(out, "three"))
        .expect("written");
    speaker.close(&mut out).expect("closed");
    assert_eq!(String::from_utf8(out).expect("utf-8"), "three\n");
    let said = String::from_utf8(err).expect("utf-8");
    assert!(said.contains("ctxloom do it --yes"), "{said}");
}

/// A streaming speaker writes one JSON document per line.
#[test]
fn test_a_stream_writes_one_document_per_line() {
    let catalog = catalog();
    let speaker = Speaker::streaming(Format::Json, &catalog);
    let mut out = Vec::new();
    for n in 1..=2 {
        speaker
            .document::<Counted, _>(&mut out, &Count { n }, |_| Ok(()))
            .expect("written");
    }
    let text = String::from_utf8(out).expect("utf-8");
    let lines: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("a document"))
        .collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert_eq!(lines[1]["value"], json!({"n": 2}));
}

/// A failure after the answer was written is not a second document, so the output stays one parseable answer.
#[test]
fn test_a_failure_after_the_answer_is_not_a_second_document() {
    let catalog = catalog();
    let speaker = Speaker::new(Format::Json, &catalog);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    speaker
        .document::<Counted, _>(&mut out, &Count { n: 1 }, |_| Ok(()))
        .expect("written");
    speaker.failed(
        &Failure::new(Report::new("refusal-refused"), Exit::REFUSED),
        &mut err,
    );
    speaker.close(&mut out).expect("closed");
    let doc = document(&out);
    assert_eq!(doc["value"], json!({"n": 1}));
    assert!(doc["error"].is_null());
}

/// A failed answer is one document holding both its value and its error, and returning the same failure afterwards says nothing twice.
#[test]
fn test_an_answer_that_failed_is_one_document_with_a_value_and_an_error() {
    let catalog = catalog();
    let speaker = Speaker::new(Format::Json, &catalog);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let failure = Failure::new(Report::new("refusal-refused"), Exit::REFUSED);
    speaker
        .document_failed::<Counted, _>((&mut out, &mut err), &Count { n: 2 }, &failure, |_| Ok(()))
        .expect("written");
    // Returning the failure after it was folded in says nothing twice.
    speaker.failed(&failure, &mut err);
    speaker.close(&mut out).expect("closed");
    let doc = document(&out);
    assert_eq!(doc["value"], json!({"n": 2}));
    assert_eq!(doc["type"], "ctxloom.cli.v1.Counted");
    assert_eq!(doc["error"]["code"], "refusal-refused");
    assert_eq!(doc["error"]["ext"]["exit"], 48);
    assert!(err.is_empty());
}

/// Under text a failed answer is its words on stdout and the failure on the error stream.
#[test]
fn test_an_answer_that_failed_under_text_is_its_words_and_the_failure_on_the_error_stream() {
    let catalog = catalog();
    let speaker = Speaker::new(Format::Text, &catalog);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let failure = Failure::new(Report::new("refusal-refused"), Exit::REFUSED);
    speaker
        .document_failed::<Counted, _>((&mut out, &mut err), &Count { n: 2 }, &failure, |out| {
            writeln!(out, "two")
        })
        .expect("written");
    assert_eq!(String::from_utf8(out).unwrap(), "two\n");
    assert!(String::from_utf8(err).unwrap().contains("refused"));
}

/// A served v1 message is lifted to its v2 form without being consumed.
#[test]
fn test_as_v2_lifts_a_served_message_without_consuming_it() {
    let served = daemon_proto::v1::Daemon {
        name: "daemon".into(),
        pid: 7,
        ..Default::default()
    };
    let lifted = super::as_v2::<daemon_proto::v2::GetDaemonResponse>(&served).unwrap();
    assert_eq!(lifted.daemon.as_ref().map(|d| d.pid), Some(7));
    assert_eq!(served.pid, 7);
}
