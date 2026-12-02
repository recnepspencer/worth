//! The reader's narrowing of a large diff: conflicts only, a text filter
//! over record kind, key and fields, and fixed-size pages, so a diff of a
//! thousand records paints only the page on show.
use super::hunks::{EntityHunk, HunkLine};

/// Hunk cards one page shows.
pub const HUNK_PAGE: usize = 25;

/// How the diff pane narrows its hunks. Forgotten on a principal switch, a
/// branch-pair switch and a Home replacement.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DiffFilter {
    /// Shows only records with a conflict, in Merge Preview.
    pub conflicts_only: bool,
    /// Case-insensitive text matched against kind, key and field names.
    pub text: String,
    /// The zero-based page on show.
    pub page: usize,
}

/// One page of the hunks that pass a filter.
#[derive(Debug)]
pub struct FilteredHunks<'a> {
    pub page: Vec<&'a EntityHunk>,
    /// Hunks passing the filter, across every page.
    pub matched: usize,
    /// The zero-based page shown, clamped to the last page.
    pub page_index: usize,
    pub pages: usize,
}

impl FilteredHunks<'_> {
    /// `1–25 of 140`, or `0 of 0` when nothing passes.
    pub fn range_label(&self) -> String {
        if self.matched == 0 {
            return "0 of 0".to_owned();
        }
        let first = self.page_index * HUNK_PAGE + 1;
        let last = (first + self.page.len()).saturating_sub(1);
        format!("{first}–{last} of {}", self.matched)
    }
}

/// The page of `hunks` that `filter` shows.
pub fn filter_hunks<'a>(hunks: &'a [EntityHunk], filter: &DiffFilter) -> FilteredHunks<'a> {
    let needle = filter.text.trim().to_lowercase();
    let passing: Vec<&EntityHunk> = hunks
        .iter()
        .filter(|hunk| !filter.conflicts_only || hunk.conflicts() > 0)
        .filter(|hunk| needle.is_empty() || matches(hunk, &needle))
        .collect();
    let matched = passing.len();
    let pages = matched.div_ceil(HUNK_PAGE).max(1);
    let page_index = filter.page.min(pages - 1);
    let page = passing.into_iter().skip(page_index * HUNK_PAGE).take(HUNK_PAGE).collect();
    FilteredHunks { page, matched, page_index, pages }
}

fn matches(hunk: &EntityHunk, needle: &str) -> bool {
    let hit = |text: &str| text.to_lowercase().contains(needle);
    hit(&hunk.kind) || hit(&hunk.key) || hunk.lines.iter().any(|line| hit(line_name(line)))
}

fn line_name(line: &HunkLine) -> &str {
    match line {
        HunkLine::Field { field, .. } | HunkLine::Counter { field, .. } => field,
        HunkLine::Edge { relation, .. } => relation,
        HunkLine::Conflict(card) => card.field.as_deref().unwrap_or(&card.subject),
    }
}
