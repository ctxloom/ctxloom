//! The text renderings.

use std::io::{self, Write};

use daemon_proto::v1;

/// The site's record and whether a station is running here, each on its own line, said apart.
pub(crate) fn status(
    site: &v1::GetSiteStatusResponse,
    running: Option<bool>,
    out: &mut dyn Write,
) -> io::Result<()> {
    writeln!(out, "Site {}", site.site)?;
    match site.attached_at.is_some() {
        true => writeln!(out, "  record: a station holds it")?,
        false => writeln!(out, "  record: no station holds it")?,
    }
    match running {
        None => Ok(()),
        Some(true) => writeln!(out, "  station: running"),
        Some(false) => writeln!(out, "  station: none running"),
    }
}
