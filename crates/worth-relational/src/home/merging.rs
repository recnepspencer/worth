//! Merging branches. A merge builds an ordinary transaction on the target
//! branch from the three-way merged rows, so laws, derived outputs and the
//! fence apply exactly as to a hand-written commit. Derived outputs are
//! never merged: their inputs are, and the seal recomputes them.

use std::collections::BTreeSet;

use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::MergePlanDigest;

use super::deleted::Deletions;
use super::receipt::Receipt;
use super::Home;
use crate::commit::{Advance, Advancing, DbRoot, Move, RootDelta, Tx};
use crate::constraints::{check_all, reclaim_merged};
use crate::git::{
    merge_rows, reconcile_holders, CommitKind, MergeConflict, MergeSides, Resolutions,
};
use crate::lifecycle::{admit, GatePass, GatedOp, MergeBranchOp, PreviewMergeOp};
use crate::rows::{ClusterSpec, Draft, MergePolicy, RowKey, RowSpace, RESERVED_CLUSTERS};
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

/// Every key written on `head`'s side since `below`.
pub(super) fn written(
    root: &DbRoot,
    head: CommitId,
    below: CommitId,
) -> Result<BTreeSet<RowKey>, Error> {
    let mut keys = BTreeSet::new();
    for node in root.graph.exclusive(head, below)? {
        keys.extend(node.writes.load()?.iter().map(|write| write.key));
    }
    Ok(keys)
}

impl Home {
    /// A transaction on `target` holding the three-way merge of `keys`
    /// against every base in `rows.0`, or the conflicts that block it.
    /// Every key it inspects is a read the fence re-checks, so a replay
    /// rebased onto a moved head never rests on a stale decision. Derived
    /// outputs and unique claims are not merged: the seal recomputes the
    /// outputs, and each merged entity moves its own claims here,
    /// from its placement on the head to its merged placement.
    pub(super) fn three_way<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        target: BranchId,
        rows: (&[RowSpace], &RowSpace),
        keys: &BTreeSet<RowKey>,
        resolutions: &Resolutions,
    ) -> Result<(Tx, Vec<MergeConflict>), Error> {
        let tx = self.begin_tx(pass, target, None)?;
        self.three_way_on(tx, rows, keys, resolutions)
    }

    /// [`Home::three_way`] onto the already begun `tx`: a session of the
    /// target branch, an actor's when one is bound.
    pub(super) fn three_way_on(
        &self,
        mut tx: Tx,
        rows: (&[RowSpace], &RowSpace),
        keys: &BTreeSet<RowKey>,
        resolutions: &Resolutions,
    ) -> Result<(Tx, Vec<MergeConflict>), Error> {
        let schema = &self.shared.schema;
        let derived: BTreeSet<_> = schema.derived().iter().map(|decl| decl.output).collect();
        let mut merged = BTreeSet::new();
        for key in keys {
            // Claims and holder indexes are rebuilt from the merged rows;
            // derived outputs are recomputed by the seal.
            let output = key.cluster() < RESERVED_CLUSTERS && derived.contains(&key.aspect());
            if ClusterSpec::of(key)?.merge == MergePolicy::Raw && !output {
                merged.insert(*key);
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
        };
        let outcome = merge_rows(schema, &sides, &keys, resolutions)?;
        for (key, after) in &outcome.writes {
            match after {
                Some(fields) => tx.rows.put(*key, fields.clone())?,
                None => tx.rows.delete(*key)?,
            }
        }
        let clock = tx.reference.clock + 1;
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
        let (removed, dead) = deletions.settle(&mut tx.rows, &keys, &conflicted)?;
        conflicts.extend(dead);
        writes.extend(removed.into_iter().map(|key| (key, None)));
        // Claims are decided for a complete merge only; until every conflict
        // is resolved there is none to commit, only conflicts to report.
        if conflicts.is_empty() {
            reclaim_merged(&tx.schema, &mut tx.rows, &writes)?;
        }
        Ok((tx, conflicts))
    }

    fn plan(
        &self,
        root: &DbRoot,
        target: BranchId,
        source: BranchId,
        resolutions: &Resolutions,
    ) -> Result<(CommitId, CommitId, Vec<CommitId>, MergePlanDigest), Error> {
        let (into, from) = (root.reference(target)?.head, root.reference(source)?.head);
        let bases = root.graph.merge_bases(into, from)?;
        let digest = resolutions.plan(into, from, &bases)?.digest();
        Ok((into, from, bases, digest))
    }

    /// What merging `source` into `target` would do now. A three-way merge
    /// whose rows merge cleanly is checked against the laws its merge
    /// commit would meet, each refusal reported as a law conflict.
    pub fn preview_merge(
        &self,
        target: BranchId,
        source: BranchId,
        resolutions: &Resolutions,
    ) -> Result<MergePreview, Error> {
        // One fence per operation: a preview, up to date or fast-forward
        // too, is refused once the home began closing.
        let pass = admit::<PreviewMergeOp>(&self.shared.admission)?;
        let root = self.root()?;
        let (into, from, bases, digest) = self.plan(&root, target, source, resolutions)?;
        let up_to_date = bases.contains(&from);
        let fast_forward = !up_to_date && bases.contains(&into);
        let conflicts = if up_to_date || fast_forward {
            Vec::new()
        } else {
            let inputs = merge_inputs(&root, (into, from), &bases)?;
            self.previewed_conflicts(&pass, target, &inputs, resolutions)?
        };
        Ok(MergePreview {
            digest,
            conflicts,
            fast_forward,
            up_to_date,
        })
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
        let fenced = !root.reference(source)?.reconciled.covers(rules);
        let (into, from, bases, digest) = self.plan(&root, target, source, &options.resolutions)?;
        if options.expected.is_some_and(|expected| expected != digest) {
            return Err(Error::MergePlanChanged);
        }
        let inputs = merge_inputs(&root, (into, from), &bases)?;
        let (keys, source_rows) = (&inputs.source_keys, &inputs.source);
        if bases.contains(&from) {
            self.admit_on_head(&root, (target, source), (source_rows, keys), options)?;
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
        if bases.contains(&into) {
            let reconciled = match fenced {
                // The rows checked are `from`'s own — the commit the target
                // moves to — never the source's head, which may move on.
                true => {
                    check_all(&self.shared.schema, &mut Draft::new(source_rows.clone()))?;
                    rules
                }
                // An unfenced source already carries the rule set on its head.
                false => root.reference(source)?.reconciled,
            };
            let lanes = self.lanes(&[target, source])?;
            return self
                .publish(&pass, &lanes, |now| {
                    if now.reference(target)?.head != into {
                        return Err(Error::HeadMoved { branch: target });
                    }
                    self.admit_on_head(now, (target, source), (source_rows, keys), options)?;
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
        let (mut tx, conflicts) = self.three_way(
            &pass,
            target,
            (&inputs.bases, source_rows),
            &inputs.keys,
            &options.resolutions,
        )?;
        if tx.reference.head != into {
            return Err(Error::HeadMoved { branch: target });
        }
        if !conflicts.is_empty() {
            return Err(Error::MergeConflicts {
                conflicts: conflicts.len(),
            });
        }
        let (reference, head) = (tx.reference, tx.rows.base().clone());
        let source_ref = *tx.base.reference(source)?;
        tx.with_facts(|facts| {
            self.admit_merge(
                (&reference, &source_ref),
                (&head, source_rows),
                keys,
                options,
                facts,
            )
        })??;
        tx.kind = CommitKind::Merge;
        tx.advancing = Advancing {
            advance: Advance::Merge,
            merge_source: Some(from),
            adopts: None,
        };
        if let Some(note) = note {
            note(&mut tx)?;
        }
        if fenced {
            check_all(&self.shared.schema, &mut tx.rows)?;
            tx.reconciles = true;
        }
        self.commit_with(&pass, tx, &[source], |_| Ok(()))
            .into_result()
    }
}
