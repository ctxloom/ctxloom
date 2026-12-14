use super::{beside, source, HarpNotASegment, OwnerPlace, Source};

fn owner() -> OwnerPlace {
    OwnerPlace {
        output_dir: "/p/ctxloom/amber".to_string(),
        project_id: "calm-otter".to_string(),
    }
}

/// A child's outputs folder is its owner's sibling under the same outputs root, named by the
/// child's harp.
#[test]
fn test_a_childs_outputs_are_beside_its_owners() {
    assert_eq!(
        beside("/work/proj/ctxloom/amber-quiet-heron", "brisk-copper-moth"),
        Ok(Some("/work/proj/ctxloom/brisk-copper-moth".to_string()))
    );
    assert_eq!(
        beside("/work/proj/ctxloom/amber/", "kid"),
        Ok(Some("/work/proj/ctxloom/kid".to_string()))
    );
}

/// An owner that records no outputs folder, or one at the filesystem root, gives no folder.
#[test]
fn test_an_owner_with_no_folder_to_sit_beside_gives_none() {
    assert_eq!(beside("", "kid"), Ok(None));
    assert_eq!(beside("/", "kid"), Ok(None));
}

/// The harp is a client's choice: one that is no single ordinary segment would put the folder
/// outside the outputs root and is refused, by a typed error naming it.
#[test]
fn test_a_harp_that_is_not_one_segment_is_refused() {
    for harp in [
        "", ".", "..", "../x", "a/b", "/abs", "a\\b", "a\0b", "a:b", " a", "a ", "a\nb",
    ] {
        assert_eq!(
            beside("/p/ctxloom/amber", harp),
            Err(HarpNotASegment {
                harp: harp.to_string()
            }),
            "{harp:?}"
        );
    }
}

/// A child in its owner's project (the same project id) sits beside the owner, whatever path
/// the project is reached by.
#[test]
fn test_a_same_project_child_is_placed_beside_its_owner() {
    assert_eq!(
        source(Some(&owner()), "calm-otter", "kid"),
        Source::Owner(Ok(Some("/p/ctxloom/kid".to_string())))
    );
    assert_eq!(
        source(Some(&owner()), "calm-otter", ".."),
        Source::Owner(Err(HarpNotASegment {
            harp: "..".to_string()
        }))
    );
}

/// A child launched into another project reads that project's config; it is not put beside the
/// owner, whose folder is in a project with other rules.
#[test]
fn test_a_cross_project_child_takes_the_target_projects_config_not_the_owners_folder() {
    assert_eq!(
        source(Some(&owner()), "far-heron", "kid"),
        Source::TargetConfig
    );
    assert_eq!(source(None, "calm-otter", "kid"), Source::TargetConfig);
}
