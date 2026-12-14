//! The text renderings.

use std::io::{self, Write};

use daemon_proto::v1;

use crate::Endpoint;

/// The site's record and what answers at its address, each on its own line, said apart.
pub(crate) fn status(
    site: &v1::GetSiteStatusResponse,
    endpoint: Option<&Endpoint>,
    out: &mut dyn Write,
) -> io::Result<()> {
    writeln!(out, "Site {}", site.site)?;
    match (site.retired, site.attached) {
        (true, _) => writeln!(out, "  record: retired; nothing attaches to it again")?,
        (false, true) => writeln!(out, "  record: a station holds it")?,
        (false, false) => writeln!(out, "  record: no station holds it")?,
    }
    match endpoint {
        None => Ok(()),
        Some(Endpoint::Listening { host, port }) => {
            writeln!(out, "  station: running, listening at {host}:{port}")
        }
        Some(Endpoint::Unpublished) => writeln!(out, "  station: none running"),
        Some(Endpoint::Unreadable) => {
            writeln!(
                out,
                "  station: running, its endpoint file names no loopback address"
            )
        }
    }
}
