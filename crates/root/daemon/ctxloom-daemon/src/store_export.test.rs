//! The store's export over a real SQLite store on a rooted temporary
//! filesystem: a synthetic store, written through the core's own edge,
//! exported and read back; a pending outbox and a taken directory refused
//! with nothing left behind; the digest's agreement with the export judged.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use angzarr_embedded::angzarr_store_sqlite::SqliteStore;
use angzarr_embedded::v1::{CommandBook, Cover, Uuid};
use angzarr_embedded::CommandBookExt as _;
use angzarr_embedded::{Any, EventStore as _, OutboxEntry, Write};
use angzarr_store_transfer::record::{Count, DigestLine, End, Record, StreamCount};
use daemon_api::StoreExports as _;
use daemon_proto::v1;
use file_system::{Fs, Rooted};
use prost::Message as _;
use run_ports::Edge as _;
use sha2::Digest as _;

use super::{agree, default_dir, export_to, StoreExportError, StoreExporter};
use crate::{InProcessCore, SharedCore};

const SESSION: &str = "5f0c7a52-1111-5111-8111-000000000001";
const HOME: &str = "/home/u";

/// A core over a real SQLite store at `<HOME>/.ctxloom/ctxloom.db` on a rooted
/// temporary filesystem, and the runtime it runs on.
#[allow(
    clippy::disallowed_methods,
    reason = "a test kernel or store of its own"
)]
fn sqlite_core() -> (
    Arc<Rooted>,
    InProcessCore<SqliteStore>,
    tokio::runtime::Runtime,
) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let fs = Arc::new(Rooted::temp().unwrap());
    let core = runtime.block_on(async {
        let store = ctxloom_store_sqlite::Stores::new(fs.clone(), HOME)
            .open()
            .await
            .unwrap();
        InProcessCore::start(store).await
    });
    (fs, core, runtime)
}

/// A synthetic store: one session minted and one project's trust granted,
/// through the core's own edge, so it holds streams of two aggregates.
async fn written(core: &InProcessCore<SqliteStore>) {
    let edge = core.edge();
    let mint = sessions::MintSession {
        harp: "amber-swift-owl".to_string(),
        project_id: "calm-otter".to_string(),
        project_dir: "/w".to_string(),
        output_dir: "/o".to_string(),
        engine: "claude-code".to_string(),
        origin: sessions::Origin::Session,
        started_at: None,
        depth: 0,
        owner: None,
        workspace: String::new(),
        title: None,
        runtime: String::new(),
    };
    let session = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        root: Some(Uuid::from_bytes(
            *uuid::Uuid::parse_str(SESSION).unwrap().as_bytes(),
        )),
        edition: None,
    };
    edge.handle(CommandBook::command_of(
        session,
        &sessions::SessionCommand::from(mint),
    ))
    .await
    .unwrap();
    let name = "projects/calm-quiet-heron/trust";
    let grant = trust::GrantTrust {
        name: name.to_string(),
        project_id: "calm-otter".to_string(),
        etag: "e".to_string(),
        current_etag: "e".to_string(),
        actor: trust::Actor {
            user: "alice".to_string(),
        },
    };
    let trusted = Cover {
        domain: trust::TRUST_DOMAIN.to_string(),
        root: Some(trust::trust_root(name)),
        edition: None,
    };
    edge.handle(sessions::keyed_book(trusted, &grant, "grant"))
        .await
        .unwrap();
}

/// The names in `dir`, sorted.
fn names_in(fs: &Rooted, dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs
        .read_dir(dir)
        .unwrap()
        .into_iter()
        .map(|e| e.name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn parent() -> PathBuf {
    PathBuf::from(HOME).join("out")
}

fn target() -> PathBuf {
    parent().join("export")
}

/// The share of `core` an export runs over.
fn shared(core: &InProcessCore<SqliteStore>) -> SharedCore<SqliteStore> {
    core.share()
}

/// An export of a synthetic store writes the JSONL, the digest, the descriptors and the manifest:
/// every JSONL line parses as a record from its header to its end, the digest holds a state for
/// each stream folded, the descriptors name the stored packages, and the manifest names every
/// other file with its size and SHA-256.
#[test]
fn test_export_of_a_synthetic_store_round_trips_every_file_the_manifest_names() {
    let (fs, core, runtime) = sqlite_core();
    runtime.block_on(written(&core));
    fs.create_dir_all(&parent(), os::Mode::from_bits(0o700))
        .unwrap();
    let exported = runtime
        .block_on(export_to(&shared(&core), fs.as_ref(), &target()))
        .unwrap();

    assert_eq!(exported.path, target());
    assert_eq!(
        exported.files,
        [
            "store.jsonl",
            "digest.jsonl",
            "descriptors.binpb",
            "manifest.json"
        ]
    );
    assert_eq!(names_in(&fs, &target()), {
        let mut sorted = exported.files.clone();
        sorted.sort();
        sorted
    });

    // The JSONL: a header naming the build's whole ledger, records, an end.
    let jsonl = fs.read_to_string(&target().join("store.jsonl")).unwrap();
    let records: Vec<Record> = jsonl
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let Record::Header(header) = &records[0] else {
        panic!("the first line is the header: {:?}", records[0]);
    };
    let build: Vec<u64> = SqliteStore::build_migrations()
        .iter()
        .map(|m| m.version)
        .collect();
    assert_eq!(header.ledger, build);
    let Some(Record::End(end)) = records.last() else {
        panic!("the last line is the end");
    };
    assert_eq!(end.records.0, records.len() as u64 - 2);
    assert_eq!(exported.records, end.records.0);
    assert_eq!(exported.streams, end.streams.len() as u64);
    assert!(records[1..records.len() - 1]
        .iter()
        .all(|r| !matches!(r, Record::Header(_) | Record::End(_))));

    // The digest: one line per stream holding events, each with a state.
    let digest = fs.read_to_string(&target().join("digest.jsonl")).unwrap();
    let lines: Vec<DigestLine> = digest
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(exported.digested, lines.len() as u64);
    let domains: Vec<&str> = lines
        .iter()
        .map(|l| l.cover["domain"].as_str().unwrap())
        .collect();
    assert!(domains.contains(&sessions::SESSION_DOMAIN), "{domains:?}");
    assert!(domains.contains(&trust::TRUST_DOMAIN), "{domains:?}");
    assert!(
        lines.iter().all(|l| l.state.is_some()),
        "every folded stream shows a state: {digest}"
    );

    // The descriptors: a FileDescriptorSet holding the stored packages.
    let set = prost_types::FileDescriptorSet::decode(
        fs.read(&target().join("descriptors.binpb"))
            .unwrap()
            .as_slice(),
    )
    .unwrap();
    let files: Vec<&str> = set.file.iter().map(|f| f.name()).collect();
    assert!(
        files.contains(&"ctxloom/sessions/v1/sessions.proto"),
        "{files:?}"
    );
    assert!(files.contains(&"ctxloom/trust/v1/trust.proto"), "{files:?}");

    // The manifest: every other file, by name, with its size and digest.
    let manifest: serde_json::Value =
        serde_json::from_str(&fs.read_to_string(&target().join("manifest.json")).unwrap()).unwrap();
    let listed = manifest["files"].as_array().unwrap();
    let names: Vec<&str> = listed.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["store.jsonl", "digest.jsonl", "descriptors.binpb"]);
    for file in listed {
        let bytes = fs
            .read(&target().join(file["name"].as_str().unwrap()))
            .unwrap();
        assert_eq!(file["bytes"].as_u64().unwrap(), bytes.len() as u64);
        assert_eq!(
            file["sha256"].as_str().unwrap(),
            hex::encode(sha2::Sha256::digest(&bytes))
        );
    }
    assert_eq!(manifest["counts"]["records"].as_u64(), Some(end.records.0));
    assert_eq!(manifest["ledger"], serde_json::json!(build));
}

/// A store holding a pending outbox entry is refused (deliver it first), and the export leaves
/// nothing behind: no directory at the target and nothing staged beside it.
#[test]
fn test_export_with_a_pending_outbox_entry_is_refused_and_leaves_nothing() {
    let (fs, core, runtime) = sqlite_core();
    runtime.block_on(written(&core));
    let entry = OutboxEntry {
        id: uuid::Uuid::from_u128(7),
        origin: "a-policy".to_string(),
        message: Any {
            type_url: "type.googleapis.com/io.angzarr.v1.CommandBook".to_string(),
            value: CommandBook::default().encode_to_vec(),
        },
        edition: None,
    };
    runtime
        .block_on(core.store().write(Write {
            owner: "a-policy",
            events: None,
            marks: &[],
            outbox: std::slice::from_ref(&entry),
            cleared: &[],
            dead_letters: &[],
        }))
        .unwrap();
    fs.create_dir_all(&parent(), os::Mode::from_bits(0o700))
        .unwrap();
    let refused = runtime
        .block_on(export_to(&shared(&core), fs.as_ref(), &target()))
        .unwrap_err();
    assert_eq!(
        refused,
        StoreExportError::Transfer(angzarr_store_transfer::ExportError::PendingOutbox {
            entries: 1
        })
    );
    assert!(
        names_in(&fs, &parent()).is_empty(),
        "{:?}",
        names_in(&fs, &parent())
    );
}

/// A directory already at the target is refused before anything is read or written: an export
/// never writes into or over one.
#[test]
fn test_export_to_an_existing_directory_is_refused_and_leaves_it_as_it_was() {
    let (fs, core, runtime) = sqlite_core();
    fs.create_dir_all(&target(), os::Mode::from_bits(0o700))
        .unwrap();
    let refused = runtime
        .block_on(export_to(&shared(&core), fs.as_ref(), &target()))
        .unwrap_err();
    assert_eq!(
        refused,
        StoreExportError::Exists {
            path: target().display().to_string()
        }
    );
    assert!(names_in(&fs, &target()).is_empty());
    assert_eq!(names_in(&fs, &parent()), ["export"]);
}

/// Served, an export with no path goes beside the store (`ctxloom.db.export`), and a relative
/// path is refused, as it would be the daemon's directory's and not the caller's.
#[test]
fn test_served_export_defaults_beside_the_store_and_refuses_a_relative_path() {
    let (fs, core, runtime) = sqlite_core();
    let store = ctxloom_store_sqlite::Stores::new(fs.clone(), HOME).path();
    let exporter = StoreExporter {
        core: core.share(),
        fs: fs.clone(),
        default_dir: default_dir(&store),
    };
    let answer = runtime
        .block_on(exporter.export(v1::ExportStoreRequest::default()))
        .unwrap();
    assert_eq!(answer.path, format!("{}.export", store.display()));
    assert_eq!(
        answer.files.last().map(String::as_str),
        Some("manifest.json")
    );
    let relative = runtime
        .block_on(exporter.export(v1::ExportStoreRequest {
            path: "out/x".to_string(),
            ..Default::default()
        }))
        .unwrap_err();
    assert_eq!(
        relative,
        daemon_api::ApiError::diagnosed(&StoreExportError::NotAbsolute {
            path: "out/x".to_string()
        })
    );
}

/// A cover as the export and the digest write it (proto3 JSON).
fn cover(domain: &str) -> serde_json::Value {
    serde_json::json!({"domain": domain, "root": {"value": "AAAAAAAAAAAAAAAAAAAAAA=="}})
}

fn count(domain: &str, pages: u64, head: u64) -> StreamCount {
    StreamCount {
        cover: cover(domain),
        pages: Count(pages),
        head: Count(head),
        snapshot: None,
        positions: Count(0),
        dead_letters: Count(0),
    }
}

fn line(domain: &str, head: u64) -> DigestLine {
    DigestLine {
        cover: cover(domain),
        head: Count(head),
        state: None,
    }
}

/// The digest agrees with the export when every stream with pages is digested at the head it was
/// exported at; a stream with only positions or dead letters needs no line.
#[test]
fn test_agree_accepts_a_digest_at_the_exported_heads() {
    let end = End {
        records: Count(5),
        streams: vec![count("sessions", 3, 3), count("trust", 0, 0)],
    };
    assert_eq!(agree(&end, &[line("sessions", 3)]), Ok(()));
}

/// A stream folded at another head than it was exported at (a write landed between the two
/// reads) is refused as moved, naming the stream and both heads.
#[test]
fn test_agree_refuses_a_stream_written_between_the_export_and_the_digest() {
    let end = End {
        records: Count(3),
        streams: vec![count("sessions", 3, 3)],
    };
    let refused = agree(&end, &[line("sessions", 4)]).unwrap_err();
    assert!(
        matches!(&refused, StoreExportError::Moved { exported: 3, digested: 4, stream } if stream.contains("sessions")),
        "{refused:?}"
    );
}

/// A stream with pages that no registered aggregate folded, or a digested stream the export does
/// not hold, is refused as undigested: the crossing could not check its fold.
#[test]
fn test_agree_refuses_a_stream_the_digest_and_the_export_do_not_share() {
    let end = End {
        records: Count(3),
        streams: vec![count("elsewhere", 3, 3)],
    };
    assert!(matches!(
        agree(&end, &[]),
        Err(StoreExportError::Undigested { stream }) if stream.contains("elsewhere")
    ));
    let none = End {
        records: Count(0),
        streams: vec![],
    };
    assert!(matches!(
        agree(&none, &[line("sessions", 1)]),
        Err(StoreExportError::Undigested { stream }) if stream.contains("sessions")
    ));
}
