//! The text renderings: the key's public id and where the file is, never the
//! key.

use std::io::{self, Write};

use daemon_proto::v1;

pub(crate) fn exported(
    project: &str,
    file: &str,
    answer: &v1::ExportSealKeyResponse,
    out: &mut dyn Write,
) -> io::Result<()> {
    writeln!(
        out,
        "Exported the seal key {} of {project} to {file}.",
        answer.key_id
    )
}

pub(crate) fn imported(
    project: &str,
    answer: &v1::ImportSealKeyResponse,
    out: &mut dyn Write,
) -> io::Result<()> {
    match answer.installed {
        true => writeln!(
            out,
            "Installed the seal key {} of {project}.",
            answer.key_id
        ),
        false => writeln!(
            out,
            "{project} already has the seal key {}; nothing changed.",
            answer.key_id
        ),
    }
}

#[cfg(feature = "purge")]
pub(crate) fn replaced(
    project: &str,
    answer: &v1::ReplaceSealKeyResponse,
    out: &mut dyn Write,
) -> io::Result<()> {
    writeln!(
        out,
        "Replaced the seal key of {project}: it is now {}.",
        answer.key_id
    )
}
