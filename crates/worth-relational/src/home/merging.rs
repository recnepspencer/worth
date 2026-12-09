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
use crate::constraints::{directory_key, locate, reclaim, Facts, Placement};
use crate::git::{
    merge_rows, BranchRef, CommitKind, MergeConflict, MergeSides, Resolutions, Sharing,
};
use crate::rows::{
    Cell, RowKey, RowRead, RowSpace, Scope, SystemCluster, PRESENCE, RESERVED_CLUSTERS,
};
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

fn is_claim(key: &RowKey) -> bool {
    key.scope() == Scope::Branch && key.cluster() == SystemCluster::Unique.id()
}

/// Moves the unique claims of every merged aspect row from its value on
/// the target head to its merged value: first every claim it gives up,
/// then every claim it takes, refusing one another entity holds.
fn reclaim_merged(
    tx: &mut Tx,
    head: &RowSpace,
    writes: &[(RowKey, Option<Cell>)],
) -> Result<(), Error> {
    let mut moved = Vec::new();
    for (key, after) in writes {
        if key.scope() != Scope::Branch
            || key.cluster() >= RESERVED_CLUSTERS
            || key.aspect() == PRESENCE
        {
            continue;
        }
        let entity = key.entity();
        let placement = match locate(&mut tx.rows, entity)? {
            Some(placement) => placement,
            None => match head.get(&directory_key(entity))? {
                Some(row) => Placement::decode(row.cell())?,
                None => continue,
            },
        };
        let before = head.get(key)?.map(|row| row.cell().clone());
        moved.push((entity, placement, key.aspect(), before, after.clone()));
    }
    for (entity, placement, aspect, before, _) in &moved {
        let fields = (before.as_ref(), None);
        reclaim(
            &tx.schema,
            &mut tx.rows,
            *entity,
            *placement,
            *aspect,
            fields,
        )?;
    }
    for (entity, placement, aspect, _, after) in &moved {
        let fields = (None, after.as_ref());
        reclaim(
            &tx.schema,
            &mut tx.rows,
            *entity,
            *placement,
            *aspect,
            fields,
        )?;
    }
    Ok(())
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
    /// outputs, and each merged row moves its own claims here.
    pub(super) fn three_way(
        &self,
        target: BranchId,
        rows: (&[RowSpace], &RowSpace),
        keys: &BTreeSet<RowKey>,
        resolutions: &Resolutions,
    ) -> Result<(Tx, Vec<MergeConflict>), Error> {
        let mut tx = self.begin(target)?;
        let schema = &self.shared.schema;
        let derived: BTreeSet<_> = schema.derived().iter().map(|decl| decl.output).collect();
        let keys: BTreeSet<RowKey> = keys
            .iter()
            .filter(|key| !derived.contains(&key.aspect()) || key.cluster() >= RESERVED_CLUSTERS)
            .filter(|key| !is_claim(key))
            .copied()
            .collect();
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
        // Claims are decided for a complete merge only; until every conflict
        // is resolved there is none to commit, only conflicts to report.
        if outcome.conflicts.is_empty() {
            reclaim_merged(&mut tx, &head, &outcome.writes)?;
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
        let conflicts = if up_to_date || fast_forward {
            Vec::new()
        } else {
            let inputs = merge_inputs(&root, (into, from), &bases)?;
            let rows = (&inputs.bases[..], &inputs.source);
            self.three_way(target, rows, &inputs.keys, resolutions)?.1
        };
        Ok(MergePreview {
            digest,
            conflicts,
            fast_forward,
            up_to_date,
        })
    }

    /// Admits a merge into `target` through the ReBAC merge gate, reading
    /// grants and relations through `facts`. Each touched entity is decided
    /// at its partition on the target head and at its partition on the
    /// source, whichever exist.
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
            // Decided at the entity's partition on the target and on the
            // source, so moving it across partitions needs both.
            for side in [rows.0, rows.1] {
                if let Some(row) = side.get(&directory_key(entity))? {
                    touched.insert(RowRef::new(entity, Placement::decode(row.cell())?.scope));
                }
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
        let inputs = merge_inputs(&root, (into, from), &bases)?;
        let (keys, source_rows) = (&inputs.source_keys, &inputs.source);
        if bases.contains(&from) {
            let head = &root.head(target)?.snapshot.rows;
            let facts = Facts::new(&root.home_rows, head);
            let admitted = self.admit_merge(
                root.reference(target)?,
                source,
                (head, source_rows),
                keys,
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
                        (head, source_rows),
                        keys,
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
        let (mut tx, conflicts) = self.three_way(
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
        tx.with_facts(|facts| {
            self.admit_merge(
                &reference,
                source,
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
        self.commit(tx).into_result()
    }
}
