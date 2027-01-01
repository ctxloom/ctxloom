//! The sentences of the feature files, and what each does. A sentence is matched by its words alone, whatever its keyword;
//! the first that matches runs. A sentence that none matches fails its scenario as `no step`, which no scenario may end with.

mod agents;
mod asks;
mod clear;
mod companions;
mod containers;
mod distil;
mod facts;
pub mod files;
mod given;
mod gives;
mod library;
mod limits;
mod looking;
mod mailbox;
mod more;
mod one_off;
mod profiles;
mod shown;
mod then;
mod titles;
mod travel;
mod upgrades;
mod watch;
mod when;
mod workers;

use std::sync::OnceLock;

use cucumber::codegen::Regex;

use crate::reasons::{Check, Failure, Why};
use crate::world::World;

/// What a sentence's pattern captured, group by group; a group that did not take part is empty.
pub struct Args(Vec<String>);

impl Args {
    pub fn get(&self, i: usize) -> &str {
        self.0.get(i).map_or("", String::as_str)
    }

    /// A single group, for a sentence that hands its words on.
    pub fn of(text: &str, at: usize) -> Args {
        let mut groups = vec![String::new(); at + 1];
        groups[at] = text.to_string();
        Args(groups)
    }

    pub fn n(&self, i: usize) -> usize {
        self.get(i).trim().parse().unwrap_or(0)
    }
}

pub type Handler = fn(&mut World, &Args) -> Check;

pub struct Sentence {
    re: Regex,
    run: Handler,
    /// For a sentence that hands its words to a grammar of its own: whether those words are in the grammar, without running them.
    check: Option<fn(&Args) -> Check>,
    pub source: String,
}

/// Adds a sentence to the table: `@Q` in the pattern is a quoted text, one group; the pattern is the whole sentence.
pub fn sentence(table: &mut Vec<Sentence>, pattern: &str, run: Handler) {
    let source = format!("^{}$", pattern.replace("@Q", r#""([^"]*)""#));
    let re = Regex::new(&source).unwrap_or_else(|e| panic!("sentence {pattern}: {e}"));
    table.push(Sentence {
        re,
        run,
        check: None,
        source,
    });
}

/// As [`sentence`], with a `check` that says whether the words the sentence hands on are known, and does nothing else.
pub fn sentence_checked(
    table: &mut Vec<Sentence>,
    pattern: &str,
    run: Handler,
    check: fn(&Args) -> Check,
) {
    sentence(table, pattern, run);
    if let Some(last) = table.last_mut() {
        last.check = Some(check);
    }
}

fn table() -> &'static [Sentence] {
    static TABLE: OnceLock<Vec<Sentence>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = Vec::new();
        // The specific first: what looks at (then), what does (when), and last what sets up, whose "its agent ..." takes the rest.
        mailbox::add(&mut table);
        containers::add(&mut table);
        looking::add(&mut table);
        companions::add(&mut table);
        files::add(&mut table);
        library::add(&mut table);
        distil::add(&mut table);
        travel::add(&mut table);
        profiles::add(&mut table);
        gives::add(&mut table);
        titles::add(&mut table);
        clear::add(&mut table);
        upgrades::add(&mut table);
        shown::add(&mut table);
        asks::add(&mut table);
        limits::add(&mut table);
        one_off::add(&mut table);
        workers::add(&mut table);
        watch::add(&mut table);
        then::add(&mut table);
        more::add(&mut table);
        when::add(&mut table);
        given::add(&mut table);
        table
    })
}

/// Whether the sentence has a step, and the words it hands to a grammar are in it: nothing is run, nothing is started.
pub fn validate(text: &str) -> Check {
    for sentence in table() {
        if let Some(found) = sentence.re.captures(text) {
            let args = Args(
                (0..found.len())
                    .map(|i| {
                        found
                            .get(i)
                            .map_or(String::new(), |m| m.as_str().to_string())
                    })
                    .collect(),
            );
            return sentence.check.map_or(Ok(()), |check| check(&args));
        }
    }
    Err(Failure::new(Why::NoStep, format!("no step for: {text}")))
}

/// Runs the step of `text`.
pub fn dispatch(world: &mut World, text: &str) -> Check {
    for sentence in table() {
        if let Some(found) = sentence.re.captures(text) {
            let args = Args(
                (0..found.len())
                    .map(|i| {
                        found
                            .get(i)
                            .map_or(String::new(), |m| m.as_str().to_string())
                    })
                    .collect(),
            );
            let began = std::time::Instant::now();
            let done = (sentence.run)(world, &args);
            // [inferred] `NEXT_ACCEPTANCE_TIMES` also names each step that took two seconds or more, so that a slow group shows where.
            if std::env::var_os("NEXT_ACCEPTANCE_TIMES").is_some() && began.elapsed().as_secs() >= 2
            {
                eprintln!("  {:>6.1}s step: {text}", began.elapsed().as_secs_f32());
            }
            return done;
        }
    }
    use crate::groups::Group;
    match world.group {
        Some(Group::G4 | Group::G5 | Group::Out | Group::Workers | Group::Library) => Err(
            Failure::new(Why::OutOfSlice, format!("step not written yet: {text}")),
        ),
        _ => Err(Failure::new(Why::NoStep, format!("no step for: {text}"))),
    }
}
