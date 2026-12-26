//! Each transaction publishes through its admitting operation's fence.
use super::{
    publish::group::{FenceCheck, Submission},
    publish::Decision,
    publish::{CommitOutcome, Receipt},
    Home,
};
use crate::{publish::group::PreparedMove, Error};
use std::{sync::atomic::Ordering, sync::Arc};
use worth_id::BranchId;
use worth_relational::{
    admit, ActAsPrincipalOp, ActOp, CommitOp, DbRoot, GatePass, GatedOp, MergeSeal, Prepared,
    Reader, Role, RolloutPosture, Tx,
};
impl Submission {
    pub(super) fn decide(
        &self,
        root: &DbRoot,
        limits: &mut worth_relational::Validity,
    ) -> Result<Decision, Error> {
        limits.publication = Some((self.branch, self.actor));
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
                movement,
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
                if let Some(PreparedMove::Signed(source, _, hold)) = movement.as_deref() {
                    let _held = hold;
                    for b in [self.branch, *source] {
                        if root.reference(b)? != base.reference(b)?
                            || root.protection(b)? != base.protection(b)?
                        {
                            return Err(Error::MergePlanChanged);
                        }
                    }
                }
                if let Some(PreparedMove::Revert(node)) = movement.as_deref() {
                    let protection = self.home.schema().enforced(root.protection(self.branch)?);
                    protection.require(worth_authz::BranchOperation::DirectWrite, self.branch)?;
                    if current != before
                        || root.protection(self.branch)? != base.protection(self.branch)?
                    {
                        return Err(Error::MergePlanChanged);
                    }
                    super::replay::custody_admits(root, node, true)?;
                }
                let source = match movement.as_deref() {
                    Some(PreparedMove::Signed(source, _, _)) => Some(*source),
                    Some(PreparedMove::Revert(_)) | None => None,
                };
                if current.sharing != before.sharing
                    || !root
                        .authority_unchanged(base, std::iter::once(self.branch).chain(source))?
                {
                    return Err(Error::Conflict(
                        worth_relational::ConflictReason::ReadSetChanged,
                    ));
                }
                if let Some(principal) = *actor {
                    let now = self.home.now()?;
                    let reader = principal.into();
                    let prior =
                        self.home
                            .posture_on_root(base, self.branch, reader, *preview_at)?;
                    // `root` has identical branch head, sharing, and authority
                    // clusters as `base`, so only clock-dependent grant windows
                    // can change posture between `preview_at` and `now`.
                    let live = self.home.posture_on_root(base, self.branch, reader, now)?;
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
            let merge = match &self.check {
                FenceCheck::Merge { source, edits, .. } => Some((source, edits.as_ref())),
                FenceCheck::Preview {
                    movement: Some(m), ..
                } => match m.as_ref() {
                    PreparedMove::Signed(source, edits, _) => Some((source, Some(edits))),
                    PreparedMove::Revert(_) => None,
                },
                FenceCheck::Preview { movement: None, .. }
                | FenceCheck::Ordinary
                | FenceCheck::Replay { .. } => None,
            };
            if let Some((source, edits)) = merge {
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
    /// Validate reads and probes at the live clock even for unchanged drafts.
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
    /// Open a counted session at the current branch head.
    pub(crate) fn begin_tx<Op: CommitOp>(
        &self,
        pass: &GatePass<Op>,
        branch: BranchId,
        reader: Option<Reader>,
    ) -> Result<Tx, Error> {
        // Register the transaction before its branch can be retired.
        let root = self.shared.published.read().map_err(|_| Error::Poisoned)?;
        self.begin_on(pass, root.clone(), branch, reader)
    }
    /// [`Home::begin_tx`] on `root`, a snapshot the caller already reads,
    /// so what it decided and what the transaction reads are one state.
    pub(super) fn begin_on<Op: CommitOp>(
        &self,
        pass: &GatePass<Op>,
        root: Arc<DbRoot>,
        branch: BranchId,
        reader: Option<Reader>,
    ) -> Result<Tx, Error> {
        let held = self.hold(pass, Role::Session)?;
        let actor = match reader {
            Some(reader) => Some(reader.on(branch, self.now()?)),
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
    /// Begin a principal-bound or system action on the current head. It reads
    /// for `reader`'s purpose; what it writes is admitted for no purpose.
    pub fn begin(&self, branch: BranchId, reader: Option<Reader>) -> Result<Tx, Error> {
        match reader {
            None => admit::<ActOp>(&self.shared.admission)
                .and_then(|pass| self.begin_tx(&pass, branch, None)),
            Some(reader) => admit::<ActAsPrincipalOp>(&self.shared.admission)
                .and_then(|pass| self.begin_tx(&pass, branch, Some(reader))),
        }
    }
    /// Seals `tx` under its branch's lane, then admits it through the fence. It is admitted as
    /// the action its session was begun for: a principal's when one is bound, an unauthenticated
    /// one otherwise. A transaction fenced by [`Tx::expect_head`] cannot rebase.
    pub fn commit(&self, tx: Tx) -> CommitOutcome {
        let admitted = match tx.actor() {
            None => admit::<ActOp>(&self.shared.admission)
                .map(|pass| self.commit_checked(&pass, tx, FenceCheck::Ordinary)),
            Some(_) => admit::<ActAsPrincipalOp>(&self.shared.admission)
                .map(|pass| self.commit_checked(&pass, tx, FenceCheck::Ordinary)),
        };
        admitted.unwrap_or_else(CommitOutcome::ProvenNoEffect)
    }
    /// Commits `tx` for the operation `pass` admitted, publishing only if `check` holds of the
    /// root it would publish onto. The transaction's session stays counted until the publication
    /// is decided, so a close never seals between the two.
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
        if let Err(error) = self.check_seal(&mut tx, None) {
            return CommitOutcome::ProvenNoEffect(error);
        }
        let kept = match (&check, &merge) {
            (FenceCheck::Ordinary, None) => tx.keep_authored(),
            _ => Ok(None),
        };
        match kept {
            Ok(kept) => {
                let outcome = self.seal_and_submit(pass, tx, (merge, check));
                self.settle_again(pass, kept, outcome)
            }
            Err(error) => CommitOutcome::ProvenNoEffect(error),
        }
    }
    /// Settles `tx` without a lane, since a producer may wait for another writer, and submits it.
    pub(super) fn seal_and_submit<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        tx: Tx,
        (merge, check): (Option<MergeSeal<'_>>, FenceCheck),
    ) -> CommitOutcome {
        let actor = tx.actor();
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
        match self.seal_draft(tx, merge) {
            Ok((prepared, blobs)) => {
                let mut branches = vec![prepared.branch()];
                branches.extend(prepared.adopted());
                branches.extend(merge_from);
                if let FenceCheck::Merge {
                    edits: Some(edits), ..
                } = &check
                {
                    branches = edits.lanes(branches);
                }
                let action = Submission {
                    actor,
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
                self.submit_lanes(pass, action, branches)
            }
            Err(refused) => CommitOutcome::ProvenNoEffect(refused),
        }
    }
    /// Stage long fields privately until the writer admits the frame.
    pub(super) fn seal_draft(
        &self,
        tx: Tx,
        merge: Option<MergeSeal<'_>>,
    ) -> Result<(Prepared, worth_store::BlobStore), Error> {
        let blobs = self.shared.store.blobs().overlay();
        let source = merge.as_ref().and_then(MergeSeal::gate_source);
        let prepared = self.gate_answer(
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
        )?;
        Ok((prepared, blobs))
    }
    pub(super) fn check_seal(
        &self,
        tx: &mut Tx,
        at: Option<worth_value::Timestamp>,
    ) -> Result<(), Error> {
        // A logical Home id alone cannot identify the issuing clock and writer.
        if tx.opening_root().home != self.store().home()
            || !tx.snapshot_pin().belongs_to(&self.shared.pins)
        {
            return Err(Error::ForeignView);
        }
        self.rollout_admits(tx)?;
        if tx.requires_clock() {
            tx.refresh_authority(at.map_or_else(|| self.now(), Ok)?)?;
        }
        tx.check_lease_standing()
    }
    pub(super) fn submit_lanes<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        action: Submission,
        branches: Vec<BranchId>,
    ) -> CommitOutcome {
        if action.prepared.durable() && branches.len() == 1 {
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
    /// Refuses a write to a branch not reconciled to the program's rule set when the home rolls
    /// rules out strictly, or while a grant or deny of the home names a row disclosed with an
    /// owner, as the commit leaves the home: the one revoking the last of them is admitted. A
    /// reconciling commit — one that checked every rule — is what such a branch still admits.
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
