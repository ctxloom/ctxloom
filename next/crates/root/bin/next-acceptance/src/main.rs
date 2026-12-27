//! The scenarios of the new daemon and runner: `next-acceptance` runs those that are expected to pass; `next-acceptance pending`
//! runs those still tagged `@pending`, and shows for each group how many are red and why. A pending scenario that passes, and a
//! scenario that ends for want of a step, fail the run.

#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "this program's output is its report"
)]

use next_acceptance::runner::{features_dir, report, run, Selection};

fn main() {
    let pending = std::env::args().nth(1).is_some_and(|a| a == "pending");
    let selection = if pending {
        Selection::Pending
    } else {
        Selection::Ready
    };
    let outcomes = run(&features_dir(), selection);
    let (text, problems) = report(&outcomes, selection);
    print!("{text}");
    if pending && std::env::args().any(|a| a == "--why") {
        for o in outcomes.iter().filter(|o| !o.passed) {
            println!("{:?} {} :: {}", o.group, o.id(), o.message);
        }
    }
    for problem in &problems {
        eprintln!("{problem}");
    }
    if !problems.is_empty() {
        std::process::exit(1);
    }
}
