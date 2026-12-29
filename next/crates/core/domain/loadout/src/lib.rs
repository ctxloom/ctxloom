//! What an agent is given of its role's guidance, as items. Each fragment is one item: a block that carries the fragment's name,
//!
//! ```text
//! <fragment name="testing#tdd">
//! the text
//! </fragment>
//! ```
//!
//! The name is `bundle#fragment` (the short form) where that is unique among the fragments given to this agent, else the fragment's full
//! reference. The attribute is escaped; a `</fragment>` in the text itself is escaped, and nothing else in the text is touched.
//!
//! The fragments come in the order that a sorting function gives, handed in where the texts are put together, so that another can take its
//! place. In step 1 it is today's order ([`todays_order`]); step 3 changes it.

use std::collections::{BTreeMap, BTreeSet};

/// One fragment as the library gives it: the reference it was asked for by (as qualified) and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fragment {
    pub reference: String,
    pub text: String,
}

/// One item of an agent's guidance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The name in the block.
    pub name: String,
    /// The fragment's full reference, which the name stands for.
    pub reference: String,
    /// The whole block, as the agent is given it.
    pub block: String,
}

/// The sorting function: the fragments in the order that they are given.
pub type Order = fn(Vec<Fragment>) -> Vec<Fragment>;

/// Today's order: the one the library composes them in, which is the order they come in.
pub fn todays_order(fragments: Vec<Fragment>) -> Vec<Fragment> {
    fragments
}

/// The short name of a reference: `bundle#fragment`. `ctxloom+local:project#fragments/tone` is `project#tone`, and
/// `ctxloom+git://host/owner/repo//bundles/testing#fragments/tdd` is `testing#tdd`; a reference that has no `#` is its own short name.
pub fn short_name(reference: &str) -> String {
    let Some((bundle, item)) = reference.split_once('#') else {
        return reference.to_owned();
    };
    let bundle = bundle
        .rsplit(['/', ':'])
        .find(|part| !part.is_empty())
        .unwrap_or(bundle);
    let item = item.strip_prefix("fragments/").unwrap_or(item);
    format!("{bundle}#{item}")
}

/// The attribute's text: the five characters that XML escapes.
fn escape_attribute(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// A fragment's block: the name, a newline, the text, a newline, the end tag. A `</fragment>` inside the text is written `&lt;/fragment>`.
pub fn block(name: &str, text: &str) -> String {
    format!(
        "<fragment name=\"{}\">\n{}\n</fragment>",
        escape_attribute(name),
        text.replace("</fragment>", "&lt;/fragment>")
    )
}

/// The items for `fragments` in the order `order` gives. `kept` is what a running agent was given before: a fragment that had a name
/// keeps it, so that its block, given again after a correction, is recognisable by the same name even where the short name has stopped
/// being unique since (two fragments of the same short name that came into the library later). A fragment that is new takes the short
/// name if no other fragment, new or kept, has it, else its full reference.
pub fn items(fragments: Vec<Fragment>, order: Order, kept: &BTreeMap<String, String>) -> Vec<Item> {
    let ordered = order(fragments);
    let taken: BTreeSet<&str> = ordered
        .iter()
        .filter_map(|f| kept.get(&f.reference).map(String::as_str))
        .collect();
    let mut short_of: BTreeMap<String, usize> = BTreeMap::new();
    for fragment in ordered.iter().filter(|f| !kept.contains_key(&f.reference)) {
        *short_of.entry(short_name(&fragment.reference)).or_default() += 1;
    }
    ordered
        .iter()
        .map(|fragment| {
            let short = short_name(&fragment.reference);
            let name = match kept.get(&fragment.reference) {
                Some(name) => name.clone(),
                None if short_of[&short] == 1 && !taken.contains(short.as_str()) => short,
                None => fragment.reference.clone(),
            };
            Item {
                block: block(&name, &fragment.text),
                name,
                reference: fragment.reference.clone(),
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
