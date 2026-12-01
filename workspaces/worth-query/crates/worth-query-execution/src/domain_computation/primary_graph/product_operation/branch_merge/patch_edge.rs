//! One edge of history, as the change a draft applies or compensates.
use std::collections::BTreeSet;

use worth_foundational::facade::AspectValue;
use worth_merge_algebra::reconciler::{
    apply_directed_patch, compensate_patch, patched_presence, Compensation, CounterEvent,
    FieldOutcome, FieldSides, MergePolicy, PatchedCount, PatchedTag,
};
use worth_merge_algebra::SignedDelta;
use worth_runtime_world::facade::{
    CompositeCommitIdentity, CompositeRuntimeWorldCommit, PatchDirection, RetainedCommitRange,
    RetainedDirectedPatch,
};

use super::counters::{count, CounterLedger};
use super::policies::WorthQueryComparedValues;
use super::WorthQueryBranchMergeDenial as Denial;

/// A commit's change against one parent, and which of its events the target
/// holds. A compensated change is the same edge the other way round, except that
/// counters and sets have no such way round: they take fresh events.
#[derive(Clone, Copy)]
pub(super) struct PatchEdge<'a> {
    pub(super) patch: &'a RetainedDirectedPatch,
    pub(super) direction: PatchDirection,
    pub(super) held: &'a BTreeSet<CompositeCommitIdentity>,
}

impl<'patch> PatchEdge<'patch> {
    pub(super) const fn range(&self) -> &RetainedCommitRange {
        self.patch.range()
    }

    /// What the target's values are changed from.
    pub(super) fn before(&self) -> &'patch CompositeRuntimeWorldCommit {
        match self.direction {
            PatchDirection::Compensate => self.patch.commit(),
            PatchDirection::Forward | PatchDirection::Reapply => self.patch.parent(),
        }
    }

    /// What the target's values are changed to.
    pub(super) fn after(&self) -> &'patch CompositeRuntimeWorldCommit {
        match self.direction {
            PatchDirection::Compensate => self.patch.parent(),
            PatchDirection::Forward | PatchDirection::Reapply => self.patch.commit(),
        }
    }

    /// Whether every identity the change creates is the target's own. A revert
    /// creates what this branch once held and retired, which no branch is given
    /// back.
    pub(super) const fn renames_births(&self) -> bool {
        matches!(self.direction, PatchDirection::Compensate)
    }

    /// One column of one record, by its policy. `ledger` is the events the edge
    /// added to it.
    pub(super) fn field(
        &self,
        policy: MergePolicy,
        sides: &FieldSides,
        compared: WorthQueryComparedValues<'_>,
        ledger: CounterLedger,
    ) -> Result<FieldOutcome, Denial> {
        let counted = match policy {
            MergePolicy::MonotonicCounter => self.count(compared, ledger)?,
            _ => uncounted(),
        };
        Ok(match self.direction {
            PatchDirection::Forward | PatchDirection::Reapply => {
                apply_directed_patch(policy, sides, &counted)
            }
            PatchDirection::Compensate => {
                let fresh = counted.events.len() as u64;
                match compensate_patch(policy, sides, &counted, &Vec::new(), fresh) {
                    Compensation::State(outcome) => outcome,
                    Compensation::Count { count, .. } => FieldOutcome::Count(count),
                    Compensation::CounterOutOfRange => FieldOutcome::CounterOutOfRange,
                    Compensation::HistoryUnavailable => FieldOutcome::HistoryUnavailable,
                    Compensation::Members { .. } | Compensation::RevertDisallowedByPolicy => {
                        unreachable!("a column is never a set")
                    }
                }
            }
        })
    }

    fn count(
        &self,
        compared: WorthQueryComparedValues<'_>,
        mut ledger: CounterLedger,
    ) -> Result<PatchedCount, Denial> {
        ledger.sort_unstable_by_key(|(event, _)| *event);
        let carried = matches!(self.direction, PatchDirection::Forward);
        let ranked = || (0_u64..).zip(&ledger);
        let (parent, commit) = self.ends(compared);
        Ok(PatchedCount {
            parent: count(parent)?,
            commit: count(commit)?,
            target: count(compared.target)?,
            events: ranked()
                .map(|(event, (_, weight))| CounterEvent {
                    event,
                    weight: *weight,
                })
                .collect(),
            held: ranked()
                .filter(|(_, (event, _))| carried && self.held.contains(&event.origin_commit))
                .map(|(event, _)| event)
                .collect(),
        })
    }

    /// The edge's values, whichever way round it is used.
    fn ends<'v>(
        &self,
        compared: WorthQueryComparedValues<'v>,
    ) -> (Option<&'v AspectValue>, Option<&'v AspectValue>) {
        match self.direction {
            PatchDirection::Compensate => (compared.source, compared.base),
            PatchDirection::Forward | PatchDirection::Reapply => (compared.base, compared.source),
        }
    }

    /// One member of a set, by its discipline. Tags ascend by rank.
    pub(super) fn member(
        &self,
        policy: MergePolicy,
        mut sides: FieldSides,
        tags: &Vec<PatchedTag>,
        relation: &str,
    ) -> Result<PatchedMember, Denial> {
        if self.renames_births() {
            let fresh = tags.len() as u64;
            return match compensate_patch(policy, &sides, &uncounted(), tags, fresh) {
                Compensation::Members { kept, fresh } => Ok(PatchedMember::Settled {
                    live: kept,
                    again: fresh.len(),
                }),
                Compensation::RevertDisallowedByPolicy => Err(Denial::RevertDisallowedByPolicy {
                    relation: relation.to_owned(),
                }),
                _ => Err(Denial::HistoryUnavailable),
            };
        }
        sides.tags = patched_presence(tags);
        match apply_directed_patch(policy, &sides, &uncounted()) {
            FieldOutcome::Members(live) => Ok(PatchedMember::Settled { live, again: 0 }),
            FieldOutcome::SetRemovalForbidden => Err(Denial::SetRemovalForbidden {
                relation: relation.to_owned(),
            }),
            _ => Ok(PatchedMember::Conflict),
        }
    }
}

/// What a patch makes of one set member.
pub(super) enum PatchedMember {
    Settled {
        /// Ranks of the adds that are live after it.
        live: Vec<u64>,
        /// How many of the adds it removed are made again.
        again: usize,
    },
    Conflict,
}

const fn uncounted() -> PatchedCount {
    PatchedCount {
        parent: SignedDelta::ZERO,
        commit: SignedDelta::ZERO,
        target: SignedDelta::ZERO,
        events: Vec::new(),
        held: Vec::new(),
    }
}
