use super::*;

/// A changed line is shown as a unified-diff hunk with its surrounding context lines.
#[test]
fn test_a_changed_line_is_shown_with_its_context() {
    assert_eq!(
        unified_diff("p", "a\nb\nc\n", "a\nB\nc\n"),
        "--- a/p\n+++ b/p\n@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n"
    );
}

/// Identical texts, including two empty ones, produce no diff at all.
#[test]
fn test_the_same_text_has_no_diff() {
    assert_eq!(unified_diff("p", "a\nb\n", "a\nb\n"), "");
    assert_eq!(unified_diff("p", "", ""), "");
}

/// A file added from nothing is a hunk of only added lines, as for a first pin.
#[test]
fn test_a_file_that_is_added_is_all_plus_lines() {
    assert_eq!(
        unified_diff("s.sh", "", "#!/bin/sh\necho SCRIPT-ONE\n"),
        "--- a/s.sh\n+++ b/s.sh\n@@ -0,0 +1,2 @@\n+#!/bin/sh\n+echo SCRIPT-ONE\n"
    );
}

/// A file removed to nothing is a hunk of only removed lines.
#[test]
fn test_a_file_that_is_removed_is_all_minus_lines() {
    assert_eq!(
        unified_diff("s.sh", "x\ny\n", ""),
        "--- a/s.sh\n+++ b/s.sh\n@@ -1,2 +0,0 @@\n-x\n-y\n"
    );
}

/// Context is three lines either side, and changes further apart than that become separate hunks.
#[test]
fn test_context_is_three_lines_and_far_apart_changes_are_two_hunks() {
    let before: String = (1..=20).map(|n| format!("l{n}\n")).collect();
    let after = before.replace("l2\n", "L2\n").replace("l18\n", "L18\n");
    let diff = unified_diff("p", &before, &after);
    assert_eq!(
        diff,
        "--- a/p\n+++ b/p\n@@ -1,5 +1,5 @@\n l1\n-l2\n+L2\n l3\n l4\n l5\n@@ -15,6 +15,6 @@\n l15\n l16\n l17\n-l18\n+L18\n l19\n l20\n"
    );
}

/// Changes close enough for their context to meet share one hunk.
#[test]
fn test_changes_within_context_of_each_other_share_a_hunk() {
    let before: String = (1..=10).map(|n| format!("l{n}\n")).collect();
    let after = before.replace("l3\n", "L3\n").replace("l7\n", "L7\n");
    let diff = unified_diff("p", &before, &after);
    assert_eq!(diff.matches("@@ -").count(), 1, "{diff}");
    assert!(
        diff.contains("-l3\n+L3\n l4\n l5\n l6\n-l7\n+L7\n"),
        "{diff}"
    );
}

/// An inserted line is shown with its context, and a missing final newline is not counted as a change of lines.
#[test]
fn test_an_inserted_line_and_a_missing_final_newline() {
    assert_eq!(
        unified_diff("p", "a\nc\n", "a\nb\nc\n"),
        "--- a/p\n+++ b/p\n@@ -1,2 +1,3 @@\n a\n+b\n c\n"
    );
    assert_eq!(
        unified_diff("p", "a\nb", "a\nb\n"),
        "",
        "a missing final newline is not a change of lines"
    );
}

fn numbered(prefix: &str, count: usize) -> Vec<String> {
    (0..count).map(|n| format!("{prefix}{n}")).collect()
}

fn text(lines: &[String]) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// Hunk headers carry the right line numbers when the changes follow a long common start, matching `diff -U3`.
#[test]
fn test_changes_after_a_common_start_keep_their_line_numbers() {
    let before = "p1\np2\np3\np4\np5\nkeep1\nold1\nkeep2\nkeep3\nold2\nkeep4\ns1\ns2\ns3\ns4\ns5\n";
    let after = "p1\np2\np3\np4\np5\nkeep1\nnew1\nnew1b\nkeep2\nkeep3\nkeep4\ns1\ns2\ns3\ns4\ns5\n";
    assert_eq!(
        unified_diff("p", before, after),
        "--- a/p\n+++ b/p\n@@ -4,10 +4,10 @@\n p4\n p5\n keep1\n-old1\n+new1\n+new1b\n keep2\n keep3\n-old2\n keep4\n s1\n s2\n"
    );
}

/// Lines the two texts share between changes are kept as context inside the hunk rather than split out.
#[test]
fn test_lines_in_common_between_changes_are_kept_as_context() {
    let before = "h1\nh2\nh3\nh4\na\nx\nb\ny\nc\nz\nt1\nt2\nt3\nt4\n";
    let after = "h1\nh2\nh3\nh4\na\nb\nq\nc\nz\nw\nt1\nt2\nt3\nt4\n";
    assert_eq!(
        unified_diff("p", before, after),
        "--- a/p\n+++ b/p\n@@ -3,11 +3,11 @@\n h3\n h4\n a\n-x\n b\n-y\n+q\n c\n z\n+w\n t1\n t2\n t3\n"
    );
}

/// A hunk range of one line is written without its length, as unified diff does.
#[test]
fn test_a_one_line_range_is_written_without_its_length() {
    assert_eq!(
        unified_diff("p", "a\n", "b\n"),
        "--- a/p\n+++ b/p\n@@ -1 +1 @@\n-a\n+b\n"
    );
}

/// When lines are added or removed before a common end, the old and new range lengths differ and each side is numbered correctly.
#[test]
fn test_lines_added_or_removed_before_a_common_end_are_numbered_on_each_side() {
    assert_eq!(
        unified_diff("p", "a\nb\nc\nd\ne\n", "a\nb\nX\nY\nc\nd\ne\n"),
        "--- a/p\n+++ b/p\n@@ -1,5 +1,7 @@\n a\n b\n+X\n+Y\n c\n d\n e\n"
    );
    assert_eq!(
        unified_diff("p", "a\nb\nX\nY\nc\nd\ne\n", "a\nb\nc\nd\ne\n"),
        "--- a/p\n+++ b/p\n@@ -1,7 +1,5 @@\n a\n b\n-X\n-Y\n c\n d\n e\n"
    );
}

/// Texts come from remote trees and are untrusted, so a large pair with nothing in common is given up on at the deadline yet the diff still rebuilds both texts exactly.
#[test]
fn test_a_pathological_pair_finishes_and_still_rebuilds_both_texts() {
    let before = numbered("old", 60_000);
    let after = numbered("new", 60_000);
    // Sixty thousand lines each side with nothing in common is minutes of
    // Myers: this returns only because of the deadline.
    let diff = unified_diff("p", &text(&before), &text(&after));
    let (b, a): (Vec<&str>, Vec<&str>) = (
        before.iter().map(String::as_str).collect(),
        after.iter().map(String::as_str).collect(),
    );
    assert_eq!(apply(&b, &diff, Side::Forward), a);
    assert_eq!(apply(&a, &diff, Side::Backward), b);
}

/// A middle with nothing in common still sits between the common start and end, with three lines of context each side counted in the hunk's ranges.
#[test]
fn test_a_replaced_middle_keeps_three_lines_of_context_each_side() {
    let mut before = vec![
        "s1".to_string(),
        "s2".to_string(),
        "s3".to_string(),
        "s4".to_string(),
    ];
    let mut after = before.clone();
    before.extend(numbered("old", 2001));
    after.extend(numbered("new", 2001));
    let tail = ["e1", "e2", "e3", "e4"].map(String::from);
    before.extend(tail.clone());
    after.extend(tail);
    let diff = unified_diff("p", &text(&before), &text(&after));
    assert!(
        diff.starts_with("--- a/p\n+++ b/p\n@@ -2,2007 +2,2007 @@\n s2\n s3\n s4\n-old0\n"),
        "{}",
        &diff[..diff.len().min(120)]
    );
    assert!(
        diff.ends_with("+new2000\n e1\n e2\n e3\n"),
        "{}",
        &diff[diff.len().saturating_sub(60)..]
    );
}

/// The length of a longest common subsequence, worked out the slow way.
fn lcs_len(a: &[&str], b: &[&str]) -> usize {
    match (a.split_first(), b.split_first()) {
        (Some((x, a_rest)), Some((y, b_rest))) => {
            if x == y {
                1 + lcs_len(a_rest, b_rest)
            } else {
                lcs_len(a_rest, b).max(lcs_len(a, b_rest))
            }
        }
        _ => 0,
    }
}

/// Which text a diff is applied to: `Forward` takes `before` to `after`,
/// `Backward` takes `after` back to `before`.
#[derive(Clone, Copy)]
enum Side {
    Forward,
    Backward,
}

/// `base` with the hunks of `diff` applied, by the line numbers the hunk
/// headers give and checking each context and removed line against `base`: the
/// other text, which the diff must rebuild from this one.
fn apply<'a>(base: &[&'a str], diff: &'a str, side: Side) -> Vec<&'a str> {
    let (drop, add, range_at) = match side {
        Side::Forward => ('-', '+', 1),
        Side::Backward => ('+', '-', 2),
    };
    let mut out: Vec<&str> = Vec::new();
    let mut at = 0;
    for line in diff.lines().skip(2) {
        if let Some(header) = line.strip_prefix("@@ ") {
            let range = header.split(' ').nth(range_at - 1).unwrap();
            let (start, len) = match range[1..].split_once(',') {
                Some((start, len)) => (start.parse::<usize>().unwrap(), len.parse().unwrap()),
                None => (range[1..].parse::<usize>().unwrap(), 1),
            };
            let first = if len == 0 { start } else { start - 1 };
            out.extend(base[at..first].iter().copied());
            at = first;
        } else if let Some(text) = line.strip_prefix(' ') {
            assert_eq!(base[at], text, "context line {at}");
            out.push(&line[1..]);
            at += 1;
        } else if line.starts_with(drop) {
            assert_eq!(base[at], &line[1..], "dropped line {at}");
            at += 1;
        } else {
            assert!(line.starts_with(add), "a diff line: {line}");
            out.push(&line[1..]);
        }
    }
    out.extend(base[at..].iter().copied());
    out
}

/// For random small texts the diff is a minimal edit: it changes exactly the lines outside a longest common subsequence, and applying it forward or backward rebuilds the other text.
#[test]
fn test_a_diff_removes_and_adds_only_what_is_outside_a_longest_common_subsequence() {
    let alphabet = ["a", "b", "c", "d"];
    let mut seed = 12345_u64;
    let mut next = move |bound: u64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) % bound
    };
    for _ in 0..300 {
        let (n, m) = (next(9) as usize, next(9) as usize);
        let a: Vec<&str> = (0..n).map(|_| alphabet[next(4) as usize]).collect();
        let b: Vec<&str> = (0..m).map(|_| alphabet[next(4) as usize]).collect();
        let diff = unified_diff("f", &a.join("\n"), &b.join("\n"));
        let changed = diff
            .lines()
            .skip(2)
            .filter(|line| line.starts_with('-') || line.starts_with('+'))
            .count();
        assert_eq!(
            changed,
            n + m - 2 * lcs_len(&a, &b),
            "{a:?} -> {b:?}\n{diff}"
        );
        assert_eq!(apply(&a, &diff, Side::Forward), b, "{a:?} -> {b:?}\n{diff}");
        assert_eq!(
            apply(&b, &diff, Side::Backward),
            a,
            "{a:?} -> {b:?}\n{diff}"
        );
    }
}
