//! A selected revert carries no branch-source or approval authority.
use super::resolutions::Disputes;
use super::{FieldConflict, LifecycleConflict, MergeConflict, SessionBranches};
use crate::home::{Core, Fenced};
use crate::lifecycle::FrontDoorOp;
use crate::read::{PinnedSnapshot, PreviewSnapshot};
use crate::{ApprovalDigest, CommitId, Error, Receipt, TransactionKind};
use std::marker::PhantomData;
use std::sync::{Arc, Weak};
use worth_home::{CommitPreview, RevertPlan};
use worth_query_decl::WorthProgram;
use worth_relational::{Error::MergePlanChanged, MergeConflict as RawConflict, Reader, Side};

/// Choose today's value or the first parent's. The selected commit is the base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevertSide {
    KeepCurrent,
    RestoreBefore,
}

/// An immutable step in a revert review. Keep earlier steps to change a choice.
#[must_use]
pub struct RevertReview<P: WorthProgram> {
    core: Weak<Core>,
    reader: Reader,
    plan: RevertPlan,
    disputes: Disputes,
    program: PhantomData<fn(P) -> P>,
}

/// One inspected settlement, consumed by landing or released by dropping it.
#[must_use]
pub struct InspectedRevert<P: WorthProgram> {
    core: Weak<Core>,
    digest: ApprovalDigest,
    shown: CommitPreview,
    program: PhantomData<fn(P) -> P>,
}

impl<P: WorthProgram> SessionBranches<'_, P> {
    /// Review a history selection with complete read coverage, even on a
    /// direct-write-closed branch. No writes, forks or votes are made.
    pub fn review_revert(&self, selected: CommitId) -> Result<RevertReview<P>, Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::Branches)?;
        let reader = self.session.reader();
        let plan = core
            .rel
            .review_revert(self.session.branch()?, selected, reader)?;
        Ok(RevertReview::issued(core, reader, plan))
    }

    /// Publish exactly the inspected settlement. A stale basis requires a new review.
    pub fn land_revert(&self, shown: InspectedRevert<P>) -> Result<Receipt, Error> {
        let core = &self.session.core;
        core.admit(FrontDoorOp::Branches)?;
        if !shown.core.ptr_eq(&Arc::downgrade(core)) {
            return Err(MergePlanChanged.into());
        }
        let branch = self.session.branch()?;
        let reader = self.session.reader();
        let receipt = core.rel.land_revert(branch, reader, shown.shown)?;
        if receipt.changed() {
            let actor = (TransactionKind::Revert, reader.principal());
            core.announce(actor, branch, &receipt);
        }
        Ok(receipt)
    }
}

impl<P: WorthProgram> InspectedRevert<P> {
    pub fn digest(&self) -> ApprovalDigest {
        self.digest
    }
}

impl<P: WorthProgram> RevertReview<P> {
    fn issued(core: &Arc<Core>, reader: Reader, plan: RevertPlan) -> Self {
        Self {
            core: Arc::downgrade(core),
            reader,
            disputes: Disputes::issue(core, plan.conflicts()),
            plan,
            program: PhantomData,
        }
    }
    fn core(&self) -> Result<Arc<Core>, Error> {
        let core = self.core.upgrade().ok_or(MergePlanChanged)?;
        core.admit(FrontDoorOp::Branches)?;
        Ok(core)
    }
    pub fn selected(&self) -> CommitId {
        self.plan.selected()
    }
    pub fn current(&self) -> CommitId {
        self.plan.current()
    }
    pub fn before(&self) -> CommitId {
        self.plan.before()
    }
    pub fn digest(&self) -> ApprovalDigest {
        self.plan.digest()
    }
    pub fn conflicts(&self) -> &[MergeConflict] {
        &self.disputes.conflicts
    }
    pub fn field_conflicts(&self) -> &[FieldConflict] {
        &self.disputes.fields
    }
    pub fn lifecycle_conflicts(&self) -> &[LifecycleConflict] {
        &self.disputes.lifecycle
    }
    pub fn edge_conflicts(&self) -> impl Iterator<Item = &MergeConflict> {
        self.conflicts().iter().filter(|c| self.disputes.is_edge(c))
    }
    pub fn choose(&self, field: &FieldConflict, side: RevertSide) -> Result<Self, Error> {
        self.resolve(&self.disputes.field(field)?.raw, side)
    }
    pub fn choose_edge(&self, edge: &MergeConflict, side: RevertSide) -> Result<Self, Error> {
        self.disputes.edge(edge)?;
        self.resolve(&edge.raw, side)
    }
    pub fn choose_lifecycle(
        &self,
        entity: &LifecycleConflict,
        side: RevertSide,
    ) -> Result<Self, Error> {
        let rows = self.disputes.bundle(entity)?;
        self.resolve(rows.first().ok_or(MergePlanChanged)?, side)
    }
    fn resolve(&self, conflict: &RawConflict, side: RevertSide) -> Result<Self, Error> {
        let core = self.core()?;
        let side = match side {
            RevertSide::KeepCurrent => Side::Target,
            RevertSide::RestoreBefore => Side::Source,
        };
        let plan = self.plan.choose(&core.rel, conflict, side)?;
        Ok(Self::issued(&core, self.reader, plan))
    }

    /// Borrow current, selected and before (first parent), in that order.
    pub fn inspect_sides<R>(
        &self,
        read: impl FnOnce(
            &PreviewSnapshot<'_, P>,
            &PreviewSnapshot<'_, P>,
            &PreviewSnapshot<'_, P>,
        ) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let core = self.core()?;
        self.plan.with_sides(&core.rel, |views| {
            let [current, selected, before] = views.map(|view| {
                let posture = view.posture()?.into();
                Ok::<_, Error>(PinnedSnapshot::previewed(
                    (&core, core.rel.blobs().clone()),
                    Fenced { view, posture },
                    self.reader,
                ))
            });
            let snapshots = [current?, selected?, before?];
            let [a, b, c] = snapshots.each_ref().map(PreviewSnapshot::lend);
            let answer = read(&a, &b, &c);
            let mut views = Vec::new();
            for snap in &snapshots {
                views.extend(snap.pinned()?.answer_views()?);
            }
            let seen: Vec<_> = views.iter().map(Arc::as_ref).collect();
            let fence = worth_home::ReleaseFence::Memo {
                observed: &[],
                cached: &seen,
            };
            core.release_after(fence, None, || answer)
        })
    }

    /// Settle once and lend the unpublished result. An error discards the draft.
    pub fn inspect<R>(
        &self,
        read: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<(InspectedRevert<P>, R), Error> {
        let core = self.core()?;
        let actor = self.reader.principal();
        let shown = self.plan.inspect(
            &core.rel,
            Some(&mut |tx| crate::write::note(&core, tx, actor, None)),
        )?;
        let view = core.preview_view(&shown, self.reader)?;
        let snap = PinnedSnapshot::previewed((&core, shown.blobs().clone()), view, self.reader);
        let answer = read(&PreviewSnapshot::lend(&snap));
        let answer = snap.release_preview(&shown, None, answer)?;
        Ok((
            InspectedRevert {
                core: self.core.clone(),
                digest: self.digest(),
                shown,
                program: PhantomData,
            },
            answer,
        ))
    }
}
