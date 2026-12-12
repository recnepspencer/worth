//! Sessions and their commits: a transaction counts as a session of the
//! home from the moment the lifecycle admits it until its commit is
//! decided, and the commit publishes through the fence of the operation
//! that admitted it.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use worth_authz::Audience;
use worth_id::{BranchId, EntityId};

use super::group::Submission;
use super::receipt::{CommitOutcome, Receipt};
use super::Home;
use crate::commit::{admit_prepared, seal, CommitStage, DbRoot, Tx};
use crate::constraints::class_grant;
use crate::git::DurabilityPolicy;
use crate::lifecycle::{admit, ActAsPrincipalOp, ActOp, CommitOp, GatePass, GatedOp, Role};
use crate::schema::RolloutPosture;
use crate::Error;

impl Home {
    /// Opens a transaction on `branch`'s current head for the operation
    /// `pass` admitted, counted as a session (by `principal`, when one is
    /// bound, whose writes the branch's ReBAC policy admits at commit).
    pub(crate) fn begin_tx<Op: CommitOp>(
        &self,
        pass: &GatePass<Op>,
        branch: BranchId,
        principal: Option<EntityId>,
    ) -> Result<Tx, Error> {
        // Register the transaction before its branch can be retired.
        let root = self.shared.published.read().map_err(|_| Error::Poisoned)?;
        self.begin_on(pass, root.clone(), branch, principal)
    }

    /// [`Home::begin_tx`] on `root`, a snapshot the caller already reads,
    /// so what it decided and what the transaction reads are one state.
    pub(super) fn begin_on<Op: CommitOp>(
        &self,
        pass: &GatePass<Op>,
        root: Arc<DbRoot>,
        branch: BranchId,
        principal: Option<EntityId>,
    ) -> Result<Tx, Error> {
        let held = self.hold(pass, Role::Session)?;
        let actor = match principal {
            Some(principal) => Some(Audience::new(principal, branch, self.now()?)),
            None => None,
        };
        Tx::new(
            self.shared.schema.clone(),
            root,
            branch,
            actor,
            (pass, self.shared.begun.fetch_add(1, Ordering::Relaxed)),
            (held, &self.shared.pins),
        )
    }

    /// Starts an action on `branch`'s current head: by `principal`, whose
    /// writes the branch's ReBAC policy admits at commit, or
    /// unauthenticated without one.
    pub fn begin(&self, branch: BranchId, principal: Option<EntityId>) -> Result<Tx, Error> {
        match principal {
            None => admit::<ActOp>(&self.shared.admission)
                .and_then(|pass| self.begin_tx(&pass, branch, None)),
            Some(principal) => admit::<ActAsPrincipalOp>(&self.shared.admission)
                .and_then(|pass| self.begin_tx(&pass, branch, Some(principal))),
        }
    }

    /// Seals `tx` under its branch's lane, then admits it through the fence.
    /// It is admitted as the action its session was begun for: a
    /// principal's when one is bound, an unauthenticated one otherwise.
    /// A transaction fenced by [`Tx::expect_head`] cannot rebase.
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
        tx: Tx,
        check: impl Fn(&DbRoot) -> Result<(), Error> + Send + 'static,
    ) -> CommitOutcome {
        self.commit_with(pass, tx, None, check)
    }

    /// A merge holds its source lane through publication and retires the
    /// pair's reviews in the same delta. Acquire all lanes in ascending
    /// order after sealing and hold them until the commit is shown.
    pub(super) fn commit_with<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        mut tx: Tx,
        merge_from: Option<BranchId>,
        check: impl Fn(&DbRoot) -> Result<(), Error> + Send + 'static,
    ) -> CommitOutcome {
        if let Err(closed) = pass.recheck(&self.shared.admission) {
            return CommitOutcome::ProvenNoEffect(closed);
        }
        // Two open instances can share a logical id but have independent
        // clocks and publication fences. Only the originating one may seal.
        if tx.base.home != self.store().home() || !tx.held.1.belongs_to(&self.shared.pins) {
            return CommitOutcome::ProvenNoEffect(Error::ForeignView);
        }
        if let Err(refused) = self.rollout_admits(&mut tx) {
            return CommitOutcome::ProvenNoEffect(refused);
        }
        // The actor, and the principal a program transition was authorized
        // for, are judged at the instant the commit seals, not when it
        // began: a grant or elevation that lapsed meanwhile admits nothing,
        // a gate bypass included.
        if (tx.actor.is_some() || tx.observer.is_some())
            && let Err(error) = self.now().and_then(|now| tx.refresh_authority(now))
        {
            return CommitOutcome::ProvenNoEffect(error);
        }
        if let Err(error) = tx.check_lease_standing() {
            return CommitOutcome::ProvenNoEffect(error);
        }
        let expected = tx.head_fenced().then(|| tx.reference.token(tx.base.home));
        let lease_deadline = tx.lease_deadline;
        match seal(
            tx,
            merge_from,
            self.shared.config.workers,
            self.shared.store.blobs(),
        ) {
            Ok(mut prepared) => {
                // Blind floors can first observe an authority deadline during sealing.
                let observations = std::mem::take(&mut prepared.observations);
                let tx_branch = prepared.branch;
                let mut branches = vec![tx_branch];
                branches.extend(prepared.adopts.map(|(gesture, _)| gesture));
                branches.extend(merge_from);
                let (derived, affected) = (prepared.derived, prepared.affected);
                let mut stages = prepared.stages.clone();
                let strict = prepared.seen.durability == DurabilityPolicy::PowerLossDurable;
                let lease = super::leases::single_subject(prepared.delta.as_ref());
                let observed = !observations.is_empty();
                let checks = super::publish::Requirements {
                    observations,
                    lease_deadline,
                };
                let produced = std::mem::take(&mut prepared.produced);
                let mut admitted = move |root: &DbRoot| {
                    let branch = prepared.branch;
                    if let Some(expected) = expected
                        && root.reference(branch)?.token(root.home) != expected
                    {
                        return Err(Error::HeadMoved { branch });
                    }
                    check(root)?;
                    admit_prepared(root, &prepared, observed)
                };
                let _pins =
                    match self.stage_outputs(pass, &branches, &mut admitted, &checks, produced) {
                        Ok(pins) => pins,
                        Err(refused) => return CommitOutcome::ProvenNoEffect(refused),
                    };
                let outcome = if strict && branches.len() == 1 {
                    self.submit(
                        pass,
                        Submission {
                            branch: tx_branch,
                            lease,
                            checks,
                            fence: pass.fence(),
                            decide: Box::new(admitted),
                        },
                    )
                } else {
                    let lanes = match self.lanes(&branches) {
                        Ok(lanes) => lanes,
                        Err(refused) => return CommitOutcome::ProvenNoEffect(refused),
                    };
                    self.publish(pass, lanes, checks, admitted)
                };
                match outcome {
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

    /// Refuses a write to a branch not reconciled to the program's rule
    /// set when the home rolls rules out strictly, or while a grant or
    /// deny of the home names a row disclosed with an owner, as the commit
    /// leaves the home: the one revoking the last of them is admitted. A
    /// reconciling commit — one that checked every rule — is what such a
    /// branch still admits.
    fn rollout_admits(&self, tx: &mut Tx) -> Result<(), Error> {
        let schema = &self.shared.schema;
        let pending = match self.shared.config.rollout {
            RolloutPosture::Strict if !tx.reconciles() => {
                !tx.reference.reconciled.covers(schema.invariant_digest())
                    || class_grant(schema, &mut tx.home)?.is_some()
            }
            RolloutPosture::Strict | RolloutPosture::Ratchet => false,
        };
        match pending {
            true => Err(Error::BranchNeedsReconciliation { branch: tx.branch }),
            false => Ok(()),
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
}
