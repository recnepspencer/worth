//! Merging into the session's branch: a disclosed preview, an approval
//! minted only by the approving principal's own session, and the merge
//! itself; plus cherry-pick and revert. Landing a merge needs `Merge` on
//! the target branch itself and `Read` on the source; approving needs
//! `Approve` on the target. Previewing needs either, so an approver sees
//! the plan it approves. A preview is a function of
//! what the principal may see alone (S8): it names only the conflicts on
//! rows it may see on either side, and says nothing of the others, not
//! even how many there are. A merge meeting one of those refuses when it
//! is attempted, failing closed.

use worth_authz::{Ability, BranchOperation, GrantTarget};
use worth_home::{ApprovalReadiness, Divergence, MergeOptions, Receipt, ReplayActor, ReplayAs};
use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::ApprovalDigest;
use worth_relational::{Reader, Resolutions};

use super::approval::Approval;
use super::branches::SessionBranches;
use super::{MergeResolutions, MergeReview};
use crate::diagnostics::TransactionKind;
use crate::home::Core;
use crate::lifecycle::FrontDoorOp;
use crate::Error;
use worth_query_decl::WorthProgram;

impl<P: WorthProgram> SessionBranches<'_, P> {
    /// What merging `source` into the session's branch would do under
    /// `resolutions`, for a principal that may land it or approve it.
    pub fn preview_merge(
        &self,
        source: BranchId,
        resolutions: Option<&MergeResolutions<P>>,
    ) -> Result<MergeReview<P>, Error> {
        let reader = self.session.reader();
        self.review_for(source, resolutions, reader.principal())
    }

    /// How ready merging `source` into the session's branch under
    /// `resolutions` is for `lander` to land, as the session's principal
    /// may know it: [`MergeReview::readiness`] with `lander` as the merging
    /// actor, whose own approval never counts. It tells nothing of
    /// `lander`'s rights, and is refused unless the principal's accounts
    /// on the branch disclose who approves, so asking it of one lander or
    /// another tells nothing an account withholds.
    /// The `independent_publisher` verdict compares this lander with
    /// the disclosed source authors, including linked identities.
    pub fn readiness_for(
        &self,
        source: BranchId,
        resolutions: Option<&MergeResolutions<P>>,
        lander: EntityId,
    ) -> Result<ApprovalReadiness, Error> {
        Ok(self.review_for(source, resolutions, lander)?.readiness)
    }

    /// How the session's branch and `other` diverged: their merge bases
    /// and the commits each holds that the other does not. Needs `Enter`
    /// on both; a branch the principal may not enter refuses as an absent
    /// one does.
    pub fn divergence(&self, other: BranchId) -> Result<Divergence, Error> {
        divergence(
            self.core(),
            self.session.reader(),
            self.session.branch()?,
            other,
        )
    }

    /// The disclosed review of merging `source` into the session's branch,
    /// ready for `lander`: refused unless the principal may enter both and
    /// land or approve on the target.
    fn review_for(
        &self,
        source: BranchId,
        resolutions: Option<&MergeResolutions<P>>,
        lander: EntityId,
    ) -> Result<MergeReview<P>, Error> {
        self.ref_transaction()?
            .review_for(source, resolutions, lander)
    }

    fn review_target(&self, source: BranchId) -> Result<BranchId, Error> {
        let target = self.session.branch()?;
        self.require_review(target, source)?;
        Ok(target)
    }

    /// Replace your draft with all choices so far. Pass the digest from
    /// previewing these choices, including when some conflicts remain.
    pub fn save_merge_review_choices(
        &self,
        source: BranchId,
        choices: &MergeResolutions<P>,
        expected: ApprovalDigest,
    ) -> Result<(), Error> {
        let target = self.review_target(source)?;
        let review = self.preview_merge(source, Some(choices))?;
        if review.digest() != expected {
            return Err(worth_relational::Error::MergePlanChanged.into());
        }
        self.core().rel.save_merge_review_choices(
            (target, source),
            self.session.reader(),
            &choices.choices,
            expected,
        )?;
        Ok(())
    }

    /// Resume only at the saved heads and under today's disclosure.
    pub fn resume_merge_review(
        &self,
        source: BranchId,
    ) -> Result<Option<(MergeResolutions<P>, ApprovalDigest)>, Error> {
        Ok(saved_review::<P>(
            &self.session.core,
            self.session.reader(),
            self.session.branch()?,
            source,
            &self.intent,
        )?
        .map(|review| (review.resolutions(), review.digest())))
    }

    /// Forget your own choices even after access to the source has lapsed.
    pub fn discard_merge_review(&self, source: BranchId) -> Result<(), Error> {
        self.core().admit(FrontDoorOp::Branches)?;
        let target = self.session.branch()?;
        self.core()
            .rel
            .discard_merge_review((target, source), self.session.principal())?;
        Ok(())
    }

    /// Merges `source` into the session's branch three-way, every conflict
    /// settled by `resolutions`, refused unless the plan still has digest
    /// `expected` when one is given. The session principal is the actor;
    /// an approval counts only for exactly this target, source and plan.
    pub fn merge_branch(
        &self,
        source: BranchId,
        resolutions: Option<&MergeResolutions<P>>,
        expected: Option<ApprovalDigest>,
        approval: Option<&Approval>,
    ) -> Result<Receipt, Error> {
        self.ref_transaction()?
            .merge(source, resolutions, expected, approval)
    }
}

impl<P> SessionBranches<'_, P> {
    pub(super) fn require_review(&self, target: BranchId, source: BranchId) -> Result<(), Error> {
        require_review(self.core(), self.session.reader(), target, source)
    }

    /// Replays `commit`'s changes onto the session's branch.
    pub fn cherry_pick(&self, commit: CommitId) -> Result<Receipt, Error> {
        self.replay(TransactionKind::CherryPick, commit)
    }

    /// Commits the inverse of `commit` on the session's branch.
    pub fn revert_commit(&self, commit: CommitId) -> Result<Receipt, Error> {
        self.replay(TransactionKind::Revert, commit)
    }

    /// Reapplies a merge in this branch's history, including its redo tip.
    pub fn reapply_undone_merge(&self, commit: CommitId) -> Result<Receipt, Error> {
        self.replay(TransactionKind::Merge, commit)
    }

    /// Replays `commit` onto the session's branch bound to the principal,
    /// from the session's branch itself for a revert and from the branch
    /// [`Self::source_of`] finds for a pick. The replay's own transaction
    /// decides read on that source, the commit's place in its history, the
    /// branch's direct-write protection and the write of every row it
    /// lands, all at the commit fence.
    fn replay(&self, kind: TransactionKind, commit: CommitId) -> Result<Receipt, Error> {
        let target = self.session.branch()?;
        self.require(target, Ability::Commit)?;
        let source = if kind == TransactionKind::CherryPick {
            self.source_of(target, commit)?
        } else {
            target
        };
        let (core, actor) = (self.core(), self.session.reader());
        let principal = actor.principal();
        let by = ReplayActor::Principal(ReplayAs {
            actor: principal,
            source,
        });
        let actor = (kind, principal);
        let mut refusal = None;
        let mut note = |tx: &mut worth_relational::Tx| {
            tx.set_gate_purpose(self.session.purpose());
            crate::write::settle_movement(core, tx, principal, None, &mut refusal)
        };
        let replayed = if kind == TransactionKind::Revert {
            core.rel.revert_commit(target, commit, by, Some(&mut note))
        } else if kind == TransactionKind::Merge {
            core.rel
                .reapply_undone_merge(target, commit, by, Some(&mut note))
        } else {
            core.rel.cherry_pick(target, commit, by, Some(&mut note))
        };
        let receipt = replayed.map_err(|refused| match refusal.take() {
            Some(refusal) => refusal,
            None => unknown_or(refused, commit, (principal, source)),
        })?;
        core.announce(actor, target, &receipt);
        Ok(receipt)
    }

    /// `branch`, when its history holds `commit` and the principal may
    /// read it; otherwise `UnknownCommit`, whether the commit is
    /// absent, elsewhere or unreadable.
    fn holder(&self, branch: BranchId, commit: CommitId) -> Result<BranchId, Error> {
        let opened = (self.core()).try_open_view(branch, self.session.reader(), Some(commit))?;
        match opened {
            Some(_) => Ok(branch),
            None => Err(worth_relational::Error::UnknownCommit(commit).into()),
        }
    }

    /// The branch a cherry-pick of `commit` onto `target` takes it from:
    /// `target` itself when its history holds it, else a branch the
    /// principal may read that holds it and may be merged from. Read here
    /// only chooses the branch to name; the pick's own transaction decides
    /// it again.
    fn source_of(&self, target: BranchId, commit: CommitId) -> Result<BranchId, Error> {
        if let Ok(own) = self.holder(target, commit) {
            return Ok(own);
        }
        let mut forbidden = None;
        for branch in self.core().rel.branches()? {
            let Ok(source) = self.holder(branch.id(), commit) else {
                continue;
            };
            match self.core().permits(source, BranchOperation::MergeAsSource) {
                Ok(()) => return Ok(source),
                Err(refused) => forbidden = Some(refused),
            }
        }
        Err(forbidden.unwrap_or(worth_relational::Error::UnknownCommit(commit).into()))
    }
}

/// A replay's refusal as the caller learns it: a commit outside the
/// source's history and a source the principal may not read are both
/// `UnknownCommit`, so an unreadable commit and an absent one
/// refuse alike.
fn unknown_or(
    refused: worth_relational::Error,
    commit: CommitId,
    (principal, source): (EntityId, BranchId),
) -> Error {
    use worth_relational::Error as Rel;
    let unreadable = |refused: &Rel| {
        matches!(refused, Rel::Authz(worth_authz::Error::MissingRight {
            principal: who,
            ability: Ability::Enter,
            target: GrantTarget::Branch(branch),
        }) if *who == principal && *branch == source)
    };
    match matches!(refused, Rel::UnknownCommit(_)) || unreadable(&refused) {
        true => Rel::UnknownCommit(commit).into(),
        false => refused.into(),
    }
}

/// Lands `source` on `target` as `actor`; an approval counts only for
/// exactly this target, source and plan.
pub(super) fn land(
    refs: worth_home::RefTransaction<'_>,
    core: &Core,
    actor: Reader,
    (target, source): (BranchId, BranchId),
    (intent, proof): (crate::BranchIntent, Option<&crate::FreshAuthProof>),
    (resolutions, reviewed_heads, expected, approval): Plan<'_>,
) -> Result<Receipt, Error> {
    let approver = match approval {
        None => None,
        Some(approval)
            if matches!(approval.subject, crate::ApprovalSubject::BranchSource {target:t,source:s,..} if t==target && s==source)
                && expected == Some(approval.digest) =>
        {
            Some(approval.approver)
        }
        Some(_) => return Err(worth_relational::Error::MergePlanChanged.into()),
    };
    let options = MergeOptions {
        intent,
        proof,
        resolutions,
        reviewed_heads,
        expected,
        actor: Some(actor.principal()),
        approver,
    };
    let mut refusal = None;
    let receipt = refs
        .merge(
            source,
            &options,
            Some(&mut |tx| {
                crate::write::settle_movement(core, tx, actor.principal(), None, &mut refusal)
            }),
        )
        .map_err(|refused| refusal.take().unwrap_or(refused.into()))?;
    let actor = (TransactionKind::Merge, actor.principal());
    core.announce(actor, target, &receipt);
    Ok(receipt)
}

/// What a merge lands: its resolutions, the plan digest it expects and
/// the approval it presents.
type Plan<'a> = (
    Resolutions,
    Option<(CommitId, CommitId)>,
    Option<ApprovalDigest>,
    Option<&'a Approval>,
);

pub(super) fn require_review(
    core: &Core,
    reader: Reader,
    target: BranchId,
    source: BranchId,
) -> Result<(), Error> {
    core.admit(FrontDoorOp::PreviewMerge)?;
    core.require(target, reader, Ability::Enter)?;
    let actor = crate::write::writer(reader);
    if let Err(refused) = core.require(target, actor, Ability::Merge) {
        core.require(target, actor, Ability::Approve)
            .map_err(|_| refused)?;
    }
    core.require(source, reader, Ability::Enter)
}

pub(super) fn divergence(
    core: &Core,
    reader: Reader,
    branch: BranchId,
    other: BranchId,
) -> Result<Divergence, Error> {
    let left = core.open_view(branch, reader, None)?;
    let right = core.open_view(other, reader, None)?;
    let fence = worth_home::ReleaseFence::Views(&[&left.view, &right.view]);
    core.release_after(fence, None, || Ok(core.rel.divergence((branch, other))?))
}

pub(super) fn saved_review<P: WorthProgram>(
    core: &std::sync::Arc<Core>,
    reader: Reader,
    target: BranchId,
    source: BranchId,
    intent: &crate::BranchIntent,
) -> Result<Option<MergeReview<P>>, Error> {
    require_review(core, reader, target, source)?;
    let Some((choices, digest)) = core.rel.resume_merge_review((target, source), reader)? else {
        return Ok(None);
    };
    let reviewed = core.rel.ref_transaction(target, reader).review_merge(
        source,
        &choices,
        reader.principal(),
        intent,
    )?;
    if reviewed.0.preview.proposal.digest() != digest {
        return Err(worth_relational::Error::MergePlanChanged.into());
    }
    let review = super::review::review(core, reader, &choices, reviewed)?;
    Ok(Some(review))
}
