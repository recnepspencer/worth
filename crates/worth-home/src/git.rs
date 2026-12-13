//! Branch movements: forks, gestures, undo and redo (with their effects),
//! sharing, deletion, compare-and-set program transitions and memo
//! writes. Each is one root delta decided under the lanes of the branches
//! it moves; memo writes move none.

use worth_authz::Ability;
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_value::Value;

use super::publish::{CommitOutcome, Receipt};
use super::Home;
use crate::Error;
use worth_relational::decode_effect;
use worth_relational::{
    admit, BeginGestureOp, CancelGestureOp, GatePass, GatedOp, MemoPutOp, RedoOp, SetSharingOp,
    UndoOp,
};
use worth_relational::{cancel, effect_key, reinstate, EffectState};
use worth_relational::{cell, BranchSharingRow, LoggedWrite, RowKey, SystemCluster};
use worth_relational::{fork_plane, protection_key, ForkGrantCeiling};
use worth_relational::{CommitKind, CommitNode, DurabilityPolicy, ExpectedHeadToken, Sharing};
use worth_relational::{DbRoot, Move, RootDelta, Tx, Validity};

/// A bare branch rewinds its current head. History clients also bind the
/// rewind to the future they have preserved and its expected landing.
pub enum UndoTarget {
    Current(BranchId),
    Kept {
        branch: BranchId,
        head: CommitId,
        landing: CommitId,
        /// None when the branch already holds its future on the redo tip.
        line: Option<BranchId>,
    },
}

impl From<BranchId> for UndoTarget {
    fn from(branch: BranchId) -> Self {
        Self::Current(branch)
    }
}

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
    /// Publishes the delta `delta` decides under the lanes of `branches`,
    /// for the operation `pass` admitted; a delta that moves no branch is
    /// decided under the home lane.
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

    /// Publishes the home-wide delta `delta` decides once, under the home
    /// lane and the lanes of `branches`, returning a refusal of `delta` as
    /// it was raised, in the caller's error type.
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
    pub fn begin_gesture(&self, branch: BranchId) -> Result<BranchId, Error> {
        let pass = admit::<BeginGestureOp>(&self.shared.admission)?;
        self.publish_change(&pass, self.lanes(&[branch])?, |root, _| {
            if let Some(open) = root.reference(branch)?.gesture {
                return Err(Error::GestureActive(open));
            }
            let id = BranchId::new(root.next_branch);
            let fork = RootDelta::Fork {
                branch: id,
                from: branch,
                durability: DurabilityPolicy::MemoryOnly,
                gesture_of: Some(branch),
                live: false,
                ceiling: ForkGrantCeiling::inherit_all().masks(),
                home: fork_plane(&root.home_rows, branch, id)?,
            };
            Ok((fork, id))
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
            root.reference(gesture)?
                .gesture_of
                .ok_or(Error::NotAGesture(gesture))?;
            Ok(Some((
                RootDelta::Delete {
                    branch: gesture,
                    home: Vec::new(),
                },
                None,
            )))
        })
        .into_result()
    }

    /// `branch`'s protection, every flag of it, as its home row holds it.
    pub fn protection(&self, branch: BranchId) -> Result<worth_authz::BranchProtection, Error> {
        self.root()?.protection(branch)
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
            root.reference(branch)?;
            self.require_right(root, (branch, by), Ability::Protect, limits)?;
            let protection = match sharing {
                Sharing::Private => None,
                Sharing::Shared(protection) => Some(BranchSharingRow::of(protection).cell()),
            };
            Ok(RootDelta::Move {
                branch,
                movement: Move::Share(sharing),
                home: vec![LoggedWrite::authored(protection_key(branch), protection)],
                effects: Vec::new(),
            })
        })
    }

    /// Rewinds `branch` by its head's undo group. Pending effects of the
    /// undone commits are cancelled in the same delta; an undo is refused
    /// if any of them may already have been sent. Bound to a principal by
    /// `by`, it is refused unless that principal could write every row the
    /// undone commits wrote directly, under the branch's protection; any
    /// undo is refused unless every gate of the branch's policy holds over
    /// the head it rewinds to.
    pub fn undo(
        &self,
        target: impl Into<UndoTarget>,
        by: Option<EntityId>,
    ) -> Result<Receipt, Error> {
        self.undo_fenced(target.into(), by)
    }

    fn undo_fenced(&self, target: UndoTarget, by: Option<EntityId>) -> Result<Receipt, Error> {
        let pass = admit::<UndoOp>(&self.shared.admission)?;
        let (branch, keeper) = match target {
            UndoTarget::Current(branch) => (branch, None),
            UndoTarget::Kept { branch, line, .. } => (branch, line),
        };
        let mut lanes = vec![branch];
        lanes.extend(keeper);
        self.moved(&pass, &lanes, |root, limits| {
            if let UndoTarget::Kept { head, line, .. } = target {
                let current = root.reference(branch)?;
                let kept = match line {
                    Some(id) => root.branches.get(&id).is_some_and(|r| r.head == head),
                    None => current.redo_tip.is_some(),
                };
                if current.head != head || !kept {
                    return Err(Error::HeadMoved { branch });
                }
            }
            let (undone, to) = undo_span(root, branch)?;
            if let UndoTarget::Kept { landing, .. } = target
                && landing != to
            {
                return Err(Error::HeadMoved { branch });
            }
            self.rewind_admits(
                root,
                (branch, by),
                super::rewind::Direction::Undo,
                (&undone, to),
                limits,
            )?;
            let home = cancel_effects(branch, root, &undone)?;
            Ok(RootDelta::Move {
                branch,
                movement: Move::Undo { to },
                home,
                effects: Vec::new(),
            })
        })
    }

    /// Replays the next undone group of `branch`, re-enqueueing the effects
    /// its undo cancelled; governed by `by` and the branch's policy exactly
    /// as [`Home::undo`] is.
    pub fn redo(&self, branch: BranchId, by: Option<EntityId>) -> Result<Receipt, Error> {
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
            Ok(RootDelta::Move {
                branch,
                movement: Move::Redo { to: last.id },
                home,
                effects: Vec::new(),
            })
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
        let pass = admit::<MemoPutOp>(&self.shared.admission)?;
        self.moved(&pass, &[], |_, _| {
            Ok(RootDelta::Home {
                writes: vec![LoggedWrite::authored(
                    memo_key(key, aspect),
                    fields.clone().map(cell),
                )],
                effects: Vec::new(),
            })
        })
    }

    pub fn memo(&self, key: EntityId, aspect: SchemaAspectId) -> Result<Option<Vec<Value>>, Error> {
        Ok(self
            .root()?
            .home_rows
            .get(&memo_key(key, aspect))?
            .map(|row| row.cell().to_vec()))
    }
}
