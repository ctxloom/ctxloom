//! A hold's file format, pure (held.proto's header): the magic
//! `CTXHELD\x04` (a `CTXHELD\x03` file, whose books are in angzarr's earlier wire shape, is
//! read as revision 2, a `CTXHELD\x02` file, which records no offers, as revision 1, and a
//! `CTXHELD\x01` file, facts and gaps alone, as revision 0, each through a tidemark step), then records, each a little-endian u32 length, a
//! little-endian u32 CRC-32 of the payload, and the payload, one
//! `ctxloom.v1.HeldRecord`.
//!
//! [`scan`] reads a file's bytes into its VALID PREFIX and says what
//! follows it:
//!
//! - nothing ([`Tail::Clean`]);
//! - a TORN tail ([`Tail::Torn`]): fewer bytes than a header, or a header
//!   whose length (within the bound) runs past the end: an append that
//!   crashed, cut by the next taker, never set aside. Its residual: a
//!   corrupted length that still fits the bound is read as torn too;
//! - CORRUPTION ([`Tail::Corrupt`]): a length past the bound, a CRC that
//!   does not match, or a payload that is not a record: the rest is set
//!   aside, never parsed again.

use std::ops::Range;
use std::sync::OnceLock;

use daemon_proto::google::protobuf::Any;
use daemon_proto::google::protobuf::Timestamp;
use daemon_proto::v1::{self, held_record::Kind};
use daemon_proto::Packages;
use prost::Message;
use run_ports::{HeldBody, HeldCommand, HeldEntry, HeldFact, HeldGap};
use tidemark::Registry;
use tidemark_prost::Decoders;

/// The file's magic: its last byte is the format.
pub(crate) const MAGIC: &[u8; 8] = b"CTXHELD\x04";

/// What every magic starts with; the byte after it is the format.
const MAGIC_PREFIX: &[u8; 7] = b"CTXHELD";

/// The format of a file written before commands: revision 0, as
/// `tidemark::UNSTAMPED` names it.
const LEGACY_FORMAT: u8 = 1;

/// The revision of the current format: the magic's last byte, less one.
const CURRENT_REVISION: u32 = 3;

/// A fact of revisions 0 and 1, frozen: it records no offer.
#[derive(Clone, PartialEq, prost::Message)]
struct HeldFactV1 {
    #[prost(string, tag = "1")]
    stamp: String,
    #[prost(string, tag = "2")]
    session: String,
    #[prost(string, tag = "3")]
    external_id: String,
    #[prost(bytes = "vec", tag = "4")]
    book: Vec<u8>,
    #[prost(message, optional, tag = "5")]
    held_at: Option<daemon_proto::google::protobuf::Timestamp>,
    #[prost(uint32, tag = "6")]
    incarnation: u32,
}

/// A command of revision 1, frozen: it records no offer.
#[derive(Clone, PartialEq, prost::Message)]
struct HeldCommandV1 {
    #[prost(string, tag = "1")]
    stamp: String,
    #[prost(string, tag = "2")]
    session: String,
    #[prost(string, tag = "3")]
    key: String,
    #[prost(message, optional, tag = "4")]
    held_at: Option<Timestamp>,
    #[prost(oneof = "command_v1::Command", tags = "5, 6")]
    command: Option<command_v1::Command>,
}

mod command_v1 {
    use daemon_proto::google::protobuf::Any;

    #[derive(Clone, PartialEq, prost::Oneof)]
    pub(super) enum Command {
        #[prost(bytes, tag = "5")]
        Book(Vec<u8>),
        #[prost(message, tag = "6")]
        Request(Any),
    }
}

/// A record of revision 0: a fact or a gap, frozen. A frozen version never
/// changes.
#[derive(Clone, PartialEq, prost::Message)]
struct HeldRecordV0 {
    #[prost(oneof = "record_v0::Kind", tags = "1, 2")]
    kind: Option<record_v0::Kind>,
}

mod record_v0 {
    use daemon_proto::v1;

    #[derive(Clone, PartialEq, prost::Oneof)]
    pub(super) enum Kind {
        #[prost(message, tag = "1")]
        Fact(super::HeldFactV1),
        #[prost(message, tag = "2")]
        Gap(v1::HeldGap),
    }
}

/// A record of revision 1: a fact, a gap or a command, none of them
/// recording an offer, frozen.
#[derive(Clone, PartialEq, prost::Message)]
struct HeldRecordV1 {
    #[prost(oneof = "record_v1::Kind", tags = "1, 2, 3")]
    kind: Option<record_v1::Kind>,
}

mod record_v1 {
    use daemon_proto::v1;

    #[derive(Clone, PartialEq, prost::Oneof)]
    pub(super) enum Kind {
        #[prost(message, tag = "1")]
        Fact(super::HeldFactV1),
        #[prost(message, tag = "2")]
        Gap(v1::HeldGap),
        #[prost(message, tag = "3")]
        Command(super::HeldCommandV1),
    }
}

/// 0 to 1: a fact or a gap is carried unchanged; revision 1 only adds the
/// command beside them.
impl From<HeldRecordV0> for HeldRecordV1 {
    fn from(old: HeldRecordV0) -> Self {
        HeldRecordV1 {
            kind: old.kind.map(|kind| match kind {
                record_v0::Kind::Fact(fact) => record_v1::Kind::Fact(fact),
                record_v0::Kind::Gap(gap) => record_v1::Kind::Gap(gap),
            }),
        }
    }
}

/// A fact of revision 2, frozen: its `book` is a `CommandBook` in angzarr's earlier wire shape
/// (the spec of angzarr-project 153e6aa).
#[derive(Clone, PartialEq, prost::Message)]
struct HeldFactV2 {
    #[prost(string, tag = "1")]
    stamp: String,
    #[prost(string, tag = "2")]
    session: String,
    #[prost(string, tag = "3")]
    external_id: String,
    #[prost(bytes = "vec", tag = "4")]
    book: Vec<u8>,
    #[prost(message, optional, tag = "5")]
    held_at: Option<Timestamp>,
    #[prost(uint32, tag = "6")]
    incarnation: u32,
    #[prost(string, tag = "7")]
    offer: String,
}

/// A command of revision 2, frozen: a `Book` is a `CommandBook` in angzarr's earlier wire shape.
#[derive(Clone, PartialEq, prost::Message)]
struct HeldCommandV2 {
    #[prost(string, tag = "1")]
    stamp: String,
    #[prost(string, tag = "2")]
    session: String,
    #[prost(string, tag = "3")]
    key: String,
    #[prost(message, optional, tag = "4")]
    held_at: Option<Timestamp>,
    #[prost(oneof = "command_v1::Command", tags = "5, 6")]
    command: Option<command_v1::Command>,
    #[prost(string, tag = "7")]
    offer: String,
}

/// A record of revision 2, frozen.
#[derive(Clone, PartialEq, prost::Message)]
struct HeldRecordV2 {
    #[prost(oneof = "record_v2::Kind", tags = "1, 2, 3")]
    kind: Option<record_v2::Kind>,
}

mod record_v2 {
    use daemon_proto::v1;

    #[derive(Clone, PartialEq, prost::Oneof)]
    pub(super) enum Kind {
        #[prost(message, tag = "1")]
        Fact(super::HeldFactV2),
        #[prost(message, tag = "2")]
        Gap(v1::HeldGap),
        #[prost(message, tag = "3")]
        Command(super::HeldCommandV2),
    }
}

/// 1 to 2: a fact or a command is carried with no recorded offer (empty),
/// which a flush reads as the flusher's own offer.
impl From<HeldRecordV1> for HeldRecordV2 {
    fn from(old: HeldRecordV1) -> Self {
        HeldRecordV2 {
            kind: old.kind.map(|kind| match kind {
                record_v1::Kind::Fact(fact) => record_v2::Kind::Fact(HeldFactV2 {
                    stamp: fact.stamp,
                    session: fact.session,
                    external_id: fact.external_id,
                    book: fact.book,
                    held_at: fact.held_at,
                    incarnation: fact.incarnation,
                    offer: String::new(),
                }),
                record_v1::Kind::Gap(gap) => record_v2::Kind::Gap(gap),
                record_v1::Kind::Command(command) => record_v2::Kind::Command(HeldCommandV2 {
                    stamp: command.stamp,
                    session: command.session,
                    key: command.key,
                    held_at: command.held_at,
                    command: command.command,
                    offer: String::new(),
                }),
            }),
        }
    }
}

/// 2 to 3: the books of a fact and of a command, `CommandBook`s in angzarr's earlier wire shape,
/// are lifted to the current one (a fact a `ReferenceBook`, a command a `CommandBook`).
///
/// INVARIANT: a held book is read as the shape its file's revision wrote it in. Revisions 0 to 2
/// wrote angzarr-project 153e6aa's `CommandBook` (a fact a Fact-bodied page, field numbers frozen
/// in [`legacy`]); revision 3 writes the current `ReferenceBook` and `CommandBook`. A book whose
/// bytes do not decode as the shape its revision names is left as it is, so an undeliverable
/// record stays a held record (never dropped here), and the deliverer sets it aside.
impl From<HeldRecordV2> for v1::HeldRecord {
    fn from(old: HeldRecordV2) -> Self {
        v1::HeldRecord {
            kind: old.kind.map(|kind| match kind {
                record_v2::Kind::Fact(fact) => Kind::Fact(v1::HeldFact {
                    book: legacy::fact_book(&fact.book).unwrap_or(fact.book),
                    stamp: fact.stamp,
                    session: fact.session,
                    external_id: fact.external_id,
                    held_at: fact.held_at,
                    incarnation: fact.incarnation,
                    offer: fact.offer,
                }),
                record_v2::Kind::Gap(gap) => Kind::Gap(gap),
                record_v2::Kind::Command(command) => Kind::Command(v1::HeldCommand {
                    stamp: command.stamp,
                    session: command.session,
                    key: command.key,
                    held_at: command.held_at,
                    offer: command.offer,
                    command: command.command.map(|body| match body {
                        command_v1::Command::Book(book) => v1::held_command::Command::Book(
                            legacy::command_book(&book).unwrap_or(book),
                        ),
                        command_v1::Command::Request(any) => {
                            v1::held_command::Command::Request(any)
                        }
                    }),
                }),
            }),
        }
    }
}

/// angzarr's wire as the hold recorded it before the spec of 90494bb: `CommandBook`, its page's body
/// a command or a fact, the field numbers of angzarr-project 153e6aa, frozen. A frozen version
/// never changes.
mod legacy {
    use angzarr_embedded::v1 as current;
    use daemon_proto::google::protobuf::Any;
    use prost::Message;

    #[derive(Clone, PartialEq, Message)]
    struct Uuid {
        #[prost(bytes = "vec", tag = "1")]
        value: Vec<u8>,
    }

    #[derive(Clone, PartialEq, Message)]
    struct Cover {
        #[prost(string, tag = "1")]
        domain: String,
        #[prost(message, optional, tag = "2")]
        root: Option<Uuid>,
        #[prost(string, optional, tag = "4")]
        edition: Option<String>,
    }

    #[derive(Clone, PartialEq, Message)]
    struct Handling {
        #[prost(uint64, optional, tag = "1")]
        expected_sequence: Option<u64>,
    }

    #[derive(Clone, PartialEq, Message)]
    struct Command {
        #[prost(message, optional, tag = "1")]
        payload: Option<Any>,
        #[prost(message, optional, tag = "2")]
        handling: Option<Handling>,
    }

    #[derive(Clone, PartialEq, Message)]
    struct FactOrigin {
        #[prost(string, tag = "1")]
        external_id: String,
        #[prost(string, tag = "2")]
        description: String,
    }

    #[derive(Clone, PartialEq, Message)]
    struct Fact {
        #[prost(message, optional, tag = "1")]
        payload: Option<Any>,
        #[prost(message, optional, tag = "2")]
        origin: Option<FactOrigin>,
    }

    #[derive(Clone, PartialEq, prost::Oneof)]
    enum Body {
        #[prost(message, tag = "1")]
        Command(Command),
        #[prost(message, tag = "2")]
        Fact(Fact),
    }

    #[derive(Clone, PartialEq, Message)]
    struct CommandPage {
        #[prost(oneof = "Body", tags = "1, 2")]
        body: Option<Body>,
        #[prost(message, optional, tag = "3")]
        command_id: Option<Uuid>,
        #[prost(message, optional, tag = "4")]
        correlation_id: Option<Uuid>,
    }

    #[derive(Clone, PartialEq, Message)]
    struct CommandBook {
        #[prost(message, optional, tag = "1")]
        cover: Option<Cover>,
        #[prost(message, optional, tag = "2")]
        page: Option<CommandPage>,
    }

    fn uuid(id: Uuid) -> current::Uuid {
        current::Uuid {
            value: id.value.into(),
        }
    }

    fn cover(cover: Cover) -> current::Cover {
        current::Cover {
            aggregate: cover.domain,
            root: cover.root.map(uuid),
            edition: cover.edition,
        }
    }

    fn any(any: Any) -> angzarr_embedded::Any {
        angzarr_embedded::Any {
            type_url: any.type_url,
            value: any.value.into(),
        }
    }

    /// A fact as an earlier build held it: a `CommandBook` whose page body is a Fact.
    #[cfg(test)]
    pub(super) fn old_fact_book(
        domain: &str,
        root: [u8; 16],
        payload: Any,
        external_id: &str,
    ) -> Vec<u8> {
        CommandBook {
            cover: Some(Cover {
                domain: domain.to_string(),
                root: Some(Uuid {
                    value: root.to_vec(),
                }),
                edition: None,
            }),
            page: Some(CommandPage {
                body: Some(Body::Fact(Fact {
                    payload: Some(payload),
                    origin: Some(FactOrigin {
                        external_id: external_id.to_string(),
                        description: String::new(),
                    }),
                })),
                command_id: None,
                correlation_id: None,
            }),
        }
        .encode_to_vec()
    }

    /// A command as an earlier build held it: a `CommandBook` whose page body is a Command,
    /// decided at the stream's head `expected`.
    #[cfg(test)]
    pub(super) fn old_command_book(
        domain: &str,
        root: [u8; 16],
        payload: Any,
        id: [u8; 16],
        expected: u64,
    ) -> Vec<u8> {
        CommandBook {
            cover: Some(Cover {
                domain: domain.to_string(),
                root: Some(Uuid {
                    value: root.to_vec(),
                }),
                edition: None,
            }),
            page: Some(CommandPage {
                body: Some(Body::Command(Command {
                    payload: Some(payload),
                    handling: Some(Handling {
                        expected_sequence: Some(expected),
                    }),
                })),
                command_id: Some(Uuid { value: id.to_vec() }),
                correlation_id: None,
            }),
        }
        .encode_to_vec()
    }

    /// The bytes of the earlier `CommandBook` a fact was held as, as the current
    /// `ReferenceBook`'s; none when they are no such book.
    pub(super) fn fact_book(bytes: &[u8]) -> Option<Vec<u8>> {
        let old = CommandBook::decode(bytes).ok()?;
        let page = old.page?;
        let Some(Body::Fact(fact)) = page.body else {
            return None;
        };
        let origin = fact.origin?;
        Some(
            current::ReferenceBook {
                cover: old.cover.map(cover),
                page: Some(current::FactPage {
                    payload: fact.payload.map(any),
                    provenance: Some(current::fact_page::Provenance::External(
                        current::FactOrigin {
                            external_id: origin.external_id,
                            description: origin.description,
                        },
                    )),
                    fact_id: None,
                    correlation_id: page.correlation_id.map(uuid),
                }),
            }
            .encode_to_vec(),
        )
    }

    /// The bytes of the earlier `CommandBook` a command was held as, as the current
    /// `CommandBook`'s; none when they are no such book.
    pub(super) fn command_book(bytes: &[u8]) -> Option<Vec<u8>> {
        let old = CommandBook::decode(bytes).ok()?;
        let page = old.page?;
        let Some(Body::Command(command)) = page.body else {
            return None;
        };
        let handling = command
            .handling
            .and_then(|handling| handling.expected_sequence)
            .map(|head| current::Handling {
                expected_sequence: Some(current::Sequence {
                    sequence: head,
                    sub: 0,
                    sub_count: None,
                }),
            });
        Some(
            current::CommandBook {
                cover: old.cover.map(cover),
                page: Some(current::CommandPage {
                    payload: command.payload.map(any),
                    provenance: Some(current::command_page::Provenance::Client(
                        current::ClientProvenance { handling },
                    )),
                    command_id: page.command_id.map(uuid),
                    correlation_id: page.correlation_id.map(uuid),
                }),
            }
            .encode_to_vec(),
        )
    }
}

/// The record's revisions: the one registry every file's records are read
/// through, by the revision its magic names.
fn registry() -> &'static (Registry<v1::HeldRecord>, Decoders) {
    static REGISTRY: OnceLock<(Registry<v1::HeldRecord>, Decoders)> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        (
            Registry::builder(tidemark::UNSTAMPED, CURRENT_REVISION)
                .forward::<HeldRecordV0, HeldRecordV1>(tidemark::UNSTAMPED)
                .forward::<HeldRecordV1, HeldRecordV2>(1)
                .forward::<HeldRecordV2, v1::HeldRecord>(2)
                .build()
                .unwrap_or_else(|e| panic!("the HeldRecord versions do not chain: {e}")),
            Decoders::new()
                .at::<HeldRecordV0>(tidemark::UNSTAMPED)
                .at::<HeldRecordV1>(1)
                .at::<HeldRecordV2>(2)
                .at::<v1::HeldRecord>(CURRENT_REVISION),
        )
    })
}

/// The revision a file's magic names, or none when the magic is no format
/// this build reads.
fn revision_of(magic: &[u8]) -> Option<u32> {
    let format = *magic.strip_prefix(&MAGIC_PREFIX[..])?.first()?;
    let current = MAGIC[MAGIC.len() - 1];
    (LEGACY_FORMAT..=current)
        .contains(&format)
        .then(|| u32::from(format - LEGACY_FORMAT))
}

/// A record's header: its length and its CRC.
pub(crate) const HEADER: usize = 8;

/// `entry`, framed.
pub(crate) fn frame(entry: &HeldEntry) -> Vec<u8> {
    let payload = record_of(entry).encode_to_vec();
    let mut out = Vec::with_capacity(HEADER + payload.len());
    // A payload past u32 is never framed: the bound is far below it.
    let len = u32::try_from(payload.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(&payload).to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

fn record_of(entry: &HeldEntry) -> v1::HeldRecord {
    let kind = match entry {
        HeldEntry::Fact(fact) => Kind::Fact(v1::HeldFact {
            stamp: fact.stamp.clone(),
            session: fact.session.clone(),
            external_id: fact.external_id.clone(),
            book: fact.book.clone(),
            held_at: fact.held_at,
            incarnation: fact.incarnation,
            offer: offer_text(&fact.offer),
        }),
        HeldEntry::Gap(gap) => Kind::Gap(v1::HeldGap {
            stamp: gap.stamp.clone(),
            external_id: gap.external_id.clone(),
            held_at: gap.held_at,
            why: gap.why.clone(),
            incarnation: gap.incarnation,
        }),
        HeldEntry::Command(command) => Kind::Command(v1::HeldCommand {
            stamp: command.stamp.clone(),
            session: command.session.clone(),
            key: command.key.clone(),
            held_at: command.held_at,
            offer: offer_text(&command.offer),
            command: Some(match &command.body {
                HeldBody::Book(book) => v1::held_command::Command::Book(book.clone()),
                HeldBody::Request { type_url, value } => v1::held_command::Command::Request(Any {
                    type_url: type_url.clone(),
                    value: value.clone(),
                }),
            }),
        }),
    };
    v1::HeldRecord { kind: Some(kind) }
}

fn entry_of(record: v1::HeldRecord) -> Option<HeldEntry> {
    Some(match record.kind? {
        Kind::Fact(fact) => HeldEntry::Fact(HeldFact {
            stamp: fact.stamp,
            session: fact.session,
            external_id: fact.external_id,
            book: fact.book,
            held_at: fact.held_at,
            incarnation: fact.incarnation,
            offer: offer_of(&fact.offer),
        }),
        Kind::Gap(gap) => HeldEntry::Gap(HeldGap {
            stamp: gap.stamp,
            external_id: gap.external_id,
            held_at: gap.held_at,
            why: gap.why,
            incarnation: gap.incarnation,
        }),
        Kind::Command(command) => HeldEntry::Command(HeldCommand {
            stamp: command.stamp,
            session: command.session,
            key: command.key,
            held_at: command.held_at,
            offer: offer_of(&command.offer),
            // A command with no body is no record.
            body: match command.command? {
                v1::held_command::Command::Book(book) => HeldBody::Book(book),
                v1::held_command::Command::Request(any) => HeldBody::Request {
                    type_url: any.type_url,
                    value: any.value,
                },
            },
        }),
    })
}

/// An offer as a record holds it: the header's text, empty for none.
fn offer_text(offer: &Option<Packages>) -> String {
    offer.as_ref().map(Packages::text).unwrap_or_default()
}

/// The offer a record's text names: none when it holds none, or none that
/// reads (the flusher's own then stands).
fn offer_of(text: &str) -> Option<Packages> {
    Packages::read(text).ok().filter(|offer| !offer.is_empty())
}

/// When a record was held.
pub(crate) fn held_at(entry: &HeldEntry) -> Option<Timestamp> {
    match entry {
        HeldEntry::Fact(fact) => fact.held_at,
        HeldEntry::Gap(gap) => gap.held_at,
        HeldEntry::Command(command) => command.held_at,
    }
}

/// What follows a file's valid prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tail {
    Clean,
    Torn,
    Corrupt,
}

/// A file read: its valid records, each with its frame's bytes in the
/// file, where the valid prefix ends, and what follows.
#[derive(Debug)]
pub(crate) struct Scan {
    pub(crate) entries: Vec<(HeldEntry, Range<usize>)>,
    pub(crate) valid_end: usize,
    pub(crate) tail: Tail,
    /// The file is of an older format than the current: its next writer
    /// rewrites it.
    pub(crate) legacy: bool,
}

/// The file is no hold this ctxloom reads: another file, or a format it
/// does not know.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Unreadable;

/// `bytes`, a hold's whole file, read; a record longer than `max` is
/// corruption. A file shorter than the magic whose bytes begin it is an
/// empty hold whose creation tore.
pub(crate) fn scan(bytes: &[u8], max: u64) -> Result<Scan, Unreadable> {
    let empty = |tail| Scan {
        entries: Vec::new(),
        valid_end: 0,
        tail,
        legacy: false,
    };
    if bytes.len() < MAGIC.len() {
        return if MAGIC.starts_with(bytes) {
            Ok(empty(if bytes.is_empty() {
                Tail::Clean
            } else {
                Tail::Torn
            }))
        } else {
            Err(Unreadable)
        };
    }
    let Some(revision) = revision_of(&bytes[..MAGIC.len()]) else {
        return Err(Unreadable);
    };
    let (entries, at, tail) = frames(bytes, MAGIC.len(), max, revision);
    Ok(Scan {
        entries,
        valid_end: at,
        tail,
        legacy: revision < CURRENT_REVISION,
    })
}

/// `bytes`, whole frames of the current format with no magic before them (a
/// hold read from an offset): each record with its frame's range in
/// `bytes`, where the valid prefix ends, and what follows.
pub(crate) fn scan_frames(bytes: &[u8], max: u64) -> Scan {
    let (entries, at, tail) = frames(bytes, 0, max, CURRENT_REVISION);
    Scan {
        entries,
        valid_end: at,
        tail,
        legacy: false,
    }
}

/// The frames of `bytes` from `start`, read as `revision` writes them.
fn frames(
    bytes: &[u8],
    start: usize,
    max: u64,
    revision: u32,
) -> (Vec<(HeldEntry, Range<usize>)>, usize, Tail) {
    let (registry, decoders) = registry();
    let mut entries = Vec::new();
    let mut at = start;
    let tail = loop {
        let rest = &bytes[at..];
        if rest.is_empty() {
            break Tail::Clean;
        }
        if rest.len() < HEADER {
            break Tail::Torn;
        }
        let len = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
        let crc = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]);
        if u64::from(len) > max {
            break Tail::Corrupt;
        }
        // Within u32, so within usize on every platform ctxloom runs on.
        let len = len as usize;
        if rest.len() - HEADER < len {
            break Tail::Torn;
        }
        let payload = &rest[HEADER..HEADER + len];
        if crc32fast::hash(payload) != crc {
            break Tail::Corrupt;
        }
        let Some(entry) = tidemark_prost::load(registry, decoders, payload, revision)
            .ok()
            .and_then(|loaded| entry_of(loaded.object))
        else {
            break Tail::Corrupt;
        };
        let end = at + HEADER + len;
        entries.push((entry, at..end));
        at = end;
    };
    (entries, at, tail)
}

#[cfg(test)]
#[path = "frame.test.rs"]
mod tests;
