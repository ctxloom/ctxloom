//! The sentences of the feature files, and what each does. A sentence is matched by its words alone, whatever its keyword;
//! the first that matches runs. A sentence that none matches fails its scenario as `no step`, which no scenario may end with.

mod agents;
mod facts;
mod given;
mod then;
mod when;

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
    pub source: String,
}

/// Adds a sentence to the table: `@Q` in the pattern is a quoted text, one group; the pattern is the whole sentence.
pub fn sentence(table: &mut Vec<Sentence>, pattern: &str, run: Handler) {
    let source = format!("^{}$", pattern.replace("@Q", r#""([^"]*)""#));
    let re = Regex::new(&source).unwrap_or_else(|e| panic!("sentence {pattern}: {e}"));
    table.push(Sentence { re, run, source });
}

fn table() -> &'static [Sentence] {
    static TABLE: OnceLock<Vec<Sentence>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = Vec::new();
        // The specific first: what looks at (then), what does (when), and last what sets up, whose "its agent ..." takes the rest.
        then::add(&mut table);
        when::add(&mut table);
        given::add(&mut table);
        table
    })
}

/// Whether some sentence has a step.
pub fn has_step(text: &str) -> bool {
    table().iter().any(|s| s.re.is_match(text))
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
            return (sentence.run)(world, &args);
        }
    }
    Err(Failure::new(Why::NoStep, format!("no step for: {text}")))
}
