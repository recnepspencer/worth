//! Merging branches. A merge builds an ordinary transaction on the target
//! branch from the three-way merged rows, so laws, derived outputs and the
//! fence apply exactly as to a hand-written commit. Derived outputs are
//! never merged: their inputs are, and the seal recomputes them.

use std::collections::BTreeSet;

use worth_authz::{Audience, BranchAuthorization, MergeRequest, RowRef};
use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::MergePlanDigest;

use super::publish::Receipt;
use super::Home;
use crate::commit::{Advance, Advancing, DbRoot, Move, RootDelta, Tx};
use crate::constraints::{directory_key, Facts, Placement};
use crate::git::{
    merge_rows, BranchRef, CommitKind, MergeConflict, MergeSides, Resolutions, Sharing,
};
use crate::rows::{RowKey, RowRead, RowSpace, RESERVED_CLUSTERS};
use crate::Error;

/// How to merge: conflict choices, the plan the caller previewed, and who
/// merges and approves on a protected branch.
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
    /// A transaction on `target` holding the three-way merge of `keys`, or
    /// the conflicts that block it.
    pub(super) fn three_way(
        &self,
        target: BranchId,
        rows: (&RowSpace, &RowSpace),
        keys: &BTreeSet<RowKey>,
        resolutions: &Resolutions,
    ) -> Result<(Tx, Vec<MergeConflict>), Error> {
        let mut tx = self.begin(target)?;
        let derived: BTreeSet<_> = self
            .shared
            .schema
            .derived()
            .iter()
            .map(|decl| decl.output)
            .collect();
        let keys: BTreeSet<RowKey> = keys
            .iter()
            .filter(|key| !derived.contains(&key.aspect()) || key.cluster() >= RESERVED_CLUSTERS)
            .copied()
            .collect();
        let sides = MergeSides {
            base: rows.0,
            target: tx.rows.base(),
            source: rows.1,
        };
        let outcome = merge_rows(&self.shared.schema, &sides, &keys, resolutions)?;
        for (key, after) in outcome.writes {
            match after {
                Some(fields) => tx.rows.put(key, fields)?,
                None => tx.rows.delete(key)?,
            }
        }
        Ok((tx, outcome.conflicts))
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

    pub fn preview_merge(
        &self,
        target: BranchId,
        source: BranchId,
        resolutions: &Resolutions,
    ) -> Result<MergePreview, Error> {
        let root = self.root()?;
        let (into, from, bases, digest) = self.plan(&root, target, source, resolutions)?;
        let up_to_date = bases.contains(&from);
        let fast_forward = !up_to_date && bases.contains(&into);
        let conflicts = match (up_to_date, fast_forward, bases.first()) {
            (false, false, Some(base)) => {
                let keys = written(&root, from, *base)?
                    .union(&written(&root, into, *base)?)
                    .copied()
                    .collect();
                self.three_way(
                    target,
                    (
                        &root.commit(*base)?.snapshot.rows,
                        &root.commit(from)?.snapshot.rows,
                    ),
                    &keys,
                    resolutions,
                )?
                .1
            }
            _ => Vec::new(),
        };
        Ok(MergePreview {
            digest,
            conflicts,
            fast_forward,
            up_to_date,
        })
    }

    /// Admits a merge into `target` through the ReBAC merge gate, reading
    /// grants and relations through `facts`. Each touched entity's scope is
    /// its scope on the target head, or on the source for an entity the
    /// merge creates.
    fn admit_merge<H: RowRead + ?Sized, B: RowRead + ?Sized>(
        &self,
        target: &BranchRef,
        source: BranchId,
        rows: (&RowSpace, &RowSpace),
        keys: &BTreeSet<RowKey>,
        options: &MergeOptions,
        facts: &Facts<'_, H, B>,
    ) -> Result<(), Error> {
        let Sharing::Shared(protection) = target.sharing else {
            return Ok(());
        };
        let actor = options
            .actor
            .ok_or(Error::Schema("a shared branch merges only with an actor"))?;
        let mut touched = BTreeSet::new();
        for key in keys {
            let entity = key.entity();
            let found = match rows.0.get(&directory_key(entity))? {
                Some(row) => Some(row),
                None => rows.1.get(&directory_key(entity))?,
            };
            if let Some(row) = found {
                touched.insert(RowRef::new(entity, Placement::decode(row.cell())?.scope));
            }
        }
        let touched: Vec<RowRef> = touched.into_iter().collect();
        let mut request = MergeRequest::new(
            Audience::new(actor, target.id, self.now()?),
            source,
            &touched,
        )
        .protected_by(protection);
        if let Some(approver) = options.approver {
            request = request.approved_by(approver);
        }
        BranchAuthorization::all_from(self.shared.schema.policy().clone())
            .merge_gate()
            .admit(facts, &request)?;
        Ok(())
    }

    /// Merges `source` into `target`: up to date, a fast-forward, or a
    /// merge commit. Refused with the conflict count when any remain, when
    /// the plan differs from the previewed one, and when `target` moved
    /// after the plan. The merge gate reads its facts under the writer lock
    /// (fast-forward) or through the merge commit's tracked drafts, so a
    /// revocation racing the merge refuses it.
    pub fn merge_branch(
        &self,
        target: BranchId,
        source: BranchId,
        options: &MergeOptions,
    ) -> Result<Receipt, Error> {
        let root = self.root()?;
        let (into, from, bases, digest) = self.plan(&root, target, source, &options.resolutions)?;
        if options.expected.is_some_and(|expected| expected != digest) {
            return Err(Error::MergePlanChanged);
        }
        let base = *bases.first().ok_or(Error::Corrupt("unrelated histories"))?;
        let keys: BTreeSet<RowKey> = written(&root, from, base)?;
        let source_rows = root.commit(from)?.snapshot.rows.clone();
        if bases.contains(&from) {
            let head = &root.head(target)?.snapshot.rows;
            let facts = Facts::new(&root.home_rows, head);
            let admitted = self.admit_merge(
                root.reference(target)?,
                source,
                (head, &source_rows),
                &keys,
                options,
                &facts,
            );
            facts.settle()?;
            admitted?;
            return Ok(Receipt {
                commit: Some(into),
                branch: Some(target),
                lsn: 0,
                effects: Vec::new(),
            });
        }
        if bases.contains(&into) {
            return self
                .publish(|now| {
                    let reference = now.reference(target)?;
                    if reference.head != into {
                        return Err(Error::HeadMoved { branch: target });
                    }
                    let head = &now.head(target)?.snapshot.rows;
                    let facts = Facts::new(&now.home_rows, head);
                    let admitted = self.admit_merge(
                        reference,
                        source,
                        (head, &source_rows),
                        &keys,
                        options,
                        &facts,
                    );
                    facts.settle()?;
                    admitted?;
                    Ok(Some((
                        RootDelta::Move {
                            branch: target,
                            movement: Move::FastForward { to: from },
                            home: Vec::new(),
                            effects: Vec::new(),
                        },
                        None,
                    )))
                })
                .into_result();
        }
        let all = keys.union(&written(&root, into, base)?).copied().collect();
        let (mut tx, conflicts) = self.three_way(
            target,
            (&root.commit(base)?.snapshot.rows, &source_rows),
            &all,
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
        tx.with_facts(|facts| {
            self.admit_merge(
                &reference,
                source,
                (&head, &source_rows),
                &keys,
                options,
                facts,
            )
        })??;
        tx.kind = CommitKind::Merge;
        tx.advancing = Advancing {
            advance: Advance::Merge,
            merge_source: Some(from),
        };
        self.commit(tx).into_result()
    }
}
