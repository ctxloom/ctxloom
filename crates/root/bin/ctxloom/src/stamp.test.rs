use std::path::{Path, PathBuf};

use super::*;

const TIME: &str = "20261111043015";

fn clean(version: &str, tags: &str) -> Result<Stamp, String> {
    compose(version, "abc1234", TIME, false, tags)
}

fn dirty(version: &str, tags: &str) -> Result<Stamp, String> {
    compose(version, "abc1234", TIME, true, tags)
}

#[test]
fn test_a_clean_untagged_tree_is_the_version_and_the_short_hash() {
    let stamp = clean("0.1.0", "").unwrap();
    assert_eq!(stamp.text, "v0.1.0-abc1234");
    assert!(!stamp.dirty);
}

#[test]
fn test_a_clean_tree_at_the_versions_tag_is_the_bare_version() {
    let stamp = clean("0.1.0", "v0.1.0\n").unwrap();
    assert_eq!(stamp.text, "v0.1.0");
    assert!(!stamp.dirty);
    // Other tags on the commit do not matter; this one does.
    let stamp = clean("0.1.0", "nightly\nv0.1.0\nv0.0.9\n").unwrap();
    assert_eq!(stamp.text, "v0.1.0");
}

#[test]
fn test_a_tag_that_is_not_the_versions_does_not_make_a_release() {
    for tags in [
        "v0.0.9\n",
        "v0.1.0-rc.1\n",
        "0.1.0\n",
        "xv0.1.0\n",
        "v0.1.00\n",
    ] {
        let stamp = clean("0.1.0", tags).unwrap();
        assert_eq!(stamp.text, "v0.1.0-abc1234", "{tags:?}");
    }
}

#[test]
fn test_a_dirty_tree_is_the_hash_then_the_build_time_and_no_dirty_word() {
    let stamp = dirty("0.1.0", "").unwrap();
    assert_eq!(stamp.text, "v0.1.0-abc1234-20261111T043015");
    assert!(stamp.dirty);
}

#[test]
fn test_a_dirty_tree_at_the_tag_is_still_dirty() {
    let stamp = dirty("0.1.0", "v0.1.0\n").unwrap();
    assert_eq!(stamp.text, "v0.1.0-abc1234-20261111T043015");
    assert!(stamp.dirty);
}

#[test]
fn test_a_pre_release_stays_between_the_version_and_the_hash() {
    let c = compose("1.2.3-pre1", "0f0f0f0", TIME, false, "").unwrap();
    assert_eq!(c.text, "v1.2.3-pre1-0f0f0f0");
    let d = compose("1.2.3-rc.1", "0f0f0f0", TIME, true, "").unwrap();
    assert_eq!(d.text, "v1.2.3-rc.1-0f0f0f0-20261111T043015");
    let tagged = compose("1.2.3-rc.1", "0f0f0f0", TIME, false, "v1.2.3-rc.1").unwrap();
    assert_eq!(tagged.text, "v1.2.3-rc.1");
}

#[test]
fn test_the_version_files_text_is_trimmed() {
    let stamp = clean(" 0.1.0\n", "").unwrap();
    assert_eq!(stamp.text, "v0.1.0-abc1234");
}

#[test]
fn test_a_build_time_not_fourteen_digits_is_refused() {
    for time in ["2026111104301", "202611110430155", "2026111104301x", ""] {
        let refused = compose("0.1.0", "abc1234", time, true, "").unwrap_err();
        assert!(refused.contains(&format!("`{time}`")), "{refused}");
    }
}

#[test]
fn test_a_composed_stamp_not_of_the_shape_is_refused() {
    // No commit (an unborn branch): there is no hash.
    let refused = compose("0.1.0", "", TIME, false, "").unwrap_err();
    assert!(refused.contains("v0.1.0-"), "{refused}");
    assert!(refused.contains("no commit"), "{refused}");
    assert!(compose("0.1", "abc1234", TIME, false, "").is_err());
    assert!(compose("0.1.0+build.5", "abc1234", TIME, false, "").is_err());
}

#[test]
fn test_the_short_hash_is_the_first_seven_hex_digits_of_the_commit() {
    let full = "ca0574969f3c1f0e5b0f1d6a0c2d6a52b3f5f6a7\n";
    assert_eq!(short_hash(full), "ca05749");
    assert_eq!(short_hash("abc"), "abc");
    assert_eq!(short_hash(""), "");
}

#[test]
fn test_a_unix_time_is_utc_year_to_second() {
    assert_eq!(utc_compact(0), "19700101000000");
    // 2026-11-11 04:30:15 UTC.
    assert_eq!(utc_compact(1_794_371_415), "20261111043015");
    // A leap day, and the second before the next day.
    assert_eq!(utc_compact(951_782_400), "20000229000000");
    assert_eq!(utc_compact(951_868_799), "20000229235959");
    // The turn of a non-leap century is not a leap year.
    assert_eq!(utc_compact(4_107_542_400), "21000301000000");
}

#[test]
fn test_a_stamp_needs_no_versionator() {
    // The build reads VERSION and git itself; no message tells anyone to install a tool.
    let refused = compose("0.1", "abc1234", TIME, false, "").unwrap_err();
    assert!(!refused.contains("versionator"), "{refused}");
}

#[test]
fn test_the_shape_accepts_all_three_forms() {
    for stamp in [
        // tagged
        "v0.1.0",
        "v1.2.3-rc.1",
        "v1.2.3-pre1",
        // clean
        "v0.1.0-abc1234",
        "v0.1.0-pre1-abc1234",
        "v0.1.0-rc.1-x-y-abc1234",
        // dirty
        "v0.1.0-abc1234-20261111T043015",
        "v0.1.0-pre1-abc1234-20261111T043015",
    ] {
        assert!(valid(stamp), "{stamp}");
    }
}

#[test]
fn test_the_shape_refuses_what_is_not_a_stamp() {
    for stamp in [
        "",
        "0.1.0",
        "0.1.0-abc1234",
        "v0.1.0-",
        "v0.1.0--abc1234",
        "v0.1-abc1234",
        "v0.1.0.4-abc1234",
        "v0..0-abc1234",
        "v0.x.0-abc1234",
        "v0.1.0+meta-abc1234",
        "v0.1.0-pre..1-abc1234",
        "v0.1.0-pre_1-abc1234",
        // the old dirty form, and a time with no hash
        "v0.1.0-abc1234-dirty",
        "v0.1.0-abc1234-20261111T043015-dirty",
        "v0.1.0-20261111T043015",
        "V0.1.0-abc1234",
        "V0.1.0",
    ] {
        assert!(!valid(stamp), "{stamp}");
    }
}

#[test]
fn test_a_missing_version_file_is_named() {
    let said = no_version_file(Path::new("/repo/VERSION"));
    assert!(said.contains("/repo/VERSION"), "{said}");
}

#[test]
fn test_a_git_directory_is_the_dot_git_directory() {
    assert_eq!(
        git_dir(Path::new("/repo"), None),
        Some(PathBuf::from("/repo/.git"))
    );
}

#[test]
fn test_a_worktree_dot_git_file_names_its_git_directory() {
    assert_eq!(
        git_dir(
            Path::new("/w/tree"),
            Some("gitdir: /main/.git/worktrees/tree\n")
        ),
        Some(PathBuf::from("/main/.git/worktrees/tree"))
    );
    assert_eq!(
        git_dir(
            Path::new("/w/tree"),
            Some("gitdir: ../main/.git/worktrees/t")
        ),
        Some(PathBuf::from("/w/tree/../main/.git/worktrees/t"))
    );
    assert_eq!(git_dir(Path::new("/w/tree"), Some("nonsense")), None);
    assert_eq!(git_dir(Path::new("/w/tree"), Some("gitdir:  ")), None);
}

#[test]
fn test_the_common_directory_is_commondir_or_the_git_directory() {
    let git = Path::new("/main/.git/worktrees/tree");
    assert_eq!(
        common_dir(git, Some("../..\n")),
        PathBuf::from("/main/.git/worktrees/tree/../..")
    );
    assert_eq!(
        common_dir(git, Some("/abs/.git")),
        PathBuf::from("/abs/.git")
    );
    assert_eq!(common_dir(git, None), git.to_path_buf());
    assert_eq!(common_dir(git, Some("  \n")), git.to_path_buf());
}

#[test]
fn test_an_empty_commondir_is_the_git_directory_exactly_not_joined() {
    // `Path` equality ignores a trailing separator; joining "" adds one.
    let git = Path::new("/main/.git/worktrees/tree");
    for blank in ["", "  \n"] {
        assert_eq!(common_dir(git, Some(blank)).as_os_str(), git.as_os_str());
    }
}

#[test]
fn test_head_names_its_branch_ref_or_none_when_detached() {
    assert_eq!(
        head_ref("ref: refs/heads/version/stamp\n"),
        Some("refs/heads/version/stamp")
    );
    assert_eq!(head_ref("1ec2efa9502dfa0b283a1935438a3678bb936500\n"), None);
}

#[test]
fn test_the_watched_git_files_are_head_index_the_ref_the_tags_and_packed_refs() {
    let watched = git_watched(Path::new("/g/wt"), Path::new("/g"), Some("refs/heads/main"));
    assert_eq!(
        watched,
        [
            PathBuf::from("/g/wt/HEAD"),
            PathBuf::from("/g/wt/index"),
            PathBuf::from("/g/packed-refs"),
            PathBuf::from("/g/refs/heads/main"),
            PathBuf::from("/g/refs/tags"),
        ]
    );
    assert_eq!(git_watched(Path::new("/g"), Path::new("/g"), None).len(), 4);
}

#[test]
fn test_tracked_files_are_the_nul_separated_listing_under_the_root() {
    assert_eq!(
        tracked(Path::new("/r"), b"a.rs\0dir/b c.rs\0"),
        [PathBuf::from("/r/a.rs"), PathBuf::from("/r/dir/b c.rs")]
    );
    assert!(tracked(Path::new("/r"), b"").is_empty());
}
