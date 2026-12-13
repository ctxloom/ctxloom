use super::beside;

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
