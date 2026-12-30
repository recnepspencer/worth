//! A merge commits the three-way result on the target under the ordinary
//! laws and fence. The seal recomputes derived outputs from merged inputs.

mod authored;
mod landing;
mod witnessed;
use crate::{
    deleted::Deletions,
    merge_inputs::{Decisions, MergeInputs, Planning},
    Error, Home, MergeOptions, Receipt,
};
use std::collections::BTreeSet;
use worth_id::{BranchId, CommitId};
use worth_relational::{
    merge_rows, reconcile_holders, Advance, Advancing, MergeConflict, MergeSides, Resolutions,
    RowKey, RowRead, SharedCounters, Transition, Tx,
};

/// What merging would do now.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct MergePreview {
    pub proposal: crate::ApprovalProposal,
    pub conflicts: Vec<MergeConflict>,
    pub derived: Vec<worth_relational::DerivedDispute>,
    /// A disclosed producer pair has neither branch nor endpoint directions.
    pub unassignable: bool,
    pub fast_forward: bool,
    pub up_to_date: bool,
}
impl Home {
    /// Both heads, the target movement and the merge bases on this root.
    pub(super) fn plan(
        &self,
        root: &worth_relational::DbRoot,
        target: BranchId,
        source: BranchId,
    ) -> Result<Planned, Error> {
        let (into, from) = (root.reference(target)?.head, root.reference(source)?.head);
        let (advance, bases) = root.graph.advance(into, from)?;
        Ok((into, from, (advance, bases)))
    }
}

/// The two heads, movement and merge bases before applying resolutions.
pub(super) type Planned = (
    CommitId,
    CommitId,
    (worth_merge::MergeAdvance, Vec<CommitId>),
);

impl Home {
    /// Fast-forward or commit a three-way merge on the target, holding both lanes in ascending
    /// order. An up-to-date target needs no new commit. Unresolved conflicts, changed plans,
    /// broken rules and denied gates refuse publication. Reviewed plans and measured rules also
    /// fence the source head. The note runs only when the merge creates a commit. Use
    /// [`Self::ref_transaction`] to publish other refs with this merge.
    pub fn merge_branch(
        &self,
        target: BranchId,
        source: BranchId,
        options: &MergeOptions,
        note: Option<super::CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        self.merge_with(target, source, options, note, None)
    }
}
/// The Lamport merge clock stamps writes newer than either parent's history.
pub(super) fn merge_advancing(from: CommitId) -> Advancing {
    Advancing {
        advance: Advance::Merge,
        merge_source: Some(from),
        adopts: None,
    }
}
impl Home {
    /// Preview, merge and gesture adoption reconcile the same histories. The
    /// caller then applies the derived choices of a merge without conflicts,
    /// under the work of its own request or commit.
    pub(crate) fn merge_on(
        &self,
        tx: &mut Tx,
        inputs: &MergeInputs,
        decided: (&Resolutions, &BTreeSet<RowKey>),
        planning: Planning<'_>,
    ) -> Result<Vec<MergeConflict>, Error> {
        let shared = if matches!(planning, Planning::Reuse(_)) {
            SharedCounters::default()
        } else {
            SharedCounters::between(
                &tx.opening_root().graph,
                inputs.heads,
                &inputs.base_ids,
                tx.schema(),
                &inputs.keys,
                tx.is_merging(),
            )?
        };
        let rows = crate::merge_touches::Changes::merging(inputs, None);
        self.three_way_on(tx, rows, &inputs.keys, decided, shared, planning)
    }
    /// Track each inspected key for the commit fence. Only a replay has no shared ancestry with
    /// its supplied base. Derived outputs and unique claims are rebuilt from the merged rows.
    pub(crate) fn three_way_on(
        &self,
        tx: &mut Tx,
        changes: crate::merge_touches::Changes<'_>,
        keys: &BTreeSet<RowKey>,
        (resolutions, blind): (&Resolutions, &BTreeSet<RowKey>),
        mut shared: SharedCounters,
        planning: Planning<'_>,
    ) -> Result<Vec<MergeConflict>, Error> {
        let rows = (changes.bases, changes.source);
        let target_descends = !matches!(
            tx.transition(),
            Transition::CherryPick | Transition::Revert | Transition::ReapplyMerge
        );
        let manual = tx.transition().manual_merge(blind);
        let schema = &self.shared.schema;
        let derived: BTreeSet<_> = schema.derived().iter().map(|decl| decl.output()).collect();
        let (replay, reuse, capture) = match planning {
            Planning::Replay { selected, cleanup } => (Some((selected, cleanup)), None, None),
            Planning::Reuse(plan) => (None, Some(plan), None),
            Planning::Capture(slot) => (None, None, Some(slot)),
            Planning::Compute => (None, None, None),
        };
        // Replay history is evidence for import only. A pick or revert
        // still has one commit parent and a single-branch clock.
        let (selected, replay) = replay.unzip();
        tx.import_slots(keys, rows, selected)?;
        let mut keys = authored::select(
            schema,
            keys,
            &derived,
            target_descends,
            [tx.branch_draft().base(), rows.1],
        )?;
        for key in &keys {
            tx.edit_draft().note_read(key)?;
        }
        let head = tx.branch_draft().base().clone();
        let sides = MergeSides {
            bases: rows.0,
            target: &head,
            source: rows.1,
            manual,
            target_descends,
            single_parent: !tx.is_merging(),
        };
        let retired = witnessed::Retirements::defer(schema, &sides, &mut keys, replay.as_ref())?;
        let mut outcome = match reuse {
            Some(plan) => {
                shared = plan.counters;
                plan.rows
            }
            None => {
                let rows = merge_rows(schema, &sides, &keys, resolutions, &mut shared)?;
                if let Some(slot) = capture
                    && rows.conflicts.is_empty()
                {
                    *slot = Some(Decisions {
                        rows: rows.clone(),
                        counters: shared.clone(),
                    });
                }
                rows
            }
        };
        tx.imported_mut().endpoints(schema, &mut outcome.writes)?;
        for key in outcome.relocated_reads {
            tx.edit_draft().note_read(&key)?;
        }
        tx.record_resolutions(outcome.resolved, outcome.decided);
        // Picks and reverts also take a fresh stamp when the set of
        // counter events changes without changing the total.
        let restamp = target_descends || !sides.single_parent;
        let clock = tx.commit_clock()?;
        for (key, after) in &mut outcome.writes {
            let cleanup = match &replay {
                Some(keys) => keys.contains(key) && rows.1.row(key)? == *after,
                None => changes.restored(schema, key)? && rows.1.row(key)? == *after,
            };
            if cleanup && !tx.decided(key) {
                tx.apply_witness_cleanup(*key, after.clone(), restamp)?;
                continue;
            }
            if sides.single_parent
                && worth_relational::is_lineage_row(key)
                && let Some(cell) = after
            {
                let prior = tx.edit_draft().get_committed(key)?;
                worth_relational::Record::replay_retirement(cell, prior.as_ref(), clock)?;
            }
            match after {
                Some(fields) if restamp || shared.touches(key) => {
                    tx.edit_draft().restamp(*key, fields.clone())?
                }
                Some(fields) => tx.edit_draft().put(*key, fields.clone())?,
                None => tx.edit_draft().delete(*key)?,
            }
        }
        let (mut writes, mut conflicts) = (outcome.writes, outcome.conflicts);
        let (draft, remap) = tx.draft_and_remap();
        conflicts.extend(reconcile_holders(
            draft,
            (&head, rows.1),
            &|cell| remap.fields(cell),
            &writes,
            resolutions,
            clock,
        )?);
        if !target_descends && let [base] = rows.0 {
            tx.replay_removals(&keys, base, rows.1)?;
        }
        // An entity the merge deleted takes its outputs, edges and names
        // with it, or conflicts with the side that still gives it them.
        let conflicted = conflicts
            .iter()
            .map(|conflict| conflict.row_key())
            .collect();
        let (draft, remap) = tx.draft_and_remap();
        let deletions = Deletions {
            schema,
            sides: &sides,
            derived: &derived,
            resolutions,
            remap,
            clock,
        };
        let settled = deletions.settle(draft, &keys, &conflicted)?;
        conflicts.extend(settled.conflicts);
        writes.extend(settled.writes);
        retired.settle(tx, &sides, &mut writes, &mut conflicts)?;
        tx.record_transfer(shared.into_transfer(&settled.restored));
        // Only a conflict-free merge can claim holders and unique values.
        if conflicts.is_empty() {
            tx.note_detachments(&writes)?;
            tx.prepare_merged_placements(&writes)?;
            tx.reclaim_landing(&writes)?;
            tx.hold_landed_records(&writes)?;
        }
        Ok(conflicts)
    }
}
