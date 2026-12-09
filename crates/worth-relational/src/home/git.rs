//! Branch movements: forks, gestures, undo and redo (with their effects),
//! sharing, deletion, compare-and-set program transitions, tags and memo
//! writes. Each is one root delta decided under the writer lock.

use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_value::Value;

use super::publish::{CommitOutcome, Receipt};
use super::Home;
use crate::commit::{DbRoot, Move, RootDelta, Tx, MAIN};
use crate::constraints::{fork_plane, protection_key, ForkGrantCeiling};
use crate::effects::{cancel, effect_key, reinstate, EffectRecord, EffectState};
use crate::git::{CommitKind, CommitNode, DurabilityPolicy, ExpectedHeadToken, Sharing};
use crate::lifecycle::{
    admit, BeginGestureOp, CancelGestureOp, CommitExpectedOp, DeleteBranchOp, ForkOp, GatePass,
    GatedOp, MemoPutOp, RedoOp, SetSharingOp, TagFrontierOp, UndoOp,
};
use crate::rows::{cell, BranchSharingRow, LoggedWrite, RowKey, SystemCluster, TagRow, PRESENCE};
use crate::Error;

fn tag_key(tag: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Tags, tag, PRESENCE)
}

fn memo_key(key: EntityId, aspect: SchemaAspectId) -> RowKey {
    RowKey::system(SystemCluster::Memo, key, aspect)
}

fn tagged(root: &DbRoot, tag: EntityId) -> Result<Option<CommitId>, Error> {
    root.home_rows
        .get(&tag_key(tag))?
        .map(|row| TagRow::decode(row.cell()).map(|TagRow { commit }| commit))
        .transpose()
}

/// The commits an undo of `branch` rewinds: its head's undo group, newest
/// first, and the commit it rewinds to.
fn undo_span(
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
    root: &DbRoot,
    commits: &[std::sync::Arc<CommitNode>],
) -> Result<Vec<LoggedWrite>, Error> {
    let mut writes = Vec::new();
    for effect in commits.iter().flat_map(|commit| commit.effects.iter()) {
        let Some(row) = root.home_rows.get(&effect_key(*effect))? else {
            continue;
        };
        let cancelled = cancel(EffectRecord::decode(row.cell())?)?;
        writes.push(LoggedWrite::authored(
            effect_key(*effect),
            Some(cancelled.cell()),
        ));
    }
    writes.sort_by_key(|write| write.key);
    Ok(writes)
}

impl Home {
    /// Publishes the delta `delta` decides, for the operation `pass`
    /// admitted.
    pub(super) fn moved<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        delta: impl FnOnce(&DbRoot) -> Result<RootDelta, Error>,
    ) -> Result<Receipt, Error> {
        self.publish(pass, |root| delta(root).map(|delta| Some((delta, None))))
            .into_result()
    }

    /// Forks a new branch at `from`'s head, with every branch grant and
    /// the protection of `from`.
    pub fn fork(&self, from: BranchId, durability: DurabilityPolicy) -> Result<BranchId, Error> {
        self.fork_under(from, durability, ForkGrantCeiling::inherit_all())
    }

    /// Forks a new branch at `from`'s head. The fork receives `from`'s
    /// protection and its branch grants, each allow clamped to `ceiling`,
    /// in the fork's own delta; later changes to either branch's grants or
    /// protection, and any undo of either, never reach the other.
    pub fn fork_under(
        &self,
        from: BranchId,
        durability: DurabilityPolicy,
        ceiling: ForkGrantCeiling,
    ) -> Result<BranchId, Error> {
        let pass = admit::<ForkOp>(&self.shared.admission)?;
        let mut forked = None;
        self.moved(&pass, |root| {
            pass.clear(from, root.protection(from)?)?;
            let branch = BranchId::new(root.next_branch);
            forked = Some(branch);
            Ok(RootDelta::Fork {
                branch,
                from,
                durability,
                gesture_of: None,
                home: fork_plane(&root.home_rows, from, branch, ceiling)?,
            })
        })?;
        forked.ok_or(Error::Poisoned)
    }

    /// Opens a memory-only gesture branch over `branch`; one at a time.
    pub fn begin_gesture(&self, branch: BranchId) -> Result<BranchId, Error> {
        let pass = admit::<BeginGestureOp>(&self.shared.admission)?;
        let mut gesture = None;
        self.moved(&pass, |root| {
            if let Some(open) = root.reference(branch)?.gesture {
                return Err(Error::GestureActive(open));
            }
            let id = BranchId::new(root.next_branch);
            gesture = Some(id);
            Ok(RootDelta::Fork {
                branch: id,
                from: branch,
                durability: DurabilityPolicy::MemoryOnly,
                gesture_of: Some(branch),
                home: fork_plane(&root.home_rows, branch, id, ForkGrantCeiling::inherit_all())?,
            })
        })?;
        gesture.ok_or(Error::Poisoned)
    }

    /// Discards a gesture branch; a closing home still admits it until
    /// sealed, as it releases a holder the close waits for.
    pub fn cancel_gesture(&self, gesture: BranchId) -> Result<Receipt, Error> {
        let pass = admit::<CancelGestureOp>(&self.shared.admission)?;
        self.publish(&pass, |root| {
            root.reference(gesture)?
                .gesture_of
                .ok_or(Error::NotAGesture(gesture))?;
            Ok(Some((RootDelta::Delete { branch: gesture }, None)))
        })
        .into_result()
    }

    pub fn delete_branch(&self, branch: BranchId) -> Result<Receipt, Error> {
        let pass = admit::<DeleteBranchOp>(&self.shared.admission)?;
        self.moved(&pass, |root| {
            if branch == MAIN {
                return Err(Error::MainBranch);
            }
            if let Some(open) = root.reference(branch)?.gesture {
                return Err(Error::GestureActive(open));
            }
            pass.clear(branch, root.protection(branch)?)?;
            Ok(RootDelta::Delete { branch })
        })
    }

    /// `branch`'s protection, every flag of it, as its home row holds it.
    pub fn protection(&self, branch: BranchId) -> Result<worth_authz::BranchProtection, Error> {
        self.root()?.protection(branch)
    }

    pub fn set_sharing(&self, branch: BranchId, sharing: Sharing) -> Result<Receipt, Error> {
        let pass = admit::<SetSharingOp>(&self.shared.admission)?;
        self.moved(&pass, |root| {
            root.reference(branch)?;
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
    /// if any of them may already have been sent.
    pub fn undo(&self, branch: BranchId) -> Result<Receipt, Error> {
        let pass = admit::<UndoOp>(&self.shared.admission)?;
        self.moved(&pass, |root| {
            let (undone, to) = undo_span(root, branch)?;
            let home = cancel_effects(root, &undone)?;
            Ok(RootDelta::Move {
                branch,
                movement: Move::Undo { to },
                home,
                effects: Vec::new(),
            })
        })
    }

    /// Replays the next undone group of `branch`, re-enqueueing the effects
    /// its undo cancelled.
    pub fn redo(&self, branch: BranchId) -> Result<Receipt, Error> {
        let pass = admit::<RedoOp>(&self.shared.admission)?;
        self.moved(&pass, |root| {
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
            let mut home = Vec::new();
            for effect in redone.iter().flat_map(|commit| commit.effects.iter()) {
                if let Some(row) = root.home_rows.get(&effect_key(*effect))? {
                    let record = EffectRecord::decode(row.cell())?;
                    if record.state == EffectState::Cancelled {
                        home.push(LoggedWrite::authored(
                            effect_key(*effect),
                            Some(reinstate(record).cell()),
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

    /// Commits `tx` only if its branch is still exactly at `expected`: a
    /// program transition never rebases.
    pub fn commit_expected(
        &self,
        tx: Tx,
        expected: ExpectedHeadToken,
        kind: CommitKind,
    ) -> CommitOutcome {
        match admit::<CommitExpectedOp>(&self.shared.admission) {
            Ok(pass) => self.commit_at(&pass, tx, expected, kind),
            Err(closed) => CommitOutcome::ProvenNoEffect(closed),
        }
    }

    /// [`commit_expected`](Self::commit_expected) for the operation `pass`
    /// admitted.
    pub(super) fn commit_at<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        tx: Tx,
        expected: ExpectedHeadToken,
        kind: CommitKind,
    ) -> CommitOutcome {
        let mut tx = tx;
        tx.kind = kind;
        self.commit_checked(pass, tx, |root| {
            match root.reference(expected.branch)?.token(root.home) == expected {
                true => Ok(()),
                false => Err(Error::HeadMoved {
                    branch: expected.branch,
                }),
            }
        })
    }

    /// Points `tag` at `commit` if it currently points at `expected`.
    pub fn tag_frontier_expected(
        &self,
        tag: EntityId,
        expected: Option<CommitId>,
        commit: CommitId,
    ) -> Result<Receipt, Error> {
        let pass = admit::<TagFrontierOp>(&self.shared.admission)?;
        self.moved(&pass, |root| {
            root.commit(commit)?;
            if tagged(root, tag)? != expected {
                return Err(Error::TagMoved);
            }
            let after = TagRow { commit }.cell();
            Ok(RootDelta::Home {
                writes: vec![LoggedWrite::authored(tag_key(tag), Some(after))],
                effects: Vec::new(),
            })
        })
    }

    pub fn tag(&self, tag: EntityId) -> Result<Option<CommitId>, Error> {
        tagged(&*self.root()?, tag)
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
        self.moved(&pass, |_| {
            Ok(RootDelta::Home {
                writes: vec![LoggedWrite::authored(
                    memo_key(key, aspect),
                    fields.map(cell),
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
