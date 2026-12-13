//! Sessions and their commits: a transaction counts as a session of the
//! home from the moment the lifecycle admits it until its commit is
//! decided, and the commit publishes through the fence of the operation
//! that admitted it.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use super::publish::{Decision, Details};
use worth_authz::Audience;
use worth_id::{BranchId, CommitId, EntityId};

use super::group::Submission;
use super::receipt::{CommitOutcome, Receipt};
use super::Home;
use crate::commit::{admit_prepared, seal, CommitStage, DbRoot, MergeSeal, Tx};
use crate::constraints::class_grant;
use crate::git::DurabilityPolicy;
use crate::lifecycle::{admit, ActAsPrincipalOp, ActOp, CommitOp, GatePass, GatedOp, Role};
use crate::schema::RolloutPosture;
use crate::Error;

pub(super) enum FenceCheck {
    Ordinary,
    Merge {
        source: BranchId,
        head: CommitId,
    },
    Replay {
        source: Option<(BranchId, CommitId)>,
        node: Arc<crate::git::CommitNode>,
        reverting: bool,
    },
}

impl Submission {
    pub(super) fn details(&mut self) -> Details {
        let mut stages = std::mem::take(&mut self.prepared.stages);
        stages.push(CommitStage::CompareAndSwapRoot);
        Details {
            unchanged_head: None,
            derived: self.prepared.derived,
            stages,
            affected: self.prepared.affected,
        }
    }

    pub(super) fn decide(&self, root: &DbRoot) -> Result<Decision, Error> {
        if let Some(expected) = self.expected
            && root.reference(self.branch)?.token(root.home) != expected
        {
            return Err(Error::HeadMoved {
                branch: self.branch,
            });
        }
        match &self.check {
            FenceCheck::Ordinary => {}
            FenceCheck::Merge { source, head } => {
                if root.reference(*source)?.head != *head {
                    return Err(Error::MergePlanChanged);
                }
            }
            FenceCheck::Replay {
                source,
                node,
                reverting,
            } => {
                if let Some((branch, head)) = source
                    && root.reference(*branch)?.head != *head
                {
                    return Err(Error::HeadMoved { branch: *branch });
                }
                super::replay::custody_admits(root, node, *reverting)?;
            }
        }
        let observations = &self.prepared.observations;
        let at = if let Some(actor) = self.prepared.probe_audience() {
            let now = self.home.now()?;
            // A grant installed after opening may also cross a boundary
            // between this decision and the final publication clock sample.
            observations
                .probe_boundary
                .set(crate::view::next_boundary(root, actor.as_of(now))?);
            Some(now)
        } else {
            None
        };
        admit_prepared(root, &self.prepared, !observations.is_empty(), at)
    }
}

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
                .map(|pass| self.commit_checked(&pass, tx, FenceCheck::Ordinary)),
            Some(_) => admit::<ActAsPrincipalOp>(&self.shared.admission)
                .map(|pass| self.commit_checked(&pass, tx, FenceCheck::Ordinary)),
        };
        admitted.unwrap_or_else(CommitOutcome::ProvenNoEffect)
    }

    /// Commits `tx` for the operation `pass` admitted, publishing only if
    /// `check` holds of the root it would publish onto. The transaction's
    /// session stays counted until the publication is decided, so a close
    /// never seals between the two.
    pub(super) fn commit_checked<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        tx: Tx,
        check: FenceCheck,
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
        merge: Option<MergeSeal<'_>>,
        check: FenceCheck,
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
        let requires_time = tx.actor.is_some()
            || tx.observer.is_some()
            || Op::LIFECYCLE == crate::lifecycle::FireScheduleOp::LIFECYCLE;
        let lease_deadline = tx.lease_deadline;
        let base = tx.base.clone();
        let merge_from = merge.as_ref().map(|gate| gate.source);
        match seal(
            tx,
            merge,
            self.shared.config.workers,
            self.shared.store.blobs(),
        ) {
            Ok(prepared) => {
                let mut branches = vec![prepared.branch];
                branches.extend(prepared.adopts.map(|(gesture, _)| gesture));
                branches.extend(merge_from);
                let strict = prepared.seen.durability == DurabilityPolicy::PowerLossDurable;
                // admit_prepared reads no writer state for an unfenced,
                // observation-free read. Retain its actual published basis.
                let independent = prepared.delta.is_none()
                    && prepared.observations.is_empty()
                    && expected.is_none()
                    && matches!(check, FenceCheck::Ordinary);
                let action = Submission {
                    home: self.clone(),
                    branch: prepared.branch,
                    lease: super::leases::single_subject(prepared.delta.as_ref()),
                    requires_time,
                    lease_deadline,
                    fence: pass.fence(),
                    expected,
                    check,
                    prepared: Box::new(prepared),
                    published: independent.then_some(base),
                };
                if strict && branches.len() == 1 {
                    return self.submit(pass, action);
                }
                let lanes = match self.lanes(&branches) {
                    Ok(lanes) => lanes,
                    Err(refused) => return CommitOutcome::ProvenNoEffect(refused),
                };
                let mut wakes = Vec::new();
                let outcome = self.publish_submission(pass, &lanes, action, &mut wakes);
                self.release_lanes(lanes, wakes);
                outcome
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
        let receipt = self
            .commit_checked(&pass, tx, FenceCheck::Ordinary)
            .into_result()?;
        Ok((answer, receipt))
    }
}
