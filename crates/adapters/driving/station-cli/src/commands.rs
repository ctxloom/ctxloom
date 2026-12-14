//! The command's shape.

use clap::{Arg, Command};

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
        .about("Look at this machine's station")
        .long_about(
            "A site's station is the one process that serves its hooks and does its \
             housekeeping. Which process it is is decided by a lock the station holds on a \
             file in the site for as long as it lives: the system frees it the moment the \
             station dies, and a second station is refused while one holds it. `status` says \
             what the daemon records and whether a station is running. A station that hangs \
             is ended by killing its process; the next station then takes the site.",
        )
        .subcommand(status())
}

fn status() -> Command {
    Command::new("status")
        .about("Say whether a station holds the site, and whether one is running")
        .long_about(
            "Say what the daemon records of the site's station (whether a station holds it, \
             and when it attached) and whether a station is running here: whether one holds \
             the site's lock and has published an address. The record and the probe can \
             differ: a station killed outright is held in the record until the next station \
             attaches, and its lock is already free.",
        )
        .after_help("Examples:\n  ctxloom station status\n  ctxloom station status --format json")
        .arg(site())
}
