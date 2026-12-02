//! One unified diff hunk per changed record: its field edits, counter sums,
//! set changes and conflicts together, as signed lines a UI paints in the
//! `-` red / `+` green / `<` `>` conflict grammar of a Git diff.
use std::collections::BTreeMap;

use super::dto::{
    ChangeOrigin, ConflictCard, CounterSumView, EdgeDiffRow, EntityDiffCard, FieldDiffRow,
    LineSign, MergePreviewView, PolicyBadge, RawDiffView,
};

/// One line of a record's hunk.
#[derive(Clone, Debug)]
pub enum HunkLine {
    /// A field's value: `- Notes  old`, `+ Notes  new`, and the branch that changed it.
    Field {
        sign: LineSign,
        field: String,
        value: String,
        policy: Option<PolicyBadge>,
        origin: ChangeOrigin,
    },
    /// A relation edge: `+ TaskTags  + design`, and the branch that changed it.
    Edge {
        sign: LineSign,
        relation: String,
        to: String,
        policy: Option<PolicyBadge>,
        origin: ChangeOrigin,
    },
    /// A MonotonicCounter: its base as context, then `base + ours + theirs → merged`.
    Counter { field: String, sum: CounterSumView },
    /// A true conflict: base as context, then `<` target and `>` source.
    Conflict(ConflictCard),
}

/// Every change to one record.
#[derive(Clone, Debug)]
pub struct EntityHunk {
    pub kind: String,
    pub key: String,
    /// `Created`, `Deleted` or `Modified`.
    pub change_label: String,
    pub lines: Vec<HunkLine>,
}

impl EntityHunk {
    /// Lines a merge policy combined on its own: counters, sets, custom rules.
    pub fn auto_merged(&self) -> usize {
        self.lines.iter().filter(|line| is_auto(line)).count()
    }

    pub fn conflicts(&self) -> usize {
        self.lines.iter().filter(|line| matches!(line, HunkLine::Conflict(_))).count()
    }

    /// `(added, removed)` signed field and edge lines.
    pub fn signs(&self) -> (usize, usize) {
        let sign_of = |line: &HunkLine| match line {
            HunkLine::Field { sign, .. } | HunkLine::Edge { sign, .. } => Some(*sign),
            HunkLine::Counter { .. } => Some(LineSign::Added),
            HunkLine::Conflict(_) => None,
        };
        let count = |want| self.lines.iter().filter(|l| sign_of(l) == Some(want)).count();
        (count(LineSign::Added), count(LineSign::Removed))
    }
}

fn is_auto(line: &HunkLine) -> bool {
    match line {
        HunkLine::Counter { .. } => true,
        HunkLine::Field { policy, .. } | HunkLine::Edge { policy, .. } => {
            policy.is_some_and(|p| p != PolicyBadge::FailOnConflict)
        }
        HunkLine::Conflict(_) => false,
    }
}

type Hunks = BTreeMap<(String, String), EntityHunk>;

/// The 3-way merge preview as one hunk per record, conflicts inline. A
/// change the merge applies came from the source, unless a merge policy's
/// base shows the target (or both) changed it too.
pub fn preview_hunks(preview: &MergePreviewView) -> Vec<EntityHunk> {
    let mut hunks = fold(&preview.entities, &preview.edges, Compared::Merge);
    for conflict in &preview.conflicts {
        let (kind, key) = conflict
            .entity
            .clone()
            .unwrap_or_else(|| ("Conflict".to_owned(), conflict.subject.clone()));
        let hunk = hunk_for(&mut hunks, kind, key, "Modified");
        hunk.lines.push(HunkLine::Conflict(conflict.clone()));
    }
    hunks.into_values().collect()
}

/// The raw 2-branch diff as one hunk per record: what it removes is only on
/// the target, what it adds only on the source.
pub fn raw_hunks(diff: &RawDiffView) -> Vec<EntityHunk> {
    fold(&diff.entities, &diff.edges, Compared::Raw).into_values().collect()
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Compared {
    Merge,
    Raw,
}

fn fold(entities: &[EntityDiffCard], edges: &[EdgeDiffRow], compared: Compared) -> Hunks {
    let mut hunks = Hunks::new();
    for card in entities {
        let hunk = hunk_for(&mut hunks, card.kind.clone(), card.key.clone(), &card.change_label);
        hunk.lines.extend(card.fields.iter().flat_map(|row| field_lines(row, compared)));
    }
    for edge in edges {
        let hunk = hunk_for(&mut hunks, edge.from_kind.clone(), edge.from.clone(), "Modified");
        hunk.lines.push(HunkLine::Edge {
            sign: edge.sign,
            relation: edge.relation.clone(),
            to: edge.to.clone(),
            policy: edge.policy,
            origin: signed_origin(edge.sign, compared, ChangeOrigin::Source),
        });
    }
    hunks
}

/// A raw diff's `-` is only on the target and its `+` only on the source;
/// a merge preview's change has the origin its values show.
fn signed_origin(sign: LineSign, compared: Compared, merged: ChangeOrigin) -> ChangeOrigin {
    match (compared, sign) {
        (Compared::Raw, LineSign::Removed) => ChangeOrigin::Target,
        (Compared::Raw, _) => ChangeOrigin::Source,
        (Compared::Merge, _) => merged,
    }
}

/// Who changed a merged field since its base: a field with no base is a
/// change only the source brings.
fn merged_origin(row: &FieldDiffRow) -> ChangeOrigin {
    let Some(base) = &row.base else {
        return ChangeOrigin::Source;
    };
    match (row.ours != *base, row.theirs != *base) {
        (true, true) => ChangeOrigin::Both,
        (true, false) => ChangeOrigin::Target,
        _ => ChangeOrigin::Source,
    }
}

fn hunk_for<'a>(hunks: &'a mut Hunks, kind: String, key: String, label: &str) -> &'a mut EntityHunk {
    hunks.entry((kind.clone(), key.clone())).or_insert_with(|| EntityHunk {
        kind,
        key,
        change_label: label.to_owned(),
        lines: Vec::new(),
    })
}

/// A field row as diff lines: a counter sum, or `-` before and `+` after,
/// leaving out the side a created or deleted record does not have.
fn field_lines(row: &FieldDiffRow, compared: Compared) -> Vec<HunkLine> {
    if let Some(sum) = &row.counter_sum {
        return vec![HunkLine::Counter { field: row.field.clone(), sum: sum.clone() }];
    }
    let policy = (row.policy != PolicyBadge::FailOnConflict).then_some(row.policy);
    let before = row.base.clone().unwrap_or_else(|| row.ours.clone());
    let after = row.merged.clone().unwrap_or_else(|| row.theirs.clone());
    let merged = merged_origin(row);
    let line = |sign, value: String, policy| HunkLine::Field {
        sign,
        field: row.field.clone(),
        value,
        policy,
        origin: signed_origin(sign, compared, merged),
    };
    let mut lines = Vec::with_capacity(2);
    if before != "—" && before != after {
        lines.push(line(LineSign::Removed, before, None));
    }
    if after != "—" {
        lines.push(line(LineSign::Added, after, policy));
    }
    lines
}
