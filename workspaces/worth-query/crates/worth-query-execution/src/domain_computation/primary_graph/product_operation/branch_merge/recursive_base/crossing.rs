//! The first retained first-parent state on each side that contains all LCAs.
use std::collections::BTreeMap;

use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::{RetainedCommitRange, RuntimeWorldBranchPort};

use super::{Commit, CommitId, Denial, RetainedMergeBases};

/// The crossing witnesses contain no record values. Their records are opened
/// through the same projection as any other base.
pub(in super::super) struct Crossings([usize; 2]);

impl Crossings {
    pub(in super::super) fn find(
        port: &RuntimeWorldBranchPort,
        execution: &ExecutionRequest<'_, '_>,
        bases: &RetainedMergeBases,
        ends: [(&CommitId, &RetainedCommitRange); 2],
    ) -> Result<(Self, usize), Denial> {
        let mut visited = 0;
        let mut find = |(head, range): (&CommitId, &RetainedCommitRange)| {
            first(range, head, |parent| {
                for base in bases.commits() {
                    let check = port.merge_bases_of_retained(execution, parent, base)?;
                    visited += check.visited();
                    let mut common = check.commits();
                    if common.len() != 1
                        || common.next().map(Commit::identity) != Some(base.identity())
                    {
                        return Ok(false);
                    }
                }
                Ok(true)
            })
        };
        let found = [find(ends[0])?, find(ends[1])?];
        Ok((Self(found), visited))
    }

    pub(in super::super) fn commits<'a>(
        &self,
        ranges: [&'a RetainedCommitRange; 2],
    ) -> [&'a Commit; 2] {
        std::array::from_fn(|side| ranges[side].commits()[self.0[side]].commit())
    }
}

fn first(
    range: &RetainedCommitRange,
    head: &CommitId,
    mut contains_all: impl FnMut(&Commit) -> Result<bool, Denial>,
) -> Result<usize, Denial> {
    let rows = range.commits();
    let by_identity = rows
        .iter()
        .enumerate()
        .map(|(index, row)| (*row.commit().identity(), index))
        .collect::<BTreeMap<_, _>>();
    let mut cursor = head;
    let mut line = Vec::new();
    while let Some(&index) = by_identity.get(cursor) {
        // A non-merge cannot be the first to contain several incomparable bases.
        if rows[index].is_merge() {
            line.push(index);
        }
        cursor = rows[index].mainline().identity();
    }
    // Containment is monotone on the first-parent line. A nonempty prefix of
    // merge commits contains all bases, since the head does.
    let (mut lo, mut hi) = (0, line.len());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if contains_all(rows[line[mid]].commit())? {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo.checked_sub(1)
        .map(|index| line[index])
        .ok_or(Denial::HistoryUnavailable)
}
