//! Three-way history operations: merge, cherry-pick, revert, re-applying an
//! undone merge and adopting a gesture. Each builds an ordinary transaction
//! on the target branch from the merged rows, so laws, derived outputs and
//! the fence apply exactly as to a hand-written commit. Derived outputs are
//! never merged: their inputs are, and the seal recomputes them.

use std::collections::BTreeSet;

use worth_authz::{Audience, BranchAuthorization, MergeRequest, RowRef};
use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::MergePlanDigest;

use super::publish::Receipt;
use super::Home;
use crate::commit::{Advance, Advancing, DbRoot, Move, RootDelta, Tx};
use crate::constraints::{directory_key, Facts, Placement};
use crate::git::{merge_rows, CommitKind, MergeConflict, MergeSides, Resolutions, Sharing};
use crate::rows::{RowKey, RowSpace, RESERVED_CLUSTERS};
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
fn written(root: &DbRoot, head: CommitId, below: CommitId) -> Result<BTreeSet<RowKey>, Error> {
    let mut keys = BTreeSet::new();
    for node in root.graph.exclusive(head, below)? {
        keys.extend(node.writes.load()?.iter().map(|write| write.key));
    }
    Ok(keys)
}

impl Home {
    /// A transaction on `target` holding the three-way merge of `keys`, or
    /// the conflicts that block it.
    fn three_way(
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

    /// Admits a merge into a shared branch through the ReBAC merge gate.
    fn admit_merge(
        &self,
        root: &DbRoot,
        target: BranchId,
        source: BranchId,
        keys: &BTreeSet<RowKey>,
        options: &MergeOptions,
    ) -> Result<(), Error> {
        let Sharing::Shared(protection) = root.reference(target)?.sharing else {
            return Ok(());
        };
        let actor = options
            .actor
            .ok_or(Error::Schema("a shared branch merges only with an actor"))?;
        let head_node = root.head(target)?;
        let head = &head_node.snapshot.rows;
        let mut touched = BTreeSet::new();
        for key in keys {
            if let Some(row) = head.get(&directory_key(key.entity()))? {
                touched.insert(RowRef::new(
                    key.entity(),
                    Placement::decode(row.cell())?.scope,
                ));
            }
        }
        let touched: Vec<RowRef> = touched.into_iter().collect();
        let mut request =
            MergeRequest::new(Audience::new(actor, target, self.now()?), source, &touched)
                .protected_by(protection);
        if let Some(approver) = options.approver {
            request = request.approved_by(approver);
        }
        let facts = Facts::new(&root.home_rows, head);
        let admitted = BranchAuthorization::all_from(self.shared.schema.policy().clone())
            .merge_gate()
            .admit(&facts, &request);
        facts.settle()?;
        admitted?;
        Ok(())
    }

    /// Merges `source` into `target`: up to date, a fast-forward, or a
    /// merge commit. Refused with the conflict count when any remain, and
    /// when the plan differs from the previewed one.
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
        self.admit_merge(&root, target, source, &keys, options)?;
        if bases.contains(&from) {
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
                    if now.reference(target)?.head != into {
                        return Err(Error::HeadMoved { branch: target });
                    }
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
            (
                &root.commit(base)?.snapshot.rows,
                &root.commit(from)?.snapshot.rows,
            ),
            &all,
            &options.resolutions,
        )?;
        if !conflicts.is_empty() {
            return Err(Error::MergeConflicts {
                conflicts: conflicts.len(),
            });
        }
        tx.kind = CommitKind::Merge;
        tx.advancing = Advancing {
            advance: Advance::Merge,
            merge_source: Some(from),
        };
        self.commit(tx).into_result()
    }

    /// Applies what `commit` changed relative to its first parent onto
    /// `branch`'s head (`reverse`: undoes it instead).
    fn replay(
        &self,
        branch: BranchId,
        commit: CommitId,
        reverse: bool,
        advancing: Advancing,
        kind: CommitKind,
    ) -> Result<Receipt, Error> {
        let root = self.root()?;
        let node = root.commit(commit)?;
        let parent = *node
            .parents
            .first()
            .ok_or(Error::Schema("the root commit changes nothing"))?;
        let parent = root.commit(parent)?;
        let (before, after) = (&parent.snapshot.rows, &node.snapshot.rows);
        let keys = node.writes.load()?.iter().map(|write| write.key).collect();
        let rows = if reverse {
            (after, before)
        } else {
            (before, after)
        };
        let (mut tx, conflicts) = self.three_way(branch, rows, &keys, &Resolutions::new())?;
        if !conflicts.is_empty() {
            return Err(Error::MergeConflicts {
                conflicts: conflicts.len(),
            });
        }
        (tx.kind, tx.advancing) = (kind, advancing);
        self.commit(tx).into_result()
    }

    pub fn cherry_pick(&self, branch: BranchId, commit: CommitId) -> Result<Receipt, Error> {
        self.replay(
            branch,
            commit,
            false,
            Advancing {
                advance: Advance::UserCommit,
                merge_source: None,
            },
            CommitKind::CherryPick,
        )
    }

    pub fn revert_commit(&self, branch: BranchId, commit: CommitId) -> Result<Receipt, Error> {
        self.replay(
            branch,
            commit,
            true,
            Advancing {
                advance: Advance::UserCommit,
                merge_source: None,
            },
            CommitKind::Revert,
        )
    }

    /// Re-applies a merge that was undone or reverted, as a merge of the
    /// same source again.
    pub fn reapply_undone_merge(
        &self,
        branch: BranchId,
        merge: CommitId,
    ) -> Result<Receipt, Error> {
        let source = *self
            .root()?
            .commit(merge)?
            .parents
            .get(1)
            .ok_or(Error::Schema("not a merge commit"))?;
        self.replay(
            branch,
            merge,
            false,
            Advancing {
                advance: Advance::Merge,
                merge_source: Some(source),
            },
            CommitKind::Merge,
        )
    }

    /// Adopts a gesture: its net change becomes one commit on the branch it
    /// was opened over, and the gesture branch closes in the same delta.
    pub fn adopt_gesture(&self, gesture: BranchId) -> Result<Receipt, Error> {
        let root = self.root()?;
        let parent = root
            .reference(gesture)?
            .gesture_of
            .ok_or(Error::NotAGesture(gesture))?;
        let (into, from) = (root.reference(parent)?.head, root.reference(gesture)?.head);
        let base = *root
            .graph
            .merge_bases(into, from)?
            .first()
            .ok_or(Error::Corrupt("unrelated histories"))?;
        let keys = written(&root, from, base)?
            .union(&written(&root, into, base)?)
            .copied()
            .collect();
        let (mut tx, conflicts) = self.three_way(
            parent,
            (
                &root.commit(base)?.snapshot.rows,
                &root.commit(from)?.snapshot.rows,
            ),
            &keys,
            &Resolutions::new(),
        )?;
        if !conflicts.is_empty() {
            return Err(Error::MergeConflicts {
                conflicts: conflicts.len(),
            });
        }
        (tx.kind, tx.advancing) = (
            CommitKind::GestureAdopt,
            Advancing {
                advance: Advance::GestureAdopt,
                merge_source: None,
            },
        );
        self.commit(tx).into_result()
    }
}
