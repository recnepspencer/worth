//! Branch movements: forks, gestures, undo and redo (with their effects), sharing, deletion,
//! compare-and-set program transitions. Each is one root delta decided under the
//! lanes of the branches it moves.

use super::{
    publish::{CommitOutcome, Receipt},
    record_edit::Records,
    HistoryLine, Home,
};
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use worth_authz::{Ability, BranchProtection};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{
    admit, cancel, decode_effect, effect_key, fork_plane, protection_key, reinstate,
    BeginGestureOp, BranchSharingRow, CancelGestureOp, CommitKind, CommitNode, DbRoot,
    DurabilityPolicy, EffectState, ExpectedHeadToken, ForkGrantCeiling, GatePass, GatedOp,
    LoggedWrite, Move, RedoOp, RefOp, RootDelta, SetSharingOp, Sharing, Tx, UndoOp, Validity,
};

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

fn require_head(root: &DbRoot, expected: &ExpectedHeadToken) -> Result<(), Error> {
    let branch = expected.branch();
    if root.reference(branch)?.token(root.home) != *expected {
        return Err(Error::HeadMoved { branch });
    }
    Ok(())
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
        let lanes = self.gesture_lanes(gesture, &[gesture, parent])?;
        self.publish(&pass, lanes, |root, _| {
            let (mut ops, mut writes) = (Vec::new(), Vec::new());
            close_gesture(root, gesture, &mut ops, &mut writes)?;
            Ok(Some((RootDelta::transaction(ops, writes), None)))
        })
        .into_result()
    }
    /// `branch`'s protection, every flag of it, as the schema's policies
    /// enforce what its home row holds.
    pub fn protection(&self, branch: BranchId) -> Result<worth_authz::BranchProtection, Error> {
        admit::<worth_relational::PinSnapshotOp>(&self.shared.admission)?;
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
    /// Rewinds the group observed at `from`. Pending effects of the undone commits are
    /// cancelled in the same delta; an undo is refused if any of them may already have been
    /// sent. Bound to a principal by `by`, it is refused unless that principal could write every
    /// row the undone commits wrote directly, under the branch's protection; any undo is refused
    /// unless every gate of the branch's policy holds over the head it rewinds to.
    pub fn undo(&self, from: &ExpectedHeadToken, by: Option<EntityId>) -> Result<Receipt, Error> {
        let branch = from.branch();
        let pass = admit::<UndoOp>(&self.shared.admission)?;
        self.moved(&pass, &[branch], |root, limits| {
            let (to, home) = self.undone(root, (from, by.map(Into::into)), limits)?;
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
        (from, by): (&ExpectedHeadToken, Option<worth_relational::Reader>),
        limits: &mut Validity,
    ) -> Result<(CommitId, Vec<LoggedWrite>), Error> {
        require_head(root, from)?;
        let branch = from.branch();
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
    /// Replays the next undone group on `to` while both `from` and `to` still stand,
    /// re-enqueueing the effects its undo cancelled;
    /// governed by `by` and the branch's policy exactly as [`Home::undo`] is.
    pub fn redo(
        &self,
        from: &ExpectedHeadToken,
        to: &ExpectedHeadToken,
        by: Option<worth_relational::Reader>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<RedoOp>(&self.shared.admission)?;
        let branch = to.branch();
        self.moved(&pass, &[from.branch(), branch], |root, limits| {
            require_head(root, from)?;
            require_head(root, to)?;
            if from.head() != to.head() {
                return Err(Error::NothingToRedo);
            }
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

/// A line can itself be edited and undone. Parents precede children in
/// branch-id order, so one pass attributes the entire memory-only subtree.
/// A durable fork always starts independent history.
pub(super) fn gesture_owners(root: &DbRoot, lines: &[HistoryLine]) -> BTreeMap<BranchId, BranchId> {
    let mut owners = BTreeMap::new();
    for line in lines {
        let parent = line.parent();
        if root
            .branches
            .get(&line.line())
            .is_some_and(|r| r.durability == DurabilityPolicy::MemoryOnly)
            && let Some(owner) = owners.get(&parent).copied().or_else(|| {
                root.branches
                    .get(&parent)
                    .filter(|r| r.is_gesture())
                    .map(|_| parent)
            })
        {
            owners.insert(line.line(), owner);
        }
    }
    owners
}

fn gesture_lines(root: &DbRoot, gesture: BranchId) -> Result<Vec<BranchId>, Error> {
    let lines = Records::new(root).lines()?;
    Ok(gesture_owners(root, &lines)
        .into_iter()
        .filter_map(|(line, owner)| (owner == gesture).then_some(line))
        .collect())
}

/// Forget the records without advancing the published truncation boundary.
/// The references, planes and gesture link all retire in the same delta.
pub(super) fn close_gesture(
    root: &DbRoot,
    gesture: BranchId,
    ops: &mut Vec<RefOp>,
    writes: &mut Vec<LoggedWrite>,
) -> Result<(), Error> {
    let parent = root
        .reference(gesture)?
        .gesture_of
        .ok_or(Error::NotAGesture(gesture))?;
    let mut records = Records::new(root);
    for branch in gesture_lines(root, gesture)? {
        records.forget_line(branch, false)?;
        ops.push(RefOp::CloseRef { branch });
    }
    writes.extend(records.settled(Vec::new())?);
    ops.extend(closing(root, gesture, Some(parent)));
    Ok(())
}

impl Home {
    /// An undo may have opened another line while we waited. Reacquire
    /// in branch order until every source and its children are held.
    pub(super) fn gesture_lanes(
        &self,
        gesture: BranchId,
        branches: &[BranchId],
    ) -> Result<super::lanes::LaneSet, Error> {
        let mut root = self.root()?;
        loop {
            let mut requested = branches.to_vec();
            requested.extend(gesture_lines(&root, gesture)?);
            let lanes = self.lanes(&requested)?;
            let now = self.root()?;
            if std::sync::Arc::ptr_eq(&root, &now) || lanes.covers(&gesture_lines(&now, gesture)?) {
                return Ok(lanes);
            }
            root = now;
        }
    }

    /// After WAL replay, before the incarnation forgets gesture links,
    /// cancel any gesture with persisted futures through the ordinary cut.
    pub(super) fn discard_gesture_histories(&self) -> Result<(), Error> {
        let root = self.root()?;
        if root.branches.values().any(|r| r.is_gesture()) {
            let lines = Records::new(&root).lines()?;
            let gestures: BTreeSet<_> = gesture_owners(&root, &lines).into_values().collect();
            for gesture in gestures {
                self.cancel_gesture(gesture)?;
            }
        }
        Ok(())
    }
}
