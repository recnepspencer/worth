//! Branch movements: forks, gestures, undo and redo (with their effects),
//! sharing, deletion, compare-and-set program transitions, tags and memo
//! writes. Each is one root delta decided under the writer lock.

use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId};
use worth_value::{InlineBytes, Value};

use super::publish::{CommitOutcome, Receipt};
use super::Home;
use crate::commit::{admit, seal, DbRoot, Move, RootDelta, Tx, MAIN};
use crate::effects::{cancel, effect_key, reinstate, EffectRecord, EffectState};
use crate::git::{CommitKind, CommitNode, DurabilityPolicy, ExpectedHeadToken, Sharing};
use crate::rows::{cell, LoggedWrite, RowKey, Scope, SystemCluster, PRESENCE};
use crate::Error;

fn tag_key(tag: EntityId) -> RowKey {
    RowKey::system(Scope::Home, SystemCluster::Tags, tag, PRESENCE)
}

fn memo_key(key: EntityId, aspect: SchemaAspectId) -> RowKey {
    RowKey::system(Scope::Home, SystemCluster::Memo, key, aspect)
}

fn tagged(root: &DbRoot, tag: EntityId) -> Result<Option<CommitId>, Error> {
    match root
        .home_rows
        .get(&tag_key(tag))?
        .map(|row| row.cell().to_vec())
        .as_deref()
    {
        Some([Value::Bytes(bytes)]) => Ok(Some(CommitId::from_bytes(
            bytes
                .as_bytes()
                .try_into()
                .map_err(|_| Error::Corrupt("tag row"))?,
        ))),
        _ => Ok(None),
    }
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
        writes.push(LoggedWrite {
            key: effect_key(*effect),
            after: Some(cancelled.cell()),
        });
    }
    writes.sort_by_key(|write| write.key);
    Ok(writes)
}

impl Home {
    fn moved(
        &self,
        delta: impl FnOnce(&DbRoot) -> Result<RootDelta, Error>,
    ) -> Result<Receipt, Error> {
        self.publish(|root| delta(root).map(|delta| Some((delta, None))))
            .into_result()
    }

    /// Forks a new branch at `from`'s head.
    pub fn fork(&self, from: BranchId, durability: DurabilityPolicy) -> Result<BranchId, Error> {
        let mut forked = None;
        self.moved(|root| {
            root.reference(from)?;
            let branch = BranchId::new(root.next_branch);
            forked = Some(branch);
            Ok(RootDelta::Fork {
                branch,
                from,
                durability,
                gesture_of: None,
            })
        })?;
        forked.ok_or(Error::Poisoned)
    }

    /// Opens a memory-only gesture branch over `branch`; one at a time.
    pub fn begin_gesture(&self, branch: BranchId) -> Result<BranchId, Error> {
        let mut gesture = None;
        self.moved(|root| {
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
            })
        })?;
        gesture.ok_or(Error::Poisoned)
    }

    /// Discards a gesture branch.
    pub fn cancel_gesture(&self, gesture: BranchId) -> Result<Receipt, Error> {
        self.moved(|root| {
            root.reference(gesture)?
                .gesture_of
                .ok_or(Error::NotAGesture(gesture))?;
            Ok(RootDelta::Delete { branch: gesture })
        })
    }

    pub fn delete_branch(&self, branch: BranchId) -> Result<Receipt, Error> {
        self.moved(|root| {
            if branch == MAIN {
                return Err(Error::MainBranch);
            }
            if let Some(open) = root.reference(branch)?.gesture {
                return Err(Error::GestureActive(open));
            }
            Ok(RootDelta::Delete { branch })
        })
    }

    pub fn set_sharing(&self, branch: BranchId, sharing: Sharing) -> Result<Receipt, Error> {
        self.moved(|root| {
            root.reference(branch)?;
            Ok(RootDelta::Move {
                branch,
                movement: Move::Share(sharing),
                home: Vec::new(),
                effects: Vec::new(),
            })
        })
    }

    /// Rewinds `branch` by its head's undo group. Pending effects of the
    /// undone commits are cancelled in the same delta; an undo is refused
    /// if any of them may already have been sent.
    pub fn undo(&self, branch: BranchId) -> Result<Receipt, Error> {
        self.moved(|root| {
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
        self.moved(|root| {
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
            let mut home = Vec::new();
            for effect in chain[..span]
                .iter()
                .flat_map(|commit| commit.effects.iter())
            {
                if let Some(row) = root.home_rows.get(&effect_key(*effect))? {
                    let record = EffectRecord::decode(row.cell())?;
                    if record.state == EffectState::Cancelled {
                        home.push(LoggedWrite {
                            key: effect_key(*effect),
                            after: Some(reinstate(record).cell()),
                        });
                    }
                }
            }
            home.sort_by_key(|write| write.key);
            Ok(RootDelta::Move {
                branch,
                movement: Move::Redo {
                    to: chain[span - 1].id,
                },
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
        let mut tx = tx;
        tx.kind = kind;
        let prepared = match seal(tx, self.shared.config.workers, self.shared.store.blobs()) {
            Ok(prepared) => prepared,
            Err(refused) => return CommitOutcome::ProvenNoEffect(refused),
        };
        self.publish(|root| {
            if root.reference(expected.branch)?.token(root.home) != expected {
                return Err(Error::HeadMoved {
                    branch: expected.branch,
                });
            }
            admit(root, prepared)
        })
    }

    /// Runs `transition` on `branch` and publishes it as one program
    /// transition commit, refused if the head moved meanwhile.
    pub fn with_program_transition<R>(
        &self,
        branch: BranchId,
        transition: impl FnOnce(&mut Tx) -> Result<R, Error>,
    ) -> Result<(R, Receipt), Error> {
        let mut tx = self.begin(branch)?;
        let expected = tx.reference.token(tx.base.home);
        let answer = transition(&mut tx)?;
        Ok((
            answer,
            self.commit_expected(tx, expected, CommitKind::ProgramTransition)
                .into_result()?,
        ))
    }

    /// Points `tag` at `commit` if it currently points at `expected`.
    pub fn tag_frontier_expected(
        &self,
        tag: EntityId,
        expected: Option<CommitId>,
        commit: CommitId,
    ) -> Result<Receipt, Error> {
        self.moved(|root| {
            root.commit(commit)?;
            if tagged(root, tag)? != expected {
                return Err(Error::TagMoved);
            }
            let after = cell(vec![Value::Bytes(InlineBytes::from_array(
                &commit.to_bytes(),
            ))]);
            Ok(RootDelta::Home {
                writes: vec![LoggedWrite {
                    key: tag_key(tag),
                    after: Some(after),
                }],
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
        self.moved(|_| {
            Ok(RootDelta::Home {
                writes: vec![LoggedWrite {
                    key: memo_key(key, aspect),
                    after: fields.map(cell),
                }],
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
