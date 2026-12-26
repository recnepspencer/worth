//! Branch movements: forks, gestures, undo and redo (with their effects), sharing, deletion,
//! compare-and-set program transitions and memo writes. Each is one root delta decided under the
//! lanes of the branches it moves; memo writes move none.

use super::{
    publish::{CommitOutcome, Receipt},
    Home,
};
use crate::Error;
use worth_authz::{Ability, BranchProtection};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_relational::{
    admit, cancel, cell, decode_effect, effect_key, fork_plane, protection_key, reinstate,
    BeginGestureOp, BranchSharingRow, CancelGestureOp, CommitKind, CommitNode, DbRoot,
    DurabilityPolicy, EffectState, ExpectedHeadToken, ForkGrantCeiling, GatePass, GatedOp,
    LoggedWrite, MemoPutOp, Move, RedoOp, RefOp, RootDelta, RowKey, SetSharingOp, Sharing,
    SystemCluster, Tx, UndoOp, Validity,
};
use worth_value::Value;

fn memo_key(key: EntityId, aspect: SchemaAspectId) -> RowKey {
    RowKey::system(SystemCluster::Memo, key, aspect)
}

/// The commits an undo of `branch` rewinds: its head's undo group, newest
/// first, and the commit it rewinds to.
pub(super) fn undo_span(
    root: &DbRoot,
    branch: BranchId,
) -> Result<(Vec<std::sync::Arc<CommitNode>>, CommitId), Error> {
    let mut node = root.head(branch)?.clone();
    let group = node.undo_group;
    let mut undone = Vec::new();
    while let Some(parent) = node.parents.first().copied() {
        undone.push(node.clone());
        let next = root.commit(parent)?.clone();
        if group == 0 || next.undo_group != group || next.parents.is_empty() {
            return Ok((undone, parent));
        }
        node = next;
    }
    Err(Error::NothingToUndo)
}

/// The ledger rows that cancel every effect of `commits`; refuses if one
/// may already have been sent.
fn cancel_effects(
    branch: BranchId,
    root: &DbRoot,
    commits: &[std::sync::Arc<CommitNode>],
) -> Result<Vec<LoggedWrite>, Error> {
    let mut writes = Vec::new();
    let withdrawing: std::collections::BTreeSet<_> = commits
        .iter()
        .flat_map(|commit| commit.effects.iter().copied())
        .collect();
    for effect in &withdrawing {
        let Some(row) = root.home_rows.get(&effect_key(*effect))? else {
            continue;
        };
        let record = decode_effect(row.cell())?;
        if record.origin() != branch {
            continue;
        }
        let cancelled = cancel(record)?;
        if cancelled.is_dispatchable() {
            super::operation::release(root, &cancelled, &withdrawing, &mut writes)?;
        }
        writes.push(LoggedWrite::authored(
            effect_key(*effect),
            Some(worth_relational::encode_effect(&cancelled)),
        ));
    }
    writes.sort_by_key(|write| write.key);
    Ok(writes)
}
impl Home {
    /// Publishes the delta `delta` decides under the lanes of `branches`, for the operation
    /// `pass` admitted; a delta that moves no branch is decided under the home lane.
    pub(super) fn moved<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        branches: &[BranchId],
        mut delta: impl FnMut(&DbRoot, &mut Validity) -> Result<RootDelta, Error>,
    ) -> Result<Receipt, Error> {
        let lanes = self.lanes(branches)?;
        let mut decide = |root: &DbRoot, limits: &mut Validity| {
            delta(root, limits).map(|delta| Some((delta, None)))
        };
        let outcome = match branches.is_empty() {
            true => self.publish_home(pass, lanes, |root, limits| decide(root, limits))?,
            false => self.publish(pass, lanes, decide),
        };
        outcome.into_result()
    }
    /// Publishes the home-wide delta `delta` decides once, under the home lane and the lanes of
    /// `branches`, returning a refusal of `delta` as it was raised, in the caller's error type.
    pub(super) fn moved_with<Op: GatedOp, E: From<Error>>(
        &self,
        pass: &GatePass<Op>,
        branches: &[BranchId],
        delta: impl FnOnce(&DbRoot, &mut Validity) -> Result<RootDelta, E>,
    ) -> Result<Receipt, E> {
        let lanes = self.lanes(branches)?;
        let decided = self.publish_home(pass, lanes, |root, limits| {
            delta(root, limits).map(|delta| Some((delta, None)))
        });
        Ok(decided?.into_result()?)
    }
    /// Opens a memory-only gesture branch over `branch`; one at a time.
    /// Bound to a principal by `by`, it is refused unless that principal
    /// may commit to the branch as the root it opens on holds it.
    pub fn begin_gesture(&self, branch: BranchId, by: Option<EntityId>) -> Result<BranchId, Error> {
        let pass = admit::<BeginGestureOp>(&self.shared.admission)?;
        self.publish_change(&pass, self.lanes(&[branch])?, |root, limits| {
            self.require_right(root, (branch, by), Ability::Commit, limits)?;
            if let Some(open) = root.reference(branch)?.gesture {
                return Err(Error::GestureActive(open));
            }
            let id = BranchId::new(root.next_branch);
            let fork = RefOp::OpenRef {
                feature: false,
                origin: worth_authz::RefOrigin::BranchHead,
                branch: id,
                from: branch,
                durability: DurabilityPolicy::MemoryOnly,
                gesture_of: Some(branch),
                pinned: false,
                ceiling: ForkGrantCeiling::inherit_all(),
            };
            let link = RefOp::UpdateGestureLink {
                branch,
                gesture: Some(id),
            };
            let home = fork_plane(&root.home_rows, branch, id)?;
            Ok((RootDelta::transaction(vec![fork, link], home), id))
        })
    }
    /// Discards a gesture branch; a closing home still admits it until
    /// sealed, as it releases a holder the close waits for.
    pub fn cancel_gesture(&self, gesture: BranchId) -> Result<Receipt, Error> {
        let pass = admit::<CancelGestureOp>(&self.shared.admission)?;
        let parent = self
            .root()?
            .reference(gesture)?
            .gesture_of
            .ok_or(Error::NotAGesture(gesture))?;
        let lanes = self.lanes(&[gesture, parent])?;
        self.publish(&pass, lanes, |root, _| {
            let parent = root
                .reference(gesture)?
                .gesture_of
                .ok_or(Error::NotAGesture(gesture))?;
            let ops = closing(root, gesture, Some(parent));
            Ok(Some((RootDelta::transaction(ops, Vec::new()), None)))
        })
        .into_result()
    }
    /// `branch`'s protection, every flag of it, as the schema's policies
    /// enforce what its home row holds.
    pub fn protection(&self, branch: BranchId) -> Result<worth_authz::BranchProtection, Error> {
        let recorded = self.root()?.protection(branch)?;
        Ok(self.shared.schema.enforced(recorded))
    }
    /// Refuses recording a protection that names a policy with approvals
    /// and still admits the direct writes that would skip them.
    pub(super) fn admit_protection(&self, asked: BranchProtection) -> Result<(), Error> {
        match asked.policy() {
            Some(policy) if self.shared.schema.enforced(asked) != asked => {
                Err(Error::ApprovalsBypassed(policy))
            }
            Some(_) | None => Ok(()),
        }
    }
    /// Shares `branch` as `sharing` says. Bound to a principal by `by`, it
    /// is refused unless that principal holds protect on the branch as the
    /// root the change publishes onto holds it.
    pub fn set_sharing(
        &self,
        branch: BranchId,
        sharing: Sharing,
        by: Option<EntityId>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<SetSharingOp>(&self.shared.admission)?;
        self.moved(&pass, &[branch], |root, limits| {
            let row = self.sharing_write(root, branch, sharing, by, limits)?;
            Ok(RootDelta::transaction(
                vec![RefOp::SetSharing { branch, sharing }],
                vec![row],
            ))
        })
    }
    pub(super) fn sharing_write(
        &self,
        root: &DbRoot,
        branch: BranchId,
        sharing: Sharing,
        by: Option<EntityId>,
        limits: &mut Validity,
    ) -> Result<LoggedWrite, Error> {
        root.reference(branch)?;
        self.require_right(root, (branch, by), Ability::Protect, limits)?;
        self.admit_protection(sharing.protection())?;
        let protection = match sharing {
            Sharing::Private => None,
            Sharing::Shared(protection) => Some(BranchSharingRow::of(protection).cell()),
        };
        Ok(LoggedWrite::authored(protection_key(branch), protection))
    }
    /// Rewinds `branch` by its head's undo group. Pending effects of the undone commits are
    /// cancelled in the same delta; an undo is refused if any of them may already have been
    /// sent. Bound to a principal by `by`, it is refused unless that principal could write every
    /// row the undone commits wrote directly, under the branch's protection; any undo is refused
    /// unless every gate of the branch's policy holds over the head it rewinds to.
    pub fn undo(&self, branch: BranchId, by: Option<EntityId>) -> Result<Receipt, Error> {
        let pass = admit::<UndoOp>(&self.shared.admission)?;
        self.moved(&pass, &[branch], |root, limits| {
            let (to, home) = self.undone(root, (branch, by.map(Into::into)), limits)?;
            Ok(RootDelta::transaction(
                vec![RefOp::MoveRef {
                    branch,
                    movement: Move::Undo { to },
                }],
                home,
            ))
        })
    }
    /// Admits an undo of `branch` on `root` for `by`, answering the commit
    /// it rewinds to and the ledger rows that cancel its effects.
    pub(super) fn undone(
        &self,
        root: &DbRoot,
        (branch, by): (BranchId, Option<worth_relational::Reader>),
        limits: &mut Validity,
    ) -> Result<(CommitId, Vec<LoggedWrite>), Error> {
        let (undone, to) = undo_span(root, branch)?;
        self.rewind_admits(
            root,
            (branch, by),
            super::rewind::Direction::Undo,
            (&undone, to),
            limits,
        )?;
        Ok((to, cancel_effects(branch, root, &undone)?))
    }
    /// Replays the next undone group of `branch`, re-enqueueing the effects its undo cancelled;
    /// governed by `by` and the branch's policy exactly as [`Home::undo`] is.
    pub fn redo(
        &self,
        branch: BranchId,
        by: Option<worth_relational::Reader>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<RedoOp>(&self.shared.admission)?;
        self.moved(&pass, &[branch], |root, limits| {
            let reference = root.reference(branch)?;
            let tip = reference.redo_tip.ok_or(Error::NothingToRedo)?;
            let mut chain = Vec::new();
            let mut node = root.commit(tip)?.clone();
            while node.id != reference.head {
                chain.push(node.clone());
                let parent = *node.parents.first().ok_or(Error::NothingToRedo)?;
                node = root.commit(parent)?.clone();
            }
            chain.reverse();
            let group = chain.first().ok_or(Error::NothingToRedo)?.undo_group;
            let span = if group == 0 {
                1
            } else {
                chain
                    .iter()
                    .take_while(|commit| commit.undo_group == group)
                    .count()
            };
            let redone = chain.get(..span).ok_or(Error::NothingToRedo)?;
            let last = redone.last().ok_or(Error::NothingToRedo)?;
            self.rewind_admits(
                root,
                (branch, by),
                super::rewind::Direction::Redo,
                (redone, last.id),
                limits,
            )?;
            let mut home = Vec::new();
            for effect in redone.iter().flat_map(|commit| commit.effects.iter()) {
                if let Some(row) = root.home_rows.get(&effect_key(*effect))? {
                    let record = decode_effect(row.cell())?;
                    if record.origin() == branch && record.state() == EffectState::Cancelled {
                        home.push(LoggedWrite::authored(
                            effect_key(*effect),
                            Some(worth_relational::encode_effect(&reinstate(record)?)),
                        ));
                    }
                }
            }
            home.sort_by_key(|write| write.key);
            Ok(RootDelta::transaction(
                vec![RefOp::MoveRef {
                    branch,
                    movement: Move::Redo { to: last.id },
                }],
                home,
            ))
        })
    }
    /// Commits `tx` as `kind` for the operation `pass` admitted, only if
    /// its branch is still exactly at `expected`.
    pub(super) fn commit_at<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        tx: Tx,
        expected: ExpectedHeadToken,
        kind: CommitKind,
    ) -> CommitOutcome {
        let mut tx = tx;
        if let Err(refused) = tx.expect_head(&expected) {
            return CommitOutcome::ProvenNoEffect(refused);
        }
        tx.record_movement(kind);
        self.commit_checked(pass, tx, super::publish::group::FenceCheck::Ordinary)
    }
    /// Writes a tier-two memo row. It reads nothing, so it never conflicts
    /// with — and never overwrites — a concurrent grant change.
    pub fn memo_put(
        &self,
        key: EntityId,
        aspect: SchemaAspectId,
        fields: Option<Vec<Value>>,
    ) -> Result<Receipt, Error> {
        self.memo_put_batch(aspect, &[(key, fields)])
    }
    /// One root delta for a released reading and its demanded readings.
    pub fn memo_put_batch(
        &self,
        aspect: SchemaAspectId,
        rows: &[(EntityId, Option<Vec<Value>>)],
    ) -> Result<Receipt, Error> {
        let pass = admit::<MemoPutOp>(&self.shared.admission)?;
        self.moved(&pass, &[], |_, _| {
            let writes = rows
                .iter()
                .map(|(key, fields)| {
                    LoggedWrite::authored(memo_key(*key, aspect), fields.clone().map(cell))
                })
                .collect();
            Ok(RootDelta::transaction(Vec::new(), writes))
        })
    }
    /// Inspect selected memo rows on one root, checking inline metadata
    /// before following a spill belonging to a different audience.
    pub fn visit_memos<T>(
        &self,
        select: impl Fn(&worth_relational::StoredCell) -> Option<T>,
        mut visit: impl FnMut(T, &[Value]),
    ) -> Result<(), Error> {
        let root = self.root()?;
        let rows = &root.home_rows;
        let range = RowKey::cluster_range(worth_relational::Scope::Home, SystemCluster::Memo.id());
        rows.scan_while(&range, |_, row| {
            if let Some(subject) = select(row.cell()) {
                match row.cell().materialize(rows.pages()) {
                    Ok(fields) => visit(subject, &fields),
                    Err(Error::Store(worth_store::Error::BlobMissing { .. })) => (),
                    Err(Error::Store(_)) if self.store().is_snapshot() => (),
                    Err(error) => return Err(error),
                }
            }
            Ok(true)
        })
    }
    /// The tier-two memo row at `key`. One retired since this root was
    /// shown may have lost its spilled output, and the writer of a
    /// snapshot's directory may move or unlink any: that is a miss.
    pub fn memo(&self, key: EntityId, aspect: SchemaAspectId) -> Result<Option<Vec<Value>>, Error> {
        let root = self.root()?;
        let Some(row) = root.home_rows.get(&memo_key(key, aspect))? else {
            return Ok(None);
        };
        match row.cell().materialize(root.home_rows.pages()) {
            Ok(fields) => Ok(Some(fields.to_vec())),
            Err(Error::Store(worth_store::Error::BlobMissing { .. })) => Ok(None),
            Err(Error::Store(_)) if self.store().is_snapshot() => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// An adopted outer gesture can leave a nested gesture with no parent.
/// Cancelling the child still retires it, with no dangling unlink to replay.
pub(super) fn closing(root: &DbRoot, branch: BranchId, parent: Option<BranchId>) -> Vec<RefOp> {
    let mut ops = vec![RefOp::CloseRef { branch }];
    if let Some(parent) = parent
        && root.branches.contains_key(&parent)
    {
        ops.push(RefOp::UpdateGestureLink {
            branch: parent,
            gesture: None,
        });
    }
    ops
}
