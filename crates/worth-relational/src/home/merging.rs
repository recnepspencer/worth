//! Merging branches. A merge builds an ordinary transaction on the target
//! branch from the three-way merged rows, so laws, derived outputs and the
//! fence apply exactly as to a hand-written commit. Derived outputs are
//! never merged: their inputs are, and the seal recomputes them.

use std::collections::BTreeSet;
use std::sync::Arc;

use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::{MergeAdvance, MergePlanDigest};

use super::deleted::Deletions;
use super::merge_gate::Writes;
use super::merge_inputs::{Decisions, MergeInputs, Planning};
use super::merge_policy::{authors_of, resolving, MergeEvidence};
use super::receipt::Receipt;
use super::Home;
use crate::commit::{Advance, Advancing, MergeSeal, Move, RootDelta, Tx};
use crate::constraints::{reclaim_merged, reconcile_by_law, FloorCheck};
use crate::git::{
    merge_rows, reconcile_holders, CommitKind, MergeConflict, MergeSides, Resolutions,
    SharedCounters,
};
use crate::lifecycle::{admit, MergeBranchOp, Transition};
use crate::rows::{ClusterSpec, Draft, RowKey, RowMergeMode, RowSpace, RESERVED_CLUSTERS};
use crate::schema::{GateLanding, RefMove};
use crate::view::Reader;
use crate::Error;

/// How to merge: conflict choices, the plan the caller previewed, who
/// merges — judged by the merge gate whenever named, and required on a
/// shared or protected target — and who approves.
// v2-guard: plain-data
#[derive(Clone, Debug, Default)]
pub struct MergeOptions {
    pub resolutions: Resolutions,
    pub expected: Option<MergePlanDigest>,
    pub actor: Option<EntityId>,
    pub approver: Option<EntityId>,
}

/// What merging would do now.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct MergePreview {
    pub digest: MergePlanDigest,
    pub conflicts: Vec<MergeConflict>,
    pub fast_forward: bool,
    pub up_to_date: bool,
}

impl Home {
    /// Preview, merge and gesture adoption reconcile the same histories.
    pub(super) fn merge_on(
        &self,
        tx: Tx,
        inputs: &MergeInputs,
        decided: (&Resolutions, &BTreeSet<RowKey>),
        planning: Planning<'_>,
    ) -> Result<(Tx, Vec<MergeConflict>), Error> {
        let shared = if matches!(planning, Planning::Reuse(_)) {
            SharedCounters::default()
        } else {
            SharedCounters::between(
                &tx.base.graph,
                inputs.heads,
                &inputs.base_ids,
                &tx.schema,
                &inputs.keys,
                tx.advancing.merge_source.is_some(),
            )?
        };
        let rows = (&inputs.bases[..], &inputs.source);
        self.three_way_on(tx, rows, &inputs.keys, decided, shared, planning)
    }

    /// Track each inspected key for the commit fence. Only a replay has
    /// no shared ancestry with its supplied base. Derived outputs and
    /// unique claims are rebuilt from the merged rows.
    pub(super) fn three_way_on(
        &self,
        mut tx: Tx,
        rows: (&[RowSpace], &RowSpace),
        keys: &BTreeSet<RowKey>,
        (resolutions, blind): (&Resolutions, &BTreeSet<RowKey>),
        mut shared: SharedCounters,
        planning: Planning<'_>,
    ) -> Result<(Tx, Vec<MergeConflict>), Error> {
        let target_descends = !matches!(
            tx.transition(),
            Transition::CherryPick | Transition::Revert | Transition::ReapplyMerge
        );
        let manual = tx.transition().manual_merge(blind);
        let schema = &self.shared.schema;
        let derived: BTreeSet<_> = schema.derived().iter().map(|decl| decl.output).collect();
        let mut merged = BTreeSet::new();
        for key in keys {
            // Claims and holder indexes are rebuilt from the merged rows;
            // derived outputs are recomputed by the seal.
            let output = key.cluster() < RESERVED_CLUSTERS && derived.contains(&key.aspect());
            if schema.emitted_row(key) {
                continue;
            }
            if ClusterSpec::of(key)?.merge == RowMergeMode::Raw && !output {
                merged.insert(*key);
                // A replay supplies only source keys. A target placement
                // edit can conflict with a replayed field on its own.
                if !target_descends && key.bundled() {
                    merged.insert(crate::rows::directory_key(key.entity()));
                }
            }
        }
        let keys = merged;
        for key in &keys {
            tx.rows.note_read(key)?;
        }
        let head = tx.rows.base().clone();
        let sides = MergeSides {
            bases: rows.0,
            target: &head,
            source: rows.1,
            manual,
            target_descends,
            single_parent: tx.advancing.merge_source.is_none(),
        };
        let mut outcome = match planning {
            Planning::Reuse(plan) => {
                shared = plan.counters;
                plan.rows
            }
            mode @ (Planning::Compute | Planning::Capture(_)) => {
                let rows = merge_rows(schema, &sides, &keys, resolutions, &mut shared)?;
                if let Planning::Capture(slot) = mode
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
        for key in outcome.relocated_reads {
            tx.rows.note_read(&key)?;
        }
        tx.governed.resolved = outcome.resolved;
        // Picks and reverts also take a fresh stamp when the set of
        // counter events changes without changing the total.
        let restamp = target_descends || !sides.single_parent;
        let clock = tx.commit_clock()?;
        for (key, after) in &mut outcome.writes {
            if sides.single_parent
                && crate::naming::is_lineage_row(key)
                && let Some(cell) = after
            {
                let prior = tx.rows.get_committed(key)?;
                crate::naming::Record::replay_retirement(cell, prior.as_ref(), clock)?;
            }
            match after {
                Some(fields) if restamp || shared.touches(key) => {
                    tx.rows.restamp(*key, fields.clone())?
                }
                Some(fields) => tx.rows.put(*key, fields.clone())?,
                None => tx.rows.delete(*key)?,
            }
        }
        let (mut writes, mut conflicts) = (outcome.writes, outcome.conflicts);
        conflicts.extend(reconcile_holders(
            &mut tx.rows,
            (&head, rows.1),
            &writes,
            resolutions,
            clock,
        )?);
        // An entity the merge deleted takes its outputs, edges and names
        // with it, or conflicts with the side that still gives it them.
        let conflicted = conflicts.iter().map(|conflict| conflict.key).collect();
        let deletions = Deletions {
            sides: &sides,
            derived: &derived,
            resolutions,
            clock,
        };
        let settled = deletions.settle(&mut tx.rows, &keys, &conflicted)?;
        conflicts.extend(settled.conflicts);
        writes.extend(settled.writes);
        tx.governed.counters = Some(Box::new(shared.into_transfer(&settled.restored)));
        // Claims are decided for a complete merge only; until every conflict
        // is resolved there is none to commit, only conflicts to report.
        if conflicts.is_empty() {
            tx.note_detachments(&writes)?;
            tx.prepare_merged_placements(&writes)?;
            reclaim_merged(&tx.schema, &mut tx.rows, &writes, tx.previewer.as_ref())?;
        }
        Ok((tx, conflicts))
    }

    /// Merges `source` into `target`: up to date, a fast-forward, or a
    /// merge commit. Refused with the conflict count when any remain, when
    /// the plan differs from the previewed one, and when `target` moved
    /// after the plan. Reviewed plans and measured rules also fence the
    /// source head. The merge gate reads its facts as the fast-forward
    /// is decided or through the merge commit's tracked drafts, so a
    /// revocation racing the merge refuses it. `note`, when given, is
    /// written into the merge commit (not run for a fast-forward or an
    /// up-to-date merge, which make none).
    ///
    /// Both branches' lanes are held while the merge publishes, taken in
    /// ascending order, so merges in opposite directions never wait on
    /// each other in a cycle. A source that has not reconciled the program's rule set is
    /// fenced: every rule is checked over what the target would hold, the
    /// merge refused at the first broken one; a merge that passes stamps
    /// the target reconciled.
    pub fn merge_branch(
        &self,
        target: BranchId,
        source: BranchId,
        options: &MergeOptions,
        note: Option<super::CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<MergeBranchOp>(&self.shared.admission)?;
        let root = self.root()?;
        let rules = self.shared.schema.invariant_digest();
        let carried = root.reference(source)?.reconciled;
        let fence_source = options.expected.is_some() || self.shared.schema.has_floors();
        let (into, from, (advance, bases), digest) =
            self.plan(&root, target, source, &options.resolutions)?;
        if options.expected.is_some_and(|expected| expected != digest) {
            return Err(Error::MergePlanChanged);
        }
        let (inputs, cached) =
            self.landing_inputs(&root, (target, source), (into, from), &bases, options)?;
        let (keys, source_rows) = (&inputs.source_keys, &inputs.source);
        if advance == MergeAdvance::UpToDate {
            self.admit_on_head(
                &root,
                (target, source),
                (source_rows, keys),
                (options, None),
            )?;
            return self.up_to_date(&pass, root, target);
        }
        let landing = GateLanding {
            target,
            movement: RefMove::FastForward,
            actor: options.actor,
            source_head: Some(from),
            bases: bases.clone(),
        };
        if advance == MergeAdvance::FastForward
            && !self.lands_by_commit(&root, target, &inputs, keys)?
        {
            // Reconcile the selected commit's own rows and root together.
            let drafts = (
                &mut Draft::new(source_rows.clone()),
                &mut Draft::new(root.home_rows.clone()),
            );
            let schema = &self.shared.schema;
            if schema.has_floors() && !carried.covers(rules) {
                self.admit_on_head(
                    &root,
                    (target, source),
                    (source_rows, keys),
                    (options, None),
                )?;
            }
            let selected = root.commit(from)?;
            let floors = FloorCheck::Selected(&selected.snapshot.indexes);
            let fenced =
                reconcile_by_law(Transition::FastForward, carried, schema, drafts, floors)?;
            let reconciled = if fenced { rules } else { carried };
            let lanes = self.lanes(&[target, source])?;
            return self
                .publish(&pass, lanes, |now| {
                    // Recheck whether the latest policy needs a commit for approvals.
                    if now.reference(target)?.head != into
                        || self.lands_by_commit(now, target, &inputs, keys)?
                    {
                        return Err(Error::HeadMoved { branch: target });
                    }
                    if fence_source && now.reference(source)?.head != from {
                        return Err(Error::MergePlanChanged);
                    }
                    let judged = (options, Some(&landing));
                    self.admit_on_head(now, (target, source), (source_rows, keys), judged)?;
                    Ok(Some((
                        RootDelta::Move {
                            branch: target,
                            movement: Move::FastForward {
                                source,
                                to: from,
                                reconciled,
                            },
                            home: Vec::new(),
                            effects: Vec::new(),
                        },
                        None,
                    )))
                })
                .into_result();
        }
        // Unreadable manual fields escalate without evaluating their conditions.
        let blind = match options.actor {
            Some(actor) => {
                let views = self.views_of(&root, (target, source), Reader::new(actor))?;
                let head = &root.head(target)?.snapshot.rows;
                self.blind_keys(&views, (head, source_rows), &inputs.keys)?
            }
            None => BTreeSet::new(),
        };
        let mut tx = self.begin_tx(&pass, target, None)?;
        if fence_source && tx.base.reference(source)?.head != from {
            return Err(Error::MergePlanChanged);
        }
        tx.advancing = merge_advancing(from);
        let planning = match cached {
            Some((seen, plan)) if seen == blind && Arc::ptr_eq(&root, &tx.base) => {
                Planning::Reuse(plan)
            }
            _ => Planning::Compute,
        };
        let (mut tx, conflicts) =
            self.merge_on(tx, &inputs, (&options.resolutions, &blind), planning)?;
        if tx.reference.head != into {
            return Err(Error::HeadMoved { branch: target });
        }
        if !conflicts.is_empty() {
            // S8: whether conflicts remain, and how many, is told only to
            // an actor admitted to merge every row they and the merge touch.
            let mut judged = keys.clone();
            judged.extend(tx.schema.admission_keys(&tx.rows)?);
            judged.extend(conflicts.iter().map(|conflict| conflict.key));
            let source_ref = *tx.base.reference(source)?;
            let reference = tx.reference;
            self.admit_before_conflicts(
                &mut tx,
                (&reference, &source_ref),
                &inputs,
                &judged,
                options.actor,
            )?;
            return Err(Error::MergeConflicts {
                conflicts: conflicts.len(),
            });
        }
        let (mut written, mut restamped) = inputs.landing_keys(&tx)?;
        let mut evidence = MergeEvidence {
            writes: Writes::landing(&tx, &inputs, &written)?,
            digest,
            authors: authors_of(&root, from, &bases)?,
            resolving: resolving(&tx, source_rows)?,
        };
        self.admit_landing(&mut tx, source, &inputs, &written, options, &evidence)?;
        tx.governed.landing = Some((from, bases));
        tx.kind = CommitKind::Merge;
        if let Some(note) = note {
            tx.rows.begin_stage();
            note(&mut tx)?;
            let attempted = tx.rows.end_stage();
            restamped.retain(|(key, _)| !attempted.contains_key(key));
        }
        tx.reconcile(carried)?;
        use super::session::FenceCheck;
        let check = if fence_source {
            FenceCheck::Merge { source, head: from }
        } else {
            FenceCheck::Ordinary
        };
        // A line may survive on both heads and retract only on the landing.
        // Judge the expanded set together so every approval still counts.
        let merge = MergeSeal {
            source,
            restamped,
            readmit: &mut |tx, refreshed| {
                let previous = written.len();
                let keys = tx.schema.admission_keys(&tx.rows)?;
                written.extend(keys.into_iter().filter(|key| !refreshed.contains(key)));
                if written.len() == previous {
                    return Ok(());
                }
                evidence.writes = Writes::landing(tx, &inputs, &written)?;
                self.admit_landing(tx, source, &inputs, &written, options, &evidence)
            },
        };
        self.commit_with(&pass, tx, Some(merge), check)
            .into_result()
    }
}

/// How a merge commit of source head `from` advances its target: its clock
/// is one past both parents' (the Lamport merge clock), so the rows it
/// writes are stamped newer than any row either history holds.
pub(super) fn merge_advancing(from: CommitId) -> Advancing {
    Advancing {
        advance: Advance::Merge,
        merge_source: Some(from),
        adopts: None,
    }
}
