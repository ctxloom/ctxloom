//! The text rendering: where the export is and what it holds.

use std::io::{self, Write};

use daemon_proto::v1;

pub(crate) fn exported(answer: &v1::ExportStoreResponse, out: &mut dyn Write) -> io::Result<()> {
    writeln!(
        out,
        "Exported the store to {}: {} rows of {} streams, {} folded ({}).",
        answer.path,
        answer.records,
        answer.streams,
        answer.digested,
        answer.files.join(", ")
    )
}
