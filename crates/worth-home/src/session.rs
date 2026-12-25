//! Sessions and their commits: a transaction counts as a session of the
//! home from the moment the lifecycle admits it until its commit is
//! decided, and the commit publishes through the fence of the operation
//! that admitted it.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use super::publish::{Decision, Details};
use worth_authz::Audience;
use worth_id::{BranchId, EntityId};

use super::publish::group::{FenceCheck, Submission};
use super::publish::{CommitOutcome, Receipt};
use super::Home;
use worth_relational::{CommitStage, DbRoot, MergeSeal, Prepared, Tx};

use crate::Error;
use worth_relational::RolloutPosture;
use worth_relational::{admit, ActAsPrincipalOp, ActOp, CommitOp, GatePass, GatedOp, Role};

impl Submission {
    pub(super) fn details(&mut self) -> Details {
        let (derived, mut stages, affected) = self.prepared.take_details();
        stages.push(CommitStage::CompareAndSwapRoot);
        Details {
            unchanged_head: None,
            derived,
            stages,
            affected,
            spends: self.prepared.take_spends(),
        }
    }

    pub(super) fn decide(
        &self,
        root: &DbRoot,
        limits: &mut worth_relational::Validity,
    ) -> Result<Decision, Error> {
        if let Some(expected) = self.expected
            && root.reference(self.branch)?.token(root.home) != expected
        {
            return Err(Error::HeadMoved {
                branch: self.branch,
            });
        }
        match &self.check {
            FenceCheck::Ordinary => {}
            FenceCheck::Merge { source, head, .. } => {
                let current = root.reference(*source)?.head;
                if head.is_some_and(|id| current != id) {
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
            FenceCheck::Preview {
                base,
                invariant_digest,
                actor,
                preview_at,
            } => {
                if self.home.shared.schema.invariant_digest() != *invariant_digest {
                    return Err(Error::Conflict(
                        worth_relational::ConflictReason::ReadSetChanged,
                    ));
                }
                let before = base.reference(self.branch)?;
                let current = root.reference(self.branch)?;
                if current.token(root.home) != before.token(base.home) {
                    return Err(Error::HeadMoved {
                        branch: self.branch,
                    });
                }
                if current.sharing != before.sharing || !root.authority_unchanged(base)? {
                    return Err(Error::Conflict(
                        worth_relational::ConflictReason::ReadSetChanged,
                    ));
                }
                if let Some(principal) = *actor {
                    let now = self.home.now()?;
                    let prior =
                        self.home
                            .posture_on_root(base, self.branch, principal, *preview_at)?;
                    // `root` has identical branch head, sharing, and authority
                    // clusters as `base`, so only clock-dependent grant windows
                    // can change posture between `preview_at` and `now`.
                    let live = self
                        .home
                        .posture_on_root(base, self.branch, principal, now)?;
                    if live != prior {
                        return Err(Error::Conflict(
                            worth_relational::ConflictReason::ReadSetChanged,
                        ));
                    }
                }
            }
        }
        let mut decision = self.home.validate_prepared(&self.prepared, root)?;
        if let Some((delta, _)) = &mut decision
            && let worth_relational::RootDelta::Transaction { ops, writes, .. } = delta
        {
            if let Some(gesture) = self.prepared.adopted() {
                ops.push(worth_relational::RefOp::CloseRef { branch: gesture });
                ops.push(worth_relational::RefOp::UpdateGestureLink {
                    branch: self.branch,
                    gesture: None,
                });
            }
            if let FenceCheck::Merge { source, edits, .. } = &self.check {
                writes.extend(worth_relational::MergeReviewRow::deletions(
                    &root.home_rows,
                    (self.branch, *source),
                )?);
                if let Some(edits) = edits {
                    edits.compose(&self.home, root, self.branch, limits, delta)?;
                }
            }
        }
        Ok(decision)
    }
}

impl Home {
    /// What `prepared` would publish on `root`, decided alike for a commit
    /// and for its in-memory preview, whether it writes or not: refused
    /// unless every home and branch row it read, every observation it
    /// relied on and every probe it made (judged at the clock now) still
    /// holds on `root`.
    pub(super) fn validate_prepared(
        &self,
        prepared: &Prepared,
        root: &DbRoot,
    ) -> Result<Decision, Error> {
        let at = prepared.probe_audience().map(|_| self.now()).transpose()?;
        prepared.admit_on_root(root, at)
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
        let admitted = match tx.actor() {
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
        if tx.opening_root().home != self.store().home()
            || !tx.snapshot_pin().belongs_to(&self.shared.pins)
        {
            return CommitOutcome::ProvenNoEffect(Error::ForeignView);
        }
        if let Err(refused) = self.rollout_admits(&mut tx) {
            return CommitOutcome::ProvenNoEffect(refused);
        }
        // The actor, and the principal a program transition was authorized
        // for, are judged at the instant the commit seals, not when it
        // began: a grant or elevation that lapsed meanwhile admits nothing,
        // a gate bypass included.
        if tx.requires_clock()
            && let Err(error) = self.now().and_then(|now| tx.refresh_authority(now))
        {
            return CommitOutcome::ProvenNoEffect(error);
        }
        if let Err(error) = tx.check_lease_standing() {
            return CommitOutcome::ProvenNoEffect(error);
        }
        let expected = tx
            .head_fenced()
            .then(|| tx.opening_ref().token(tx.opening_root().home));
        let requires_time =
            tx.requires_clock() || Op::LIFECYCLE == worth_relational::FireScheduleOp::LIFECYCLE;
        let lease_deadline = tx.lease_deadline();
        let merge_from = match &merge {
            Some(MergeSeal::Branch { source, .. }) => Some(*source),
            Some(MergeSeal::Direct { .. }) | None => None,
        };
        // Sealing writes nothing: long fields wait in memory until the
        // cut admits the commit (see `Batch::add`).
        let blobs = self.shared.store.blobs().overlay();
        let source = merge.as_ref().and_then(MergeSeal::gate_source);
        match self.gate_answer(
            tx.opening_root().clone(),
            tx.gate_audience(),
            source,
            |disclose| {
                Prepared::seal_tx(
                    tx,
                    merge,
                    disclose,
                    self.shared.config.workers,
                    &blobs,
                    &|| self.now(),
                )
            },
        ) {
            Ok(prepared) => {
                let mut branches = vec![prepared.branch()];
                branches.extend(prepared.adopted());
                branches.extend(merge_from);
                if let FenceCheck::Merge {
                    edits: Some(edits), ..
                } = &check
                {
                    branches = edits.lanes(branches);
                }
                let strict = prepared.durable();
                let action = Submission {
                    home: self.clone(),
                    branch: prepared.branch(),
                    lease: super::leases::single_subject(prepared.delta()),
                    requires_time,
                    lease_deadline,
                    fence: pass.fence(),
                    expected,
                    check,
                    prepared: Box::new(prepared),
                    blobs,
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
    pub(super) fn rollout_admits(&self, tx: &mut Tx) -> Result<(), Error> {
        let schema = &self.shared.schema;
        let pending = match self.shared.config.rollout {
            RolloutPosture::Strict if !tx.reconciles() => {
                !tx.opening_ref()
                    .reconciled
                    .covers(schema.invariant_digest())
                    || tx.has_class_grant(schema)?
            }
            RolloutPosture::Strict | RolloutPosture::Ratchet => false,
        };
        match pending {
            true => Err(Error::BranchNeedsReconciliation {
                branch: tx.branch(),
            }),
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
