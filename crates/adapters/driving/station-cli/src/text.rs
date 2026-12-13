//! The text renderings.

use std::io::{self, Write};

use daemon_proto::v1;

use crate::Endpoint;

/// The site's record, its holder's liveness and what answers at its address, each on its own
/// line, said apart.
pub(crate) fn status(
    site: &v1::GetSiteStatusResponse,
    endpoint: Option<&Endpoint>,
    out: &mut dyn Write,
) -> io::Result<()> {
    writeln!(out, "Site {}", site.site)?;
    match (site.retired, site.attached, site.epoch) {
        (true, _, _) => writeln!(out, "  record: retired; nothing attaches to it again")?,
        (false, true, epoch) => {
            writeln!(
                out,
                "  record: a station holds it at epoch {epoch} (time {} s)",
                site.ttl_seconds
            )?;
            match (site.renewed_seconds_ago, site.silent) {
                (Some(ago), false) => writeln!(out, "  holder: renewed {ago} s ago")?,
                (Some(ago), true) => {
                    writeln!(
                        out,
                        "  holder: silent, last renewed {ago} s ago; a lapse is due"
                    )?;
                }
                (None, true) => writeln!(
                    out,
                    "  holder: silent, not heard since the daemon started; a lapse is due"
                )?,
                (None, false) => writeln!(out, "  holder: not heard since the daemon started")?,
            }
        }
        (false, false, 0) => writeln!(out, "  record: no station holds it; none ever attached")?,
        (false, false, epoch) => writeln!(
            out,
            "  record: no station holds it; the last held it at epoch {epoch}"
        )?,
    }
    match endpoint {
        None => Ok(()),
        Some(Endpoint::Listening { host, port }) => {
            writeln!(out, "  endpoint: listening at {host}:{port}")
        }
        Some(Endpoint::Stale { host, port }) => writeln!(
            out,
            "  endpoint: stale, nothing answers at {host}:{port} (a station that died without retracting it)"
        ),
        Some(Endpoint::Unpublished) => writeln!(out, "  endpoint: none published"),
        Some(Endpoint::Unreadable) => {
            writeln!(out, "  endpoint: its file names no loopback address")
        }
    }
}

/// What a takeover did.
pub(crate) fn taken_over(
    taken: &v1::TakeOverStationResponse,
    out: &mut dyn Write,
) -> io::Result<()> {
    if taken.duplicate {
        // Said from the site, not asserted: a request seen again did take effect
        // (the attachment names it), and what is true now is the site's.
        return match taken.attached {
            true => writeln!(
                out,
                "This takeover was seen before and took effect: the site is held at epoch {}; nothing more was done.",
                taken.epoch
            ),
            false => writeln!(
                out,
                "This takeover was seen before and took effect: no station holds the site now (last at epoch {}); nothing more was done.",
                taken.epoch
            ),
        };
    }
    match taken.ended_epoch {
        Some(ended) => writeln!(
            out,
            "Took the site: a new station attached at epoch {}; the station at epoch {ended} learns it is superseded at its next renewal and stops.",
            taken.epoch
        ),
        None => writeln!(
            out,
            "A new station attached at epoch {}; no station held the site.",
            taken.epoch
        ),
    }
}
