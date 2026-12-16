//! The daemon's carry, composed with the real rewrite: an old-shaped record is retyped through
//! `store-carry`, and a store of the previous generation whose export holds an old-shaped
//! `MessageSent` lands in the new store as the frozen v0 type, the inform as the number it was.

use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Rooted};
use serde_json::{json, Value};

use super::{rewrite, stores};

const OLD_DB: &[u8] =
    include_bytes!("../../../bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db");
const OLD_WAL: &[u8] =
    include_bytes!("../../../bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db-wal");
const OLD_SHM: &[u8] =
    include_bytes!("../../../bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.db-shm");
const SEED: &str =
    include_str!("../../../bin/ctxloom-acceptance/fixtures/store/ctxloom-migration-7.export.jsonl");

/// An old-shaped `MessageSent`, as the previous build's export wrote it: the retired inform, by
/// name.
fn old_message_sent() -> Value {
    json!({
        "@type": "type.googleapis.com/ctxloom.sessions.v1.MessageSent",
        "messageId": "m1",
        "delivery": "DELIVERY_INFORM",
        "text": "the tests pass",
    })
}

/// The daemon's rewrite is `store_carry::retype`: an old-shaped message comes back as the frozen
/// v0 type with its inform as the number 1.
#[test]
fn test_the_daemons_rewrite_is_the_real_retype() {
    let retyped = rewrite()(&json!({"event": old_message_sent()})).unwrap();
    assert_eq!(
        retyped["event"],
        json!({
            "@type": "type.googleapis.com/ctxloom.sessions.v0.MessageSent",
            "messageId": "m1",
            "delivery": 1,
            "text": "the tests pass",
        })
    );
}

/// The previous generation's seed export with one more page: a `MessageSent` of an old shape on a
/// stream of its own, and the end record's counts raised to hold it.
fn seed_with_a_message() -> String {
    let mut lines: Vec<Value> = SEED
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let mut page = lines
        .iter()
        .find(|line| {
            line.to_string().contains("\"SessionMinted\"")
                || line.to_string().contains("SessionMinted")
        })
        .expect("a minted session")
        .clone();
    let root = json!({"value": "AQEBAQEBAQEBAQEBAQEBAQ=="});
    page["page"]["cover"]["root"] = root.clone();
    page["page"]["page"]["event"] = old_message_sent();
    page["page"]["page"]["meta"]["command"]["commandId"] =
        json!({"value": "AgICAgICAgICAgICAgICAg=="});
    let end = lines.len() - 1;
    lines.insert(end, page);
    let end = lines.last_mut().unwrap();
    end["end"]["records"] = json!("7");
    end["end"]["streams"].as_array_mut().unwrap().push(json!({
        "cover": {"domain": "sessions", "root": root},
        "pages": "1",
        "head": "1",
        "positions": "0",
        "deadLetters": "0",
    }));
    lines
        .iter()
        .map(|line| format!("{line}\n"))
        .collect::<String>()
}

/// A previous-generation store whose export holds an old-shaped `MessageSent` is carried through
/// the daemon's composition, and the new store holds it as `ctxloom.sessions.v0.MessageSent` with
/// the inform as the number 1: the real retype, end to end.
#[tokio::test]
async fn test_an_old_message_sent_lands_retyped_through_the_real_retype() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let home = os::host().flavor().from_top("/home/u/.ctxloom");
    fs.create_dir_all(Path::new(&home), os::Mode::from_bits(0o700))
        .unwrap();
    for (name, bytes) in [
        ("ctxloom.db", OLD_DB),
        ("ctxloom.db-wal", OLD_WAL),
        ("ctxloom.db-shm", OLD_SHM),
        ("ctxloom.db.export.jsonl", seed_with_a_message().as_bytes()),
    ] {
        fs.write_atomic(
            &Path::new(&home).join(name),
            bytes,
            file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
        )
        .unwrap();
    }
    let stores = stores(fs.clone(), home.clone());
    let carried = stores.carry().await.unwrap().expect("carried");
    assert_eq!(carried.pages, 7);
    let out = Path::new(&home).join("after.jsonl");
    stores.export(Some(&out)).await.unwrap();
    let exported = fs.read_to_string(&out).unwrap();
    let message = exported
        .lines()
        .find(|line| line.contains("MessageSent"))
        .expect("the message is in the new store");
    let event: Value = serde_json::from_str(message).unwrap();
    let event = &event["page"]["page"]["event"];
    assert!(
        event["@type"]
            .as_str()
            .unwrap()
            .ends_with("ctxloom.sessions.v0.MessageSent"),
        "{event}"
    );
    assert_eq!(event["delivery"], 1);
}
