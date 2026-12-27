//! cucumber 0.21's parser for one feature file, except that an outline's placeholder whose name holds a space (`<a run is started>`)
//! is filled from its column like any other. cucumber expands only `<[^>\s]+>`, so before it expands the examples each such
//! column is renamed; the feature's text is never changed. As the old acceptance suite's `SpacedPlaceholders`, which is test code
//! of the old workspace and cannot be linked.

use std::path::Path;

use cucumber::gherkin::{Feature, GherkinEnv, Scenario};

#[derive(Clone, Copy, Debug, Default)]
pub struct SpacedPlaceholders;

impl<I: AsRef<Path>> cucumber::Parser<I> for SpacedPlaceholders {
    type Cli = cucumber::cli::Empty;
    type Output = futures::stream::Iter<std::vec::IntoIter<cucumber::parser::Result<Feature>>>;

    fn parse(self, input: I, _: Self::Cli) -> Self::Output {
        use cucumber::feature::Ext as _;
        let parsed = Feature::parse_path(input.as_ref(), GherkinEnv::default())
            .map_err(cucumber::parser::Error::from)
            .and_then(|feature| {
                join_spaced_placeholders(feature)
                    .expand_examples()
                    .map_err(cucumber::parser::Error::from)
            });
        futures::stream::iter(vec![parsed])
    }
}

/// The feature with every outline's spaced column names joined (`result count` becomes `result_count`), and each `<result count>`
/// in the outline's name, steps, docstrings and table cells with it.
pub fn join_spaced_placeholders(mut feature: Feature) -> Feature {
    for scenario in feature.scenarios.iter_mut().chain(
        feature
            .rules
            .iter_mut()
            .flat_map(|r| r.scenarios.iter_mut()),
    ) {
        join_in_scenario(scenario);
    }
    feature
}

fn join_in_scenario(scenario: &mut Scenario) {
    let headers: Vec<String> = scenario
        .examples
        .iter()
        .filter_map(|ex| ex.table.as_ref()?.rows.first())
        .flatten()
        .cloned()
        .collect();
    let mut taken: std::collections::BTreeSet<String> = headers.iter().cloned().collect();
    let mut renames: Vec<(String, String)> = Vec::new();
    for header in &headers {
        if !header.chars().any(char::is_whitespace) || renames.iter().any(|(old, _)| old == header)
        {
            continue;
        }
        let mut joined = header.split_whitespace().collect::<Vec<_>>().join("_");
        while taken.contains(&joined) {
            joined.push('_');
        }
        taken.insert(joined.clone());
        renames.push((header.clone(), joined));
    }
    if renames.is_empty() {
        return;
    }
    let rename = |text: &mut String| {
        for (old, new) in &renames {
            let from = format!("<{old}>");
            if text.contains(&from) {
                *text = text.replace(&from, &format!("<{new}>"));
            }
        }
    };
    rename(&mut scenario.name);
    for step in &mut scenario.steps {
        rename(&mut step.value);
        if let Some(doc) = step.docstring.as_mut() {
            rename(doc);
        }
        for cell in step
            .table
            .iter_mut()
            .flat_map(|t| t.rows.iter_mut().flatten())
        {
            rename(cell);
        }
    }
    for header in scenario
        .examples
        .iter_mut()
        .filter_map(|ex| ex.table.as_mut()?.rows.first_mut())
        .flatten()
    {
        if let Some((_, new)) = renames.iter().find(|(old, _)| old == header) {
            *header = new.clone();
        }
    }
}
