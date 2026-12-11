//! A hold's INDEX, `<root>.held.idx`: a fixed 64-byte record beside the hold
//! that says where its live records are and how many there are, so a touch of
//! a hold of any size reads the index and the bytes past what it covers, not
//! the hold.
//!
//! - `head`: where the first live record's frame starts. Everything between
//!   the magic and `head` is cut: a settle that delivered a prefix moves
//!   `head` and rewrites nothing.
//! - `end`: where the last record the index knows ends. Bytes past it were
//!   appended by a writer that did not update the index (an older ctxloom, or
//!   one that crashed before it did) and are scanned when next touched.
//! - the frame headers (length and CRC, 8 bytes) at `head` and at the last
//!   record: a hold replaced or rewritten behind the index does not carry
//!   them at those offsets, so a stale index is not believed.
//! - the counts of the live records: all of them, those awaiting delivery
//!   (facts and commands; a gap is a hole) and the commands.
//!
//! The index is derived data: a file that is missing, torn (its CRC fails),
//! stale or believed wrong is ignored and the hold is scanned whole, as it
//! was before the index existed, and the index is made anew.

use crate::frame::HEADER;

/// The record's size.
pub(crate) const LEN: usize = 64;

const TAG: &[u8; 8] = b"CTXIDX\x01\0";

/// Where a hold's live records are, and how many.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Index {
    pub(crate) head: u64,
    pub(crate) end: u64,
    pub(crate) head_hdr: [u8; HEADER],
    pub(crate) last_start: u64,
    pub(crate) last_hdr: [u8; HEADER],
    pub(crate) entries: u32,
    pub(crate) awaiting: u32,
    pub(crate) commands: u32,
}

/// What a record counts as.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Fact,
    Gap,
    Command,
}

impl Index {
    /// No live records: the hold's records end, and so begin, at `end`.
    pub(crate) fn empty_at(end: u64) -> Index {
        Index {
            head: end,
            end,
            head_hdr: [0; HEADER],
            last_start: 0,
            last_hdr: [0; HEADER],
            entries: 0,
            awaiting: 0,
            commands: 0,
        }
    }

    /// The record whose frame `framed` is, appended at `start`, which is
    /// where the index ended.
    pub(crate) fn push(&mut self, start: u64, framed: &[u8], kind: Kind) {
        let header = header_of(framed);
        if self.entries == 0 {
            self.head = start;
            self.head_hdr = header;
        }
        self.last_start = start;
        self.last_hdr = header;
        self.end = start + framed.len() as u64;
        self.entries += 1;
        match kind {
            Kind::Fact => self.awaiting += 1,
            Kind::Command => {
                self.awaiting += 1;
                self.commands += 1;
            }
            Kind::Gap => {}
        }
    }

    /// `records` taken off the front, `head` now where the next begins (its
    /// frame header `next_hdr`; none when nothing is live).
    pub(crate) fn cut(&mut self, kinds: &[Kind], new_head: u64, next_hdr: Option<[u8; HEADER]>) {
        for kind in kinds {
            self.entries -= 1;
            match kind {
                Kind::Fact => self.awaiting -= 1,
                Kind::Command => {
                    self.awaiting -= 1;
                    self.commands -= 1;
                }
                Kind::Gap => {}
            }
        }
        match next_hdr {
            Some(header) if self.entries > 0 => {
                self.head = new_head;
                self.head_hdr = header;
            }
            _ => *self = Index::empty_at(self.end),
        }
    }

    pub(crate) fn encode(&self) -> [u8; LEN] {
        let mut out = [0u8; LEN];
        let mut at = 0;
        let mut put = |bytes: &[u8]| {
            out[at..at + bytes.len()].copy_from_slice(bytes);
            at += bytes.len();
        };
        put(TAG);
        put(&self.head.to_le_bytes());
        put(&self.end.to_le_bytes());
        put(&self.head_hdr);
        put(&self.last_start.to_le_bytes());
        put(&self.last_hdr);
        put(&self.entries.to_le_bytes());
        put(&self.awaiting.to_le_bytes());
        put(&self.commands.to_le_bytes());
        let crc = crc32fast::hash(&out[..LEN - 4]);
        out[LEN - 4..].copy_from_slice(&crc.to_le_bytes());
        out
    }

    /// The index `bytes` hold; none when they are not one whole index.
    pub(crate) fn decode(bytes: &[u8]) -> Option<Index> {
        if bytes.len() != LEN || &bytes[..8] != TAG {
            return None;
        }
        let crc = u32::from_le_bytes(bytes[LEN - 4..].try_into().ok()?);
        if crc32fast::hash(&bytes[..LEN - 4]) != crc {
            return None;
        }
        let u64_at = |at: usize| Some(u64::from_le_bytes(bytes[at..at + 8].try_into().ok()?));
        let u32_at = |at: usize| Some(u32::from_le_bytes(bytes[at..at + 4].try_into().ok()?));
        Some(Index {
            head: u64_at(8)?,
            end: u64_at(16)?,
            head_hdr: bytes[24..32].try_into().ok()?,
            last_start: u64_at(32)?,
            last_hdr: bytes[40..48].try_into().ok()?,
            entries: u32_at(48)?,
            awaiting: u32_at(52)?,
            commands: u32_at(56)?,
        })
    }
}

/// A frame's header: its length and CRC.
pub(crate) fn header_of(frame: &[u8]) -> [u8; HEADER] {
    let mut header = [0; HEADER];
    header.copy_from_slice(&frame[..HEADER]);
    header
}
