//! Revert and cherry-pick review state inside [`ConflictReview`].

use std::marker::PhantomData;
use std::sync::{Arc, Mutex, Weak};

use worth_home::{CommitPreview, ReleaseFence, ReplayAs, RevertPlan};
use worth_id::{BranchId, CommitId};
use worth_query_decl::WorthProgram;
use worth_relational::{Error::MergePlanChanged, Reader, Side};

use super::super::conflict::{ConflictKey, Disputes, Entry};
use super::super::{Conflict, LandingOutcome, Resolution};
use super::{ConflictReview, ReviewKind};
use crate::home::{Core, Fenced, Standing};
use crate::read::{PinnedSnapshot, PreviewSnapshot};
use crate::Error;

pub(in crate::session) struct RevertState<P: WorthProgram> {
    core: Weak<Core>,
    standing: Weak<Mutex<Standing>>,
    branch: BranchId,
    reader: Reader,
    pub(super) plan: RevertPlan,
    pub(super) disputes: Disputes,
    resolved: Vec<(ConflictKey, Side)>,
    settled: Mutex<Option<CommitPreview>>,
    program: PhantomData<fn(P) -> P>,
}

pub(in crate::session) struct CherryPickState<P: WorthProgram> {
    core: Weak<Core>,
    standing: Weak<Mutex<Standing>>,
    branch: BranchId,
    reader: Reader,
    shown: Mutex<CommitPreview>,
    program: PhantomData<fn(P) -> P>,
}

fn check_branch(standing: &Weak<Mutex<Standing>>, branch: BranchId) -> Result<(), Error> {
    let held = standing.upgrade().ok_or(MergePlanChanged)?;
    if held.lock()?.branch() != branch {
        return Err(MergePlanChanged.into());
    }
    Ok(())
}

impl<P: WorthProgram> RevertState<P> {
    fn core(&self) -> Result<Arc<Core>, Error> {
        let core = self.core.upgrade().ok_or(MergePlanChanged)?;
        core.require_open()?;
        Ok(core)
    }

    pub(super) fn resolve(&mut self, conflict: &Conflict, choice: Resolution) -> Result<(), Error> {
        let Resolution::Side(side) = choice else {
            return Err(Error::unsupported(
                "revert",
                "revert reviews accept only Side resolutions",
            ));
        };
        let raw = match self.disputes.lookup(conflict)? {
            Entry::Row(raw) => *raw,
            Entry::Lifecycle(rows) => *rows.first().ok_or(MergePlanChanged)?,
            Entry::Policy(_) | Entry::Derived(_) => {
                return Err(Error::unsupported(
                    "revert",
                    "this conflict cannot be resolved on a revert review",
                ));
            }
        };
        let core = self.core()?;
        self.plan = self.plan.choose(&core.rel, &raw, side)?;
        let key = conflict.key().clone();
        if let Some((_, existing)) = self.resolved.iter_mut().find(|(k, _)| *k == key) {
            *existing = side;
        } else {
            self.resolved.push((key, side));
        }
        self.disputes = self
            .disputes
            .reissue(&core, self.plan.conflicts(), Vec::new());
        *self.settled.lock()? = None;
        Ok(())
    }

    pub(super) fn chosen(&self, conflict: &Conflict) -> Result<Option<Resolution>, Error> {
        self.disputes.check_token(conflict)?;
        let _core = self.core()?;
        check_branch(&self.standing, self.branch)?;
        let key = conflict.key();
        if let Some((_, side)) = self.resolved.iter().find(|(k, _)| k == key) {
            return Ok(Some(Resolution::Side(*side)));
        }
        let _ = self.disputes.lookup(conflict)?;
        Ok(None)
    }

    pub(super) fn with_candidate<R>(
        &self,
        f: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let core = self.core()?;
        let actor = self.reader.principal();
        let shown = self.plan.inspect(
            &core.rel,
            Some(&mut |tx| crate::write::note(&core, tx, actor, None)),
        )?;
        let answer = PinnedSnapshot::inspect_preview(&core, &shown, self.reader, f)?;
        *self.settled.lock()? = Some(shown);
        Ok(answer)
    }

    pub(super) fn inspect_sides<R>(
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
                let side = Fenced { view, posture };
                Ok::<_, Error>(PinnedSnapshot::side(&core, side, self.reader))
            });
            let snapshots = [current?, selected?, before?];
            let [a, b, c] = snapshots.each_ref().map(PreviewSnapshot::lend);
            let answer = read(&a, &b, &c);
            let mut views = Vec::new();
            for snap in &snapshots {
                views.extend(snap.pinned()?.answer_views()?);
            }
            let seen: Vec<_> = views.iter().map(Arc::as_ref).collect();
            let fence = ReleaseFence::Memo {
                observed: &[],
                cached: &seen,
            };
            core.release_after(fence, None, || answer)
        })
    }

    pub(super) fn commit(self) -> Result<LandingOutcome<P>, Error> {
        let core = self.core()?;
        check_branch(&self.standing, self.branch)?;
        let shown = match self.settled.into_inner().ok().flatten() {
            Some(shown) => shown,
            None => {
                let actor = self.reader.principal();
                self.plan.inspect(
                    &core.rel,
                    Some(&mut |tx| crate::write::note(&core, tx, actor, None)),
                )?
            }
        };
        let receipt = core.rel.land_revert(self.branch, self.reader, shown)?;
        Ok(LandingOutcome::Landed { receipt })
    }
}

impl<P: WorthProgram> CherryPickState<P> {
    pub(super) fn with_candidate<R>(
        &self,
        f: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let core = self.core.upgrade().ok_or(MergePlanChanged)?;
        core.require_open()?;
        let shown = self.shown.lock()?;
        let fence = ReleaseFence::Settled(&shown, &[], &[]);
        core.release_after(fence, None, || Ok::<_, Error>(()))?;
        PinnedSnapshot::inspect_preview(&core, &shown, self.reader, f)
    }

    pub(super) fn commit(self) -> Result<LandingOutcome<P>, Error> {
        let core = self.core.upgrade().ok_or(MergePlanChanged)?;
        core.require_open()?;
        check_branch(&self.standing, self.branch)?;
        let shown = self.shown.into_inner()?;
        let receipt = core.rel.land_cherry_pick(self.branch, self.reader, shown)?;
        Ok(LandingOutcome::Landed { receipt })
    }
}

pub(in crate::session) fn revert_review<P: WorthProgram>(
    core: &Arc<Core>,
    standing: Weak<Mutex<Standing>>,
    branch: BranchId,
    reader: Reader,
    selected: CommitId,
) -> Result<ConflictReview<P>, Error> {
    core.require_open()?;
    let plan = core.rel.review_revert(branch, selected, reader)?;
    let disputes = Disputes::issue(core, plan.conflicts(), Vec::new());
    Ok(ConflictReview {
        kind: ReviewKind::Revert(Box::new(RevertState {
            core: Arc::downgrade(core),
            standing,
            branch,
            reader,
            plan,
            disputes,
            resolved: Vec::new(),
            settled: Mutex::new(None),
            program: PhantomData,
        })),
    })
}

pub(in crate::session) fn cherry_pick_review<P: WorthProgram>(
    core: &Arc<Core>,
    standing: Weak<Mutex<Standing>>,
    branch: BranchId,
    reader: Reader,
    source: BranchId,
    selected: CommitId,
) -> Result<ConflictReview<P>, Error> {
    let actor = reader;
    let shown = core.rel.review_cherry_pick(
        branch,
        selected,
        ReplayAs { actor, source },
        Some(&mut |tx| crate::write::note(core, tx, actor.principal(), None)),
    )?;
    Ok(ConflictReview {
        kind: ReviewKind::CherryPick(Box::new(CherryPickState {
            core: Arc::downgrade(core),
            standing,
            branch,
            reader,
            shown: Mutex::new(shown),
            program: PhantomData,
        })),
    })
}
