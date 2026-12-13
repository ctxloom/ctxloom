use super::{beside, source, Source};

/// A child's outputs folder is its owner's sibling under the same outputs root, named by the
/// child's harp.
#[test]
fn test_a_childs_outputs_are_beside_its_owners() {
    assert_eq!(
        beside("/work/proj/ctxloom/amber-quiet-heron", "brisk-copper-moth").as_deref(),
        Some("/work/proj/ctxloom/brisk-copper-moth")
    );
    assert_eq!(
        beside("/work/proj/ctxloom/amber/", "kid").as_deref(),
        Some("/work/proj/ctxloom/kid")
    );
}

/// An owner that records no outputs folder, or one at the filesystem root, gives no folder.
#[test]
fn test_an_owner_with_no_folder_to_sit_beside_gives_none() {
    assert_eq!(beside("", "kid"), None);
    assert_eq!(beside("/", "kid"), None);
    assert_eq!(beside("/work/amber", ""), None);
}

/// A child in its owner's project sits beside the owner.
#[test]
fn test_a_same_project_child_is_placed_beside_its_owner() {
    assert_eq!(
        source(Some(("/p/ctxloom/amber", "/p")), "/p", "kid"),
        Source::Owner(Some("/p/ctxloom/kid".to_string()))
    );
}

/// A child launched into another project reads that project's config; it is not put beside the
/// owner, whose folder is in a project with other rules.
#[test]
fn test_a_cross_project_child_takes_the_target_projects_config_not_the_owners_folder() {
    assert_eq!(
        source(Some(("/p/ctxloom/amber", "/p")), "/other", "kid"),
        Source::TargetConfig
    );
    assert_eq!(source(None, "/p", "kid"), Source::TargetConfig);
}
