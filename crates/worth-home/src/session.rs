//! Each transaction publishes through its admitting operation's fence.
use super::{
    publish::group::{FenceCheck, PreparedMove, Submission},
    publish::{CommitOutcome, Decision, Receipt},
    Error, Home,
};
use std::{sync::atomic::Ordering, sync::Arc};
use worth_id::{BranchId, BranchMergePair};
use worth_relational::{
    admit, ActAsPrincipalOp, ActOp, CommitOp, DbRoot, GatePass, GatedOp, MergeSeal, Prepared,
    Reader, Role, Tx,
};
impl Submission {
    fn check_movement(
        &self,
        movement: &PreparedMove,
        base: &DbRoot,
        root: &DbRoot,
    ) -> Result<(), Error> {
        let replay = match movement {
            PreparedMove::Signed(_, _, hold) => {
                let _held = hold;
                None
            }
            PreparedMove::Revert(node) => Some((node, true)),
            PreparedMove::CherryPick(_, node) => Some((node, false)),
        };
        if replay.is_some() {
            let protection = self.home.schema().enforced(root.protection(self.branch)?);
            protection.require(worth_authz::BranchOperation::DirectWrite, self.branch)?;
        }
        for branch in std::iter::once(self.branch).chain(movement.source()) {
            if root.reference(branch)? != base.reference(branch)?
                || root.protection(branch)? != base.protection(branch)?
            {
                return Err(Error::MergePlanChanged);
            }
        }
        if let Some((node, reverting)) = replay {
            super::replay::custody_admits(root, node, reverting)?;
        }
        Ok(())
    }

    pub(super) fn decide(
        &self,
        root: &DbRoot,
        limits: &mut worth_relational::Validity,
    ) -> Result<Decision, Error> {
        limits.stop = self.prepared.settlement_stop().cloned();
        limits.check_stop()?;
        limits.publication = Some((self.branch, self.actor));
        if let Some(expected) = self.expected
            && root.reference(self.branch)?.token(root.home) != expected
        {
            return Err(Error::HeadMoved {
                branch: self.branch,
                heads: None,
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
                    return Err(Error::HeadMoved {
                        branch: *branch,
                        heads: None,
                    });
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
                let source = movement.as_deref().and_then(PreparedMove::source);
                if let Some(movement) = movement.as_deref() {
                    self.check_movement(movement, base, root)?;
                }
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
                super::git::close_gesture(root, gesture, ops, writes)?;
            }
            let merge = match &self.check {
                FenceCheck::Merge { source, edits, .. } => Some((source, edits.as_ref())),
                FenceCheck::Preview {
                    movement: Some(m), ..
                } => match m.as_ref() {
                    PreparedMove::Signed(source, edits, _) => Some((source, Some(edits))),
                    PreparedMove::Revert(_) | PreparedMove::CherryPick(..) => None,
                },
                FenceCheck::Preview { movement: None, .. }
                | FenceCheck::Ordinary
                | FenceCheck::Replay { .. } => None,
            };
            if let Some((source, edits)) = merge {
                writes.extend(worth_relational::MergeReviewRow::deletions(
                    &root.home_rows,
                    BranchMergePair {
                        target: self.branch,
                        source: *source,
                    },
                )?);
                if let Some(edits) = edits {
                    edits.compose(
                        &self.home,
                        root,
                        (self.branch, Some(*source)),
                        limits,
                        delta,
                    )?;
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
        let birth_branch = crate::record_edit::Records::new(&root).birth_branch(branch)?;
        Tx::new(
            self.shared.schema.clone(),
            root,
            branch,
            actor,
            (
                pass,
                worth_relational::TxNonce::new(
                    self.shared.begun.fetch_add(1, Ordering::Relaxed),
                    birth_branch,
                    self.shared.birth_key.clone(),
                ),
            ),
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
                    self.shared.config.worker_pool().policy(),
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
        if let Some(families) = self.shared.families.get() {
            families.guard(tx)?;
        }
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
        // No later writer may depend on a private splice we could still
        // cancel. Keep cancellable submissions in their own WAL cut.
        if action.prepared.durable()
            && branches.len() == 1
            && action.prepared.settlement_stop().is_none()
        {
            return self.submit(pass, action);
        }
        let acquired = match action.prepared.adopted() {
            Some(gesture) => self.gesture_lanes(gesture, &branches),
            None => self.lanes(&branches),
        };
        let lanes = match acquired {
            Ok(lanes) => lanes,
            Err(refused) => return CommitOutcome::ProvenNoEffect(refused),
        };
        let mut wakes = Vec::new();
        let outcome = self.publish_submission(pass, &lanes, action, &mut wakes);
        self.release_lanes(lanes, wakes);
        outcome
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
