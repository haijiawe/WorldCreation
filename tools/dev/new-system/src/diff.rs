//! Line diff used by `--dry-run` and by the human-facing change summary.
//!
//! A tiny dependency-free LCS diff rendered in familiar unified format with three context
//! lines, plus git's `\ No newline at end of file` marker. `--dry-run` is only trustworthy if
//! the human sees exactly the bytes that would be written, so the diff is generated from the
//! very strings `apply` would write — including a trailing-newline-only change.

/// Context lines around each hunk, like `git diff -U3`.
const CONTEXT: usize = 3;

/// Guard so a pathological file pair cannot allocate a quadratic table.
const MAX_CELLS: usize = 4_000_000;

const NO_NEWLINE_MARKER: &str = "\\ No newline at end of file\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Line<'a> {
    text: &'a str,
    /// Whether the source line was terminated by `\n`.
    terminated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal,
    Delete,
    Insert,
}

#[derive(Debug, Clone, Copy)]
struct Row {
    op: Op,
    old: Option<usize>,
    new: Option<usize>,
}

/// Unified diff of `old` → `new`; empty string when the texts are identical.
///
/// `old == ""` renders a creation diff (`@@ -0,0 +1,N @@`, every line a `+` line).
pub fn unified(old: &str, new: &str) -> String {
    if old == new {
        return String::new();
    }
    let old_lines = split_lines(old);
    let new_lines = split_lines(new);
    let rows = rows_for(&old_lines, &new_lines);
    render(&rows, &old_lines, &new_lines)
}

/// Split into lines, remembering which ones were newline-terminated so a file that only gains
/// a final newline still shows up as a change.
fn split_lines(text: &str) -> Vec<Line<'_>> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(position) = rest.find('\n') {
        lines.push(Line {
            text: &rest[..position],
            terminated: true,
        });
        rest = &rest[position + 1..];
    }
    if !rest.is_empty() {
        lines.push(Line {
            text: rest,
            terminated: false,
        });
    }
    lines
}

fn rows_for(old: &[Line<'_>], new: &[Line<'_>]) -> Vec<Row> {
    let prefix = common_prefix(old, new);
    let suffix = common_suffix(&old[prefix..], &new[prefix..]);
    let old_mid = &old[prefix..old.len() - suffix];
    let new_mid = &new[prefix..new.len() - suffix];

    let mut rows = Vec::with_capacity(old.len().max(new.len()) + 1);
    for index in 0..prefix {
        rows.push(Row {
            op: Op::Equal,
            old: Some(index),
            new: Some(index),
        });
    }

    if old_mid.len().saturating_mul(new_mid.len()) > MAX_CELLS {
        // Fall back to "replace the region": still a valid diff, just coarser.
        for index in prefix..old.len() - suffix {
            rows.push(Row {
                op: Op::Delete,
                old: Some(index),
                new: None,
            });
        }
        for index in prefix..new.len() - suffix {
            rows.push(Row {
                op: Op::Insert,
                old: None,
                new: Some(index),
            });
        }
    } else {
        rows.extend(lcs_rows(old_mid, new_mid, prefix));
    }

    for offset in 0..suffix {
        rows.push(Row {
            op: Op::Equal,
            old: Some(old.len() - suffix + offset),
            new: Some(new.len() - suffix + offset),
        });
    }
    rows
}

fn lcs_rows(old: &[Line<'_>], new: &[Line<'_>], offset: usize) -> Vec<Row> {
    let rows_count = old.len();
    let columns = new.len();
    let width = columns + 1;
    let mut table = vec![0u32; (rows_count + 1) * width];
    for row in (0..rows_count).rev() {
        for column in (0..columns).rev() {
            table[row * width + column] = if old[row] == new[column] {
                table[(row + 1) * width + column + 1] + 1
            } else {
                table[(row + 1) * width + column].max(table[row * width + column + 1])
            };
        }
    }

    let mut rows = Vec::with_capacity(rows_count.max(columns));
    let (mut row, mut column) = (0usize, 0usize);
    while row < rows_count && column < columns {
        if old[row] == new[column] {
            rows.push(Row {
                op: Op::Equal,
                old: Some(offset + row),
                new: Some(offset + column),
            });
            row += 1;
            column += 1;
        } else if table[(row + 1) * width + column] >= table[row * width + column + 1] {
            rows.push(Row {
                op: Op::Delete,
                old: Some(offset + row),
                new: None,
            });
            row += 1;
        } else {
            rows.push(Row {
                op: Op::Insert,
                old: None,
                new: Some(offset + column),
            });
            column += 1;
        }
    }
    while row < rows_count {
        rows.push(Row {
            op: Op::Delete,
            old: Some(offset + row),
            new: None,
        });
        row += 1;
    }
    while column < columns {
        rows.push(Row {
            op: Op::Insert,
            old: None,
            new: Some(offset + column),
        });
        column += 1;
    }
    rows
}

fn common_prefix(old: &[Line<'_>], new: &[Line<'_>]) -> usize {
    let limit = old.len().min(new.len());
    let mut count = 0;
    while count < limit && old[count] == new[count] {
        count += 1;
    }
    count
}

fn common_suffix(old: &[Line<'_>], new: &[Line<'_>]) -> usize {
    let limit = old.len().min(new.len());
    let mut count = 0;
    while count < limit && old[old.len() - 1 - count] == new[new.len() - 1 - count] {
        count += 1;
    }
    count
}

fn render(rows: &[Row], old_lines: &[Line<'_>], new_lines: &[Line<'_>]) -> String {
    let changed: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.op != Op::Equal)
        .map(|(index, _)| index)
        .collect();
    if changed.is_empty() {
        return String::new();
    }

    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for index in changed {
        let start = index.saturating_sub(CONTEXT);
        let end = (index + CONTEXT + 1).min(rows.len());
        match ranges.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => ranges.push((start, end)),
        }
    }

    let mut out = String::new();
    for (start, end) in ranges {
        let hunk = &rows[start..end];
        let old_before = rows[..start].iter().filter(|row| row.old.is_some()).count();
        let new_before = rows[..start].iter().filter(|row| row.new.is_some()).count();
        let old_start = hunk
            .iter()
            .find_map(|row| row.old)
            .map_or(old_before, |index| index + 1);
        let new_start = hunk
            .iter()
            .find_map(|row| row.new)
            .map_or(new_before, |index| index + 1);
        let old_len = hunk.iter().filter(|row| row.old.is_some()).count();
        let new_len = hunk.iter().filter(|row| row.new.is_some()).count();
        out.push_str(&format!(
            "@@ -{old_start},{old_len} +{new_start},{new_len} @@\n"
        ));
        for row in hunk {
            let marker = match row.op {
                Op::Equal => ' ',
                Op::Delete => '-',
                Op::Insert => '+',
            };
            let line = match (row.old, row.new) {
                (Some(index), _) => old_lines[index],
                (None, Some(index)) => new_lines[index],
                (None, None) => unreachable!("a diff row always has at least one side"),
            };
            out.push(marker);
            out.push_str(line.text);
            out.push('\n');
            if !line.terminated {
                out.push_str(NO_NEWLINE_MARKER);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_texts_produce_no_diff() {
        assert_eq!(unified("a\nb\n", "a\nb\n"), "");
        assert_eq!(unified("", ""), "");
    }

    #[test]
    fn a_created_file_is_all_insertions_against_no_old_text() {
        assert_eq!(unified("", "a\nb\n"), "@@ -0,0 +1,2 @@\n+a\n+b\n");
    }

    #[test]
    fn an_insertion_shows_context_and_one_plus_line() {
        let diff = unified("a\nb\nc\n", "a\nb\nx\nc\n");
        assert_eq!(diff, "@@ -1,3 +1,4 @@\n a\n b\n+x\n c\n");
    }

    #[test]
    fn a_deletion_shows_context_and_one_minus_line() {
        let diff = unified("a\nb\nc\n", "a\nc\n");
        assert_eq!(diff, "@@ -1,3 +1,2 @@\n a\n-b\n c\n");
    }

    #[test]
    fn clips_context_and_numbers_the_hunk() {
        let old: String = (1..=10).map(|number| format!("l{number}\n")).collect();
        let new: String = (1..=10)
            .filter(|number| *number != 5)
            .map(|number| format!("l{number}\n"))
            .collect();
        let diff = unified(&old, &new);
        assert!(diff.starts_with("@@ -2,7 +2,6 @@\n"), "{diff}");
        assert!(diff.contains("\n-l5\n"), "{diff}");
        assert!(
            !diff.contains(" l1\n"),
            "l1 is outside the three-line context: {diff}"
        );
    }

    #[test]
    fn a_replacement_is_a_minus_then_a_plus() {
        let diff = unified("a\nb\n", "a\nB\n");
        assert_eq!(diff, "@@ -1,2 +1,2 @@\n a\n-b\n+B\n");
    }

    #[test]
    fn preserves_crlf_bytes_in_the_lines() {
        let diff = unified("a\r\nb\r\n", "a\r\nB\r\n");
        assert!(diff.contains("-b\r\n"), "{diff:?}");
        assert!(diff.contains("+B\r\n"), "{diff:?}");
    }

    #[test]
    fn a_trailing_newline_only_change_is_still_reported() {
        let diff = unified("a\nb", "a\nb\n");
        assert!(
            !diff.is_empty(),
            "a byte change must not render as an empty diff"
        );
        assert!(diff.contains("-b\n"), "{diff:?}");
        assert!(diff.contains(NO_NEWLINE_MARKER), "{diff:?}");
    }

    #[test]
    fn a_huge_replacement_falls_back_to_delete_then_insert() {
        let old: String = (0..3000).map(|number| format!("o{number}\n")).collect();
        let new: String = (0..3000).map(|number| format!("n{number}\n")).collect();
        let diff = unified(&old, &new);
        assert!(diff.starts_with("@@ -1,3000 +1,3000 @@\n"), "{diff:.60}");
        assert_eq!(
            diff.matches("@@ -").count(),
            1,
            "a full replacement is one hunk"
        );
        assert!(diff.contains("-o0\n"), "{diff:.200}");
        assert!(diff.contains("+n0\n"), "{diff:.200}");
    }

    #[test]
    fn row_ranges_do_not_lose_skipped_lines() {
        // Two separated changes: the second hunk header must count the old lines it skipped.
        let old: String = (1..=20).map(|number| format!("l{number}\n")).collect();
        let new: String = (1..=20)
            .filter(|number| *number != 2 && *number != 18)
            .map(|number| format!("l{number}\n"))
            .collect();
        let diff = unified(&old, &new);
        assert!(diff.contains("@@ -1,5 +1,4 @@\n"), "{diff}");
        assert!(diff.contains("@@ -15,6 +14,5 @@\n"), "{diff}");
    }
}
