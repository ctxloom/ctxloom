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
    match (site.retired, site.attached) {
        (true, _) => writeln!(out, "  record: retired; nothing attaches to it again")?,
        (false, true) => writeln!(out, "  record: a station holds it")?,
        (false, false) => writeln!(out, "  record: no station holds it")?,
    }
    match running {
        None => Ok(()),
        Some(true) => writeln!(out, "  station: running"),
        Some(false) => writeln!(out, "  station: none running"),
    }
}
