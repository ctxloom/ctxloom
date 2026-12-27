//! An answer larger than one message of the bus is sent in numbered chunks and put together again by the asker: a long
//! guidance is delivered whole, never cut. Pure: the adapter moves the bytes and the marks.

use std::collections::BTreeMap;

/// The header that marks a chunk, `index/of`, the index from 0: `0/3`, `1/3`, `2/3`.
pub const HEADER: &str = "Ctxloom-Chunk";

/// What a message's own subject, headers and framing may take of a limit.
const OVERHEAD: usize = 4096;

/// The most of an answer that one message of a bus with `max_payload` takes.
pub fn chunk_size(max_payload: usize) -> usize {
    max_payload.saturating_sub(OVERHEAD).max(1)
}

/// `bytes` in pieces of at most `size`; at least one piece, which is empty for no bytes.
pub fn split(bytes: &[u8], size: usize) -> Vec<&[u8]> {
    if bytes.is_empty() {
        return vec![bytes];
    }
    bytes.chunks(size.max(1)).collect()
}

/// The mark of chunk `index` of `of`.
pub fn mark(index: usize, of: usize) -> String {
    format!("{index}/{of}")
}

/// The index and the count that a mark says.
pub fn parse(mark: &str) -> Option<(u32, u32)> {
    let (index, of) = mark.split_once('/')?;
    let (index, of) = (index.parse().ok()?, of.parse().ok()?);
    (of > 0 && index < of).then_some((index, of))
}

/// Why a chunk does not belong to the answer being put together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mismatch {
    /// It says another count than the chunks before it.
    Count,
}

/// Puts the chunks of one answer together, in whatever order they come and however often one comes.
#[derive(Debug, Default)]
pub struct Assembler {
    of: Option<u32>,
    parts: BTreeMap<u32, Vec<u8>>,
}

impl Assembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes chunk `index` of `of`; the whole answer, once every chunk is in. A chunk that came twice counts once.
    pub fn add(
        &mut self,
        index: u32,
        of: u32,
        bytes: Vec<u8>,
    ) -> Result<Option<Vec<u8>>, Mismatch> {
        if *self.of.get_or_insert(of) != of {
            return Err(Mismatch::Count);
        }
        self.parts.entry(index).or_insert(bytes);
        if self.parts.len() < of as usize {
            return Ok(None);
        }
        Ok(Some(
            std::mem::take(&mut self.parts)
                .into_values()
                .flatten()
                .collect(),
        ))
    }
}
