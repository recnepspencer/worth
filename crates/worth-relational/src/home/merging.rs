//! Merging branches. A merge builds an ordinary transaction on the target
//! branch from the three-way merged rows, so laws, derived outputs and the
//! fence apply exactly as to a hand-written commit. Derived outputs are
//! never merged: their inputs are, and the seal recomputes them.

use std::collections::BTreeSet;

use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::{MergeAdvance, MergePlanDigest};

use super::deleted::Deletions;
use super::merge_policy::{authors_of, resolving, MergeEvidence};
use super::receipt::Receipt;
use super::Home;
use crate::commit::{Advance, Advancing, DbRoot, Move, RootDelta, Tx};
use crate::constraints::{reclaim_merged, reconcile_by_law};
use crate::git::{
    merge_rows, reconcile_holders, CommitKind, ManualMerge, MergeConflict, MergeSides, Resolutions,
};
use crate::lifecycle::{admit, CommitOp, GatePass, ManualLaw, MergeBranchOp, Transition};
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

/// What a merge of `from` into `into` reads: the rows of every base, the
/// source's rows, the keys the source wrote since any base, and the keys
/// either side wrote.
pub(super) struct MergeInputs {
    pub(super) bases: Vec<RowSpace>,
    pub(super) source: RowSpace,
    pub(super) source_keys: BTreeSet<RowKey>,
    pub(super) keys: BTreeSet<RowKey>,
}

pub(super) fn merge_inputs(
    root: &DbRoot,
    (into, from): (CommitId, CommitId),
    bases: &[CommitId],
) -> Result<MergeInputs, Error> {
    if bases.is_empty() {
        return Err(Error::Corrupt("unrelated histories"));
    }
    let (mut source_keys, mut target_keys) = (BTreeSet::new(), BTreeSet::new());
    let mut rows = Vec::with_capacity(bases.len());
    for base in bases {
        source_keys.extend(written(root, from, *base)?);
        target_keys.extend(written(root, into, *base)?);
        rows.push(root.commit(*base)?.snapshot.rows.clone());
    }
    let keys = source_keys.union(&target_keys).copied().collect();
    Ok(MergeInputs {
        bases: rows,
        source: root.commit(from)?.snapshot.rows.clone(),
        source_keys,
        keys,
    })
}

/// Every key whose row differs from `below` to `head`: what `head`'s side
/// wrote since `below`, by diffing the two commits' row trees.
pub(super) fn written(
    root: &DbRoot,
    head: CommitId,
    below: CommitId,
) -> Result<BTreeSet<RowKey>, Error> {
    let (head, below) = (root.commit(head)?, root.commit(below)?);
    Ok(
        (below.snapshot.rows.diff(&head.snapshot.rows)?.0.into_iter())
            .map(|row| row.key)
            .collect(),
    )
}

impl Home {
    /// A transaction on `target` holding the three-way merge of `keys`
    /// against every base in `rows.0`, or the conflicts that block it.
    /// Every key it inspects is a read the fence re-checks, so a replay
    /// rebased onto a moved head never rests on a stale decision. Derived
    /// outputs and unique claims are not merged: the seal recomputes the
    /// outputs, and each merged entity moves its own claims here,
    /// from its placement on the head to its merged placement.
    pub(super) fn three_way<Op: CommitOp>(
        &self,
        pass: &GatePass<Op>,
        (target, from): (BranchId, CommitId),
        rows: (&[RowSpace], &RowSpace),
        keys: &BTreeSet<RowKey>,
        decided: (&Resolutions, &BTreeSet<RowKey>),
    ) -> Result<(Tx, Vec<MergeConflict>), Error> {
        let mut tx = self.begin_tx(pass, target, None)?;
        tx.advancing = merge_advancing(from);
        self.three_way_on(tx, rows, keys, decided, true)
    }

    /// [`Home::three_way`] onto the already begun `tx`: a session of the
    /// target branch, an actor's when one is bound. Manual fields merge as
    /// `tx`'s transition decides: a branch merge escalates them, judging a
    /// field's condition only outside `blind` (rows the merging actor may
    /// not read); a replay or an adoption never does. `target_descends`
    /// says the target descends from every base (a merge or an adoption,
    /// not a replay).
    pub(super) fn three_way_on(
        &self,
        mut tx: Tx,
        rows: (&[RowSpace], &RowSpace),
        keys: &BTreeSet<RowKey>,
        (resolutions, blind): (&Resolutions, &BTreeSet<RowKey>),
        target_descends: bool,
    ) -> Result<(Tx, Vec<MergeConflict>), Error> {
        let manual = match tx.transition().laws().manual_fields {
            ManualLaw::Escalate => ManualMerge::Escalate { blind },
            ManualLaw::MergeAsAnyField | ManualLaw::NotMerged => ManualMerge::Off,
        };
        let schema = &self.shared.schema;
        let derived: BTreeSet<_> = schema.derived().iter().map(|decl| decl.output).collect();
        let mut merged = BTreeSet::new();
        for key in keys {
            // Claims and holder indexes are rebuilt from the merged rows;
            // derived outputs are recomputed by the seal.
            let output = key.cluster() < RESERVED_CLUSTERS && derived.contains(&key.aspect());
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
        };
        let mut outcome = merge_rows(schema, &sides, &keys, resolutions)?;
        tx.governed.resolved = outcome.resolved;
        // Joining histories restamps even equal cells unless FieldMerge.keepTarget
        // omitted the write. A reapplied merge joins its source again.
        // Single-parent picks and reverts preserve equal cells.
        let joins = target_descends || tx.advancing.merge_source.is_some();
        let clock = tx.commit_clock()?;
        for (key, after) in &mut outcome.writes {
            if tx.advancing.merge_source.is_none()
                && crate::naming::is_lineage_row(key)
                && let Some(cell) = after
            {
                let prior = tx.rows.get_committed(key)?;
                crate::naming::Record::replay_retirement(cell, prior.as_ref(), clock)?;
            }
            match after {
                Some(fields) if joins => tx.rows.restamp(*key, fields.clone())?,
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
        let (settled, dead) = deletions.settle(&mut tx.rows, &keys, &conflicted)?;
        conflicts.extend(dead);
        writes.extend(settled);
        // Claims are decided for a complete merge only; until every conflict
        // is resolved there is none to commit, only conflicts to report.
        if conflicts.is_empty() {
            tx.remove_departed_outputs(&writes)?;
            reclaim_merged(&tx.schema, &mut tx.rows, &writes, tx.previewer.as_ref())?;
        }
        Ok((tx, conflicts))
    }

    /// Merges `source` into `target`: up to date, a fast-forward, or a
    /// merge commit. Refused with the conflict count when any remain, when
    /// the plan differs from the previewed one, and when `target` moved
    /// after the plan. The merge gate reads its facts as the fast-forward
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
        // One fence per operation: a merge, up to date too, is refused once
        // the home began closing.
        let pass = admit::<MergeBranchOp>(&self.shared.admission)?;
        let root = self.root()?;
        let rules = self.shared.schema.invariant_digest();
        // The rule set the merged source head carries, as planned.
        let carried = root.reference(source)?.reconciled;
        let (into, from, (advance, bases), digest) =
            self.plan(&root, target, source, &options.resolutions)?;
        if options.expected.is_some_and(|expected| expected != digest) {
            return Err(Error::MergePlanChanged);
        }
        let inputs = merge_inputs(&root, (into, from), &bases)?;
        let (keys, source_rows) = (&inputs.source_keys, &inputs.source);
        if advance == MergeAdvance::UpToDate {
            self.admit_on_head(
                &root,
                (target, source),
                (source_rows, keys),
                (options, None),
            )?;
            return Ok(Receipt {
                commit: Some(into),
                branch: Some(target),
                lsn: 0,
                effects: Vec::new(),
                derived: crate::DerivedReport::default(),
                stages: Vec::new(),
                affected: 0,
            });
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
            // The rows checked are `from`'s own — the commit the target
            // moves to — never the source's head, which may move on. A home
            // grant naming a co-disclosed row is never written under this
            // program, so none lands meanwhile.
            let drafts = (
                &mut Draft::new(source_rows.clone()),
                &mut Draft::new(root.home_rows.clone()),
            );
            // An unfenced source already carries the rule set on its head.
            let schema = &self.shared.schema;
            let fenced = reconcile_by_law(Transition::FastForward, carried, schema, drafts)?;
            let reconciled = if fenced { rules } else { carried };
            let lanes = self.lanes(&[target, source])?;
            return self
                .publish(&pass, &lanes, |now| {
                    // What the target's policy demands is decided again on
                    // the head published over: a merge that now needs a
                    // commit to record its approvals on lands as one on retry.
                    if now.reference(target)?.head != into
                        || self.lands_by_commit(now, target, &inputs, keys)?
                    {
                        return Err(Error::HeadMoved { branch: target });
                    }
                    let judged = (options, Some(&landing));
                    self.admit_on_head(now, (target, source), (source_rows, keys), judged)?;
                    Ok(Some((
                        RootDelta::Move {
                            branch: target,
                            movement: Move::FastForward {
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
        // A manual condition is never evaluated on a row the actor may not
        // read: the change escalates there unjudged.
        let blind = match options.actor {
            Some(actor) => {
                let views = self.views_of(&root, (target, source), Reader::new(actor))?;
                let head = &root.head(target)?.snapshot.rows;
                self.blind_keys(&views, (head, source_rows), &inputs.keys)?
            }
            None => BTreeSet::new(),
        };
        let (mut tx, conflicts) = self.three_way(
            &pass,
            (target, from),
            (&inputs.bases, source_rows),
            &inputs.keys,
            (&options.resolutions, &blind),
        )?;
        if tx.reference.head != into {
            return Err(Error::HeadMoved { branch: target });
        }
        if !conflicts.is_empty() {
            // S8: whether conflicts remain, and how many, is told only to
            // an actor admitted to merge every row they and the merge touch.
            let mut judged = keys.clone();
            judged.extend(tx.rows.written());
            judged.extend(conflicts.iter().map(|conflict| conflict.key));
            let source_ref = *tx.base.reference(source)?;
            let reference = tx.reference;
            self.admit_before_conflicts(
                &mut tx,
                (&reference, &source_ref),
                source_rows,
                &judged,
                options.actor,
            )?;
            return Err(Error::MergeConflicts {
                conflicts: conflicts.len(),
            });
        }
        let (reference, head) = (tx.reference, tx.rows.base().clone());
        let source_ref = *tx.base.reference(source)?;
        // Everything the merge writes on the target is judged, not only the
        // source's diff: deletions it settles and holders it reconciles too.
        let mut written = keys.clone();
        written.extend(tx.rows.written());
        let evidence = MergeEvidence {
            digest,
            authors: authors_of(&root, from, &bases)?,
            resolving: resolving(&tx, source_rows)?,
        };
        let admitted = tx.with_facts(|facts| {
            self.admit_merge(
                (&reference, &source_ref),
                (&head, source_rows),
                &written,
                (options, Some(&evidence)),
                facts,
            )
        })??;
        tx.governed.mover = admitted.mover;
        tx.governed.landing = Some((from, bases));
        tx.governed.approvers = admitted.approvers;
        tx.governed.bypassed = admitted.bypassed;
        tx.kind = CommitKind::Merge;
        if let Some(note) = note {
            note(&mut tx)?;
        }
        tx.reconcile(carried)?;
        self.commit_with(&pass, tx, &[source], |_| Ok(()))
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
