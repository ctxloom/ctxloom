//! The checkouts' loadout source.

use run_application::LoadoutSource;

use super::CheckoutLoadouts;

/// Over a record that holds no tree, a run's loadout keeps the plan's names
/// and names no tree and no file.
#[test]
fn test_an_empty_record_leaves_the_plans_names_alone() {
    let source = CheckoutLoadouts {
        checkouts: library_checkout::LibraryCheckouts::default(),
    };
    let named = runs::Loadout {
        agent: "dev".to_string(),
        profiles: vec!["p".to_string()],
        bundles: vec!["demo".to_string()],
        ..runs::Loadout::default()
    };
    let loaded = source.snapshot("proj")(named.clone());
    assert_eq!(loaded, named);
}
