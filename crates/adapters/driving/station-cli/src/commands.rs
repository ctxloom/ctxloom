//! The command's shape.

use clap::{Arg, ArgAction, Command};

/// The nouns this crate adds to the command line.
pub fn nouns() -> Vec<Command> {
    vec![station()]
}

fn site() -> Arg {
    Arg::new("site")
        .long("site")
        .value_name("SITE")
        .help("The site's id (this machine's own when omitted)")
}

fn station() -> Command {
    Command::new("station")
        .about("Look at, and take over, this machine's station")
        .long_about(
            "A site's station is the one process that serves its hooks and does its \
             housekeeping; the daemon holds its attachment, and only one station holds it \
             at a time. `status` says who holds it and whether it is alive; `takeover` is \
             the way past a station that hangs. Neither destroys anything: a takeover ends \
             an attachment, never a record.",
        )
        .subcommand(status())
        .subcommand(takeover())
}

fn status() -> Command {
    Command::new("status")
        .about("Say whether a station holds the site, and whether it answers")
        .long_about(
            "Say what the daemon records of the site's station (its epoch, whether a station \
             holds it, how long ago its holder last renewed) and whether anything answers at \
             the address the station published. The record and the probe can differ: a \
             station that died without retracting its address is held in the record until \
             its attachment lapses, and its address answers nothing.",
        )
        .after_help("Examples:\n  ctxloom station status\n  ctxloom station status --format json")
        .arg(site())
}

fn takeover() -> Command {
    Command::new("takeover")
        .about("Take the site's attachment for a new station")
        .long_about(
            "Attach a new station to the site, ending the attachment of the old one: past a \
             lapse (its holder silent for longer than its time) at once, and while it still \
             renews only with --even-if-live. A hung station that still renews is the case \
             for it. The old station learns its epoch is stale at its next renewal and \
             stops itself. Asking twice is one takeover. Destroys no record.",
        )
        .after_help(
            "Examples:\n  ctxloom station takeover\n  ctxloom station takeover --even-if-live",
        )
        .arg(site())
        .arg(
            Arg::new("even-if-live")
                .long("even-if-live")
                .action(ArgAction::SetTrue)
                .help("Take it from a station that still renews (a hung one)"),
        )
}
