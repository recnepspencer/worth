//! Sessions and their commits: a transaction counts as a session of the
//! home from the moment the lifecycle admits it until its commit is
//! decided, and the commit publishes through the fence of the operation
//! that admitted it.

use std::sync::atomic::Ordering;

use worth_authz::Audience;
use worth_id::{BranchId, EntityId};

use super::publish::{CommitOutcome, Receipt};
use super::{key_entities, Home};
use crate::commit::{admit_prepared, seal, CommitStage, DbRoot, Tx};
use crate::lifecycle::{admit, ActAsPrincipalOp, ActOp, GatePass, GatedOp, Role};
use crate::rows::{RowKey, SystemCluster, PRESENCE};
use crate::Error;

/// The branch row recording that the action keyed `key` was applied.
fn receipt_key(key: [u8; 32]) -> RowKey {
    let (entity, item) = key_entities(key);
    RowKey::system(SystemCluster::Receipts, entity, PRESENCE).with_item(item)
}

impl Home {
    /// Opens a transaction on `branch`'s current head for the operation
    /// `pass` admitted, counted as a session (by `principal`, when one is
    /// bound, whose writes the branch's ReBAC policy admits at commit).
    pub(crate) fn begin_tx<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        branch: BranchId,
        principal: Option<EntityId>,
    ) -> Result<Tx, Error> {
        let held = self.hold(pass, Role::Session)?;
        let actor = match principal {
            Some(principal) => Some(Audience::new(principal, branch, self.now()?)),
            None => None,
        };
        let mut tx = Tx::new(
            self.shared.schema.clone(),
            self.root()?,
            branch,
            actor,
            self.shared.begun.fetch_add(1, Ordering::Relaxed),
        )?;
        tx.held = Some(held);
        Ok(tx)
    }

    /// Starts an unauthenticated action on `branch`'s current head.
    pub fn begin(&self, branch: BranchId) -> Result<Tx, Error> {
        let pass = admit::<ActOp>(&self.shared.admission)?;
        self.begin_tx(&pass, branch, None)
    }

    /// Starts an action by `principal`; its writes are admitted by the
    /// branch's ReBAC policy at commit.
    pub fn begin_as(&self, branch: BranchId, principal: EntityId) -> Result<Tx, Error> {
        let pass = admit::<ActAsPrincipalOp>(&self.shared.admission)?;
        self.begin_tx(&pass, branch, Some(principal))
    }

    /// Seals `tx` off the writer lock, then admits it through the fence.
    /// It is admitted as the action its session was begun for: a
    /// principal's when one is bound, an unauthenticated one otherwise.
    pub fn commit(&self, tx: Tx) -> CommitOutcome {
        let admitted = match tx.actor {
            None => admit::<ActOp>(&self.shared.admission)
                .map(|pass| self.commit_checked(&pass, tx, |_| Ok(()))),
            Some(_) => admit::<ActAsPrincipalOp>(&self.shared.admission)
                .map(|pass| self.commit_checked(&pass, tx, |_| Ok(()))),
        };
        admitted.unwrap_or_else(CommitOutcome::ProvenNoEffect)
    }

    /// Commits `tx` for the operation `pass` admitted, publishing only if
    /// `check` holds of the root it would publish onto. The transaction's
    /// session stays counted until the publication is decided, so a close
    /// never seals between the two.
    pub(crate) fn commit_checked<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        mut tx: Tx,
        check: impl FnOnce(&DbRoot) -> Result<(), Error>,
    ) -> CommitOutcome {
        let _session = tx.held.take();
        if let Err(closed) = pass.recheck(&self.shared.admission) {
            return CommitOutcome::ProvenNoEffect(closed);
        }
        match seal(tx, self.shared.config.workers, self.shared.store.blobs()) {
            Ok(prepared) => {
                let (derived, affected) = (prepared.derived, prepared.affected);
                let mut stages = prepared.stages.clone();
                let admitted = |root: &DbRoot| {
                    check(root)?;
                    admit_prepared(root, prepared)
                };
                match self.publish(pass, admitted) {
                    CommitOutcome::Committed(mut receipt) => {
                        stages.push(CommitStage::CompareAndSwapRoot);
                        (receipt.derived, receipt.stages, receipt.affected) =
                            (derived, stages, affected);
                        CommitOutcome::Committed(receipt)
                    }
                    other
                    @ (CommitOutcome::ProvenNoEffect(_) | CommitOutcome::Indeterminate(_)) => other,
                }
            }
            Err(refused) => CommitOutcome::ProvenNoEffect(refused),
        }
    }

    /// Runs `action` in a fresh transaction on `branch` and commits it.
    pub fn act<R>(
        &self,
        branch: BranchId,
        action: impl FnOnce(&mut Tx) -> Result<R, Error>,
    ) -> Result<(R, Receipt), Error> {
        let pass = admit::<ActOp>(&self.shared.admission)?;
        let mut tx = self.begin_tx(&pass, branch, None)?;
        let answer = action(&mut tx)?;
        let receipt = self.commit_checked(&pass, tx, |_| Ok(())).into_result()?;
        Ok((answer, receipt))
    }

    /// Runs `action` at most once per `key` on `branch`: the idempotency
    /// receipt is a branch row written in the same commit, so a retry —
    /// or a concurrent duplicate — of an applied action changes nothing.
    pub fn act_once<R>(
        &self,
        branch: BranchId,
        key: [u8; 32],
        action: impl FnOnce(&mut Tx) -> Result<R, Error>,
    ) -> Result<Option<(R, Receipt)>, Error> {
        let pass = admit::<ActOp>(&self.shared.admission)?;
        let mut tx = self.begin_tx(&pass, branch, None)?;
        let receipt = receipt_key(key);
        if tx.rows.get(&receipt)?.is_some() {
            return Ok(None);
        }
        tx.rows.put(receipt, crate::rows::cell(Vec::new()))?;
        let answer = action(&mut tx)?;
        let receipt = self.commit_checked(&pass, tx, |_| Ok(())).into_result()?;
        Ok(Some((answer, receipt)))
    }
}
