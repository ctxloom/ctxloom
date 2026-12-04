//! A unified diff of two texts (Go's `difflib.GetUnifiedDiffString`, context
//! 3), by the `similar` crate.

use std::ops::Range;

use similar::{capture_diff_slices, group_diff_ops, Algorithm, DiffOp};

/// Line pairs between the common start and end of the two texts beyond which
/// that middle is replaced whole rather than worked out: the texts are
/// untrusted (script files of a remote tree), and the work of a diff grows with
/// how different they are. A size check, not a deadline, so the answer does
/// not depend on how fast the machine is.
const WORK_LIMIT: usize = 4_000_000;

/// Lines of context around a change.
const CONTEXT: usize = 3;

/// The unified diff from `before` to `after` of the file `path`: `--- a/<path>`
/// and `+++ b/<path>`, then hunks of three lines of context, each prefixed
/// ` `, `-` or `+`. Empty when the two are the same. What is between the
/// common start and end is replaced whole when it is too large to work out
/// ([`WORK_LIMIT`]).
pub fn unified_diff(path: &str, before: &str, after: &str) -> String {
    let (a, b) = (lines(before), lines(after));
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let end = a[start..]
        .iter()
        .rev()
        .zip(b[start..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (old_len, new_len) = (a.len() - start - end, b.len() - start - end);
    let ops = if old_len.saturating_mul(new_len) > WORK_LIMIT {
        let mut ops = vec![DiffOp::Equal {
            old_index: 0,
            new_index: 0,
            len: start,
        }];
        ops.push(DiffOp::Replace {
            old_index: start,
            old_len,
            new_index: start,
            new_len,
        });
        ops.push(DiffOp::Equal {
            old_index: start + old_len,
            new_index: start + new_len,
            len: end,
        });
        ops
    } else {
        capture_diff_slices(Algorithm::Myers, &a, &b)
    };
    hunks(path, (&a, &b), group_diff_ops(positioned(&ops), CONTEXT))
}

/// `ops` with each one's indices worked out from the lengths of those before
/// it. similar's Myers gives some ops the wrong index in the text they do not
/// walk (a deletion ahead of an equal run reports the new text's index one
/// too far), which puts a wrong range in the hunk header; the lengths are
/// right.
fn positioned(ops: &[DiffOp]) -> Vec<DiffOp> {
    let (mut old, mut new) = (0, 0);
    ops.iter()
        .filter(|op| !op.old_range().is_empty() || !op.new_range().is_empty())
        .map(|op| {
            let (old_len, new_len) = (op.old_range().len(), op.new_range().len());
            let (old_index, new_index) = (old, new);
            old += old_len;
            new += new_len;
            match op {
                DiffOp::Equal { len, .. } => DiffOp::Equal {
                    old_index,
                    new_index,
                    len: *len,
                },
                DiffOp::Delete { .. } => DiffOp::Delete {
                    old_index,
                    old_len,
                    new_index,
                },
                DiffOp::Insert { .. } => DiffOp::Insert {
                    old_index,
                    new_index,
                    new_len,
                },
                DiffOp::Replace { .. } => DiffOp::Replace {
                    old_index,
                    old_len,
                    new_index,
                    new_len,
                },
            }
        })
        .collect()
}

/// The hunks of `groups` (ops grouped with their context) as a unified diff
/// of `a` into `b`; empty when there are none.
fn hunks(path: &str, (a, b): (&[&str], &[&str]), groups: Vec<Vec<DiffOp>>) -> String {
    let mut out = String::new();
    for group in groups {
        let (Some(first), Some(last)) = (group.first(), group.last()) else {
            continue;
        };
        if out.is_empty() {
            out.push_str(&format!("--- a/{path}\n+++ b/{path}\n"));
        }
        let old = first.old_range().start..last.old_range().end;
        let new = first.new_range().start..last.new_range().end;
        out.push_str(&format!("@@ -{} +{} @@\n", span(&old), span(&new)));
        for op in &group {
            let mut put = |sign: char, lines: &[&str]| {
                for line in lines {
                    out.push_str(&format!("{sign}{line}\n"));
                }
            };
            match op {
                DiffOp::Equal { .. } => put(' ', &a[op.old_range()]),
                DiffOp::Delete { .. } => put('-', &a[op.old_range()]),
                DiffOp::Insert { .. } => put('+', &b[op.new_range()]),
                DiffOp::Replace { .. } => {
                    put('-', &a[op.old_range()]);
                    put('+', &b[op.new_range()]);
                }
            }
        }
    }
    out
}

/// A hunk header's range for the lines `range` (0-based): the 1-based first
/// line and the count, the count left out when it is one, and the line before
/// where there are none.
fn span(range: &Range<usize>) -> String {
    match range.len() {
        0 => format!("{},0", range.start),
        1 => format!("{}", range.start + 1),
        len => format!("{},{len}", range.start + 1),
    }
}

/// `text` as lines, without the final line break.
fn lines(text: &str) -> Vec<&str> {
    let mut all: Vec<&str> = text.split('\n').collect();
    if all.last() == Some(&"") {
        all.pop();
    }
    all
}

#[cfg(test)]
#[path = "diff.test.rs"]
mod tests;
