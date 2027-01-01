//! Principal-bound merges and direct replays. A disclosed merge projection
//! may omit disputes. Actual publication always checks the full decision.

use super::{approval::Approval, branches::SessionBranches, ConflictReview, ReviewTarget};
use crate::{home::ApprovalReadiness, home::Core, Error};
use worth_authz::{Ability, BranchOperation, GrantTarget};
use worth_home::TransactionKind;
use worth_home::{Divergence, MergeOptions, Receipt, ReplayActor, ReplayAs};
use worth_id::{BranchId, BranchMergePair, CommitId, EntityId};
use worth_merge::ApprovalDigest;
use worth_query_decl::WorthProgram;
use worth_relational::{Reader, Resolutions};

impl<P: WorthProgram> SessionBranches<'_, P> {
    /// Review a branch merge, commit revert, or cherry-pick as this session's
    /// principal, returning a unified [`ConflictReview`].
    pub fn review(&self, target: ReviewTarget) -> Result<ConflictReview<P>, Error> {
        match target {
            ReviewTarget::Merge(source) => self.ref_transaction()?.review(source),
            ReviewTarget::Revert(commit) => {
                let branch = self.session.current_branch()?;
                super::review::revert_review(
                    &self.session.inner.core,
                    self.session.inner.standing(),
                    branch,
                    self.session.reader(),
                    commit,
                )
            }
            ReviewTarget::CherryPick(commit) => {
                let branch = self.session.current_branch()?;
                self.require(branch, Ability::Commit)?;
                let source = self.session.inner.source_of(branch, commit, true)?;
                super::review::cherry_pick_review(
                    &self.session.inner.core,
                    self.session.inner.standing(),
                    branch,
                    self.session.reader(),
                    source,
                    commit,
                )
            }
        }
    }
    /// Judge another lander against this review's choices and the disclosed authors.
    pub(crate) fn readiness_for_inner(
        &self,
        review: &ConflictReview<P>,
        lander: EntityId,
    ) -> Result<ApprovalReadiness, Error> {
        Ok(self
            .ref_transaction()?
            .evaluate(review, lander)?
            .readiness()?
            .clone())
    }
    /// Merge bases and exclusive commits. Both branches require Enter.
    pub fn divergence(&self, other: BranchId) -> Result<Divergence, Error> {
        divergence(
            self.core(),
            self.session.reader(),
            self.session.current_branch()?,
            other,
        )
    }
    /// Replace your draft on these exact heads and continue with the
    /// returned review. The saved handles include every answered round.
    #[inline]
    pub fn save_merge_review_choices(
        &self,
        review: &ConflictReview<P>,
    ) -> Result<ConflictReview<P>, Error> {
        self.save_merge_review_choices_inner(review)
    }

    /// Resume only at the saved heads and under today's disclosure.
    #[inline]
    pub fn resume_merge_review(
        &self,
        source: BranchId,
    ) -> Result<Option<ConflictReview<P>>, Error> {
        self.resume_merge_review_inner(source)
    }

    pub(crate) fn save_merge_review_choices_inner(
        &self,
        review: &ConflictReview<P>,
    ) -> Result<ConflictReview<P>, Error> {
        let refs = self.ref_transaction()?;
        let reader = self.session.reader();
        let plan = refs.evaluate(review, reader.principal())?;
        let (into, from) = plan.heads()?;
        let reviewed = self.core().rel.save_merge_review_choices(
            BranchMergePair {
                target: refs.target,
                source: plan.source()?,
            },
            reader,
            &plan.choices,
            &self.intent,
            ([into, from], plan.proposal()?.digest()),
            &self.core().review_work(),
        )?;
        let mut state = super::review::merge_review(
            &self.session.inner.core,
            reader,
            self.intent.clone(),
            &plan.choices,
            Default::default(),
            reviewed,
        )?;
        state.signing = Some(refs.signing());
        Ok(super::review::wrap_merge(state))
    }
    /// Resume only at the saved heads and under today's disclosure.
    pub(crate) fn resume_merge_review_inner(
        &self,
        source: BranchId,
    ) -> Result<Option<ConflictReview<P>>, Error> {
        let mut saved = saved_review(
            &self.session.inner.core,
            self.session.reader(),
            self.session.current_branch()?,
            source,
            &self.intent,
        )?;
        if let Some(ConflictReview {
            kind: super::review::ReviewKind::Merge(state),
        }) = &mut saved
        {
            state.signing = Some(self.ref_transaction()?.signing());
        }
        Ok(saved)
    }
    /// Forget your own choices even after access to the source has lapsed.
    pub(crate) fn discard_merge_review_inner(&self, source: BranchId) -> Result<(), Error> {
        self.core().require_open()?;
        let target = self.session.current_branch()?;
        self.core()
            .rel
            .discard_merge_review(BranchMergePair { target, source }, self.session.principal())?;
        Ok(())
    }
    /// Merge without manual choices as the session principal, checking any expected digest and
    /// approval against exactly this target, source and resolved plan.
    pub fn merge_branch(
        &self,
        source: BranchId,
        expected: Option<ApprovalDigest>,
        approval: Option<&Approval>,
    ) -> Result<Receipt, Error> {
        self.ref_transaction()?.merge(source, expected, approval)
    }

    pub(super) fn require_review(&self, target: BranchId, source: BranchId) -> Result<(), Error> {
        require_review(self.core(), self.session.reader(), target, source)
    }
    /// Replays `commit`'s changes onto the session's branch.
    #[inline]
    pub fn cherry_pick(&self, commit: CommitId) -> Result<Receipt, Error> {
        self.session
            .inner
            .replay(TransactionKind::CherryPick, commit)
    }
    #[doc = include_str!("revert_commit.md")]
    #[inline]
    pub fn revert_commit(&self, commit: CommitId) -> Result<Receipt, Error> {
        self.session.inner.replay(TransactionKind::Revert, commit)
    }
    /// Reapplies a merge in this branch's history, including its redo tip.
    #[inline]
    pub(crate) fn reapply_undone_merge_inner(&self, commit: CommitId) -> Result<Receipt, Error> {
        self.session.inner.replay(TransactionKind::Merge, commit)
    }
}

impl super::SessionCore {
    /// The transaction checks source membership, row access and direct protection.
    fn replay(&self, kind: TransactionKind, commit: CommitId) -> Result<Receipt, Error> {
        let target = self.current_branch()?;
        self.require_branch(target, Ability::Commit)?;
        let source = if kind == TransactionKind::CherryPick {
            self.source_of(target, commit, false)?
        } else {
            target
        };
        let (core, actor) = (&self.core, self.reader());
        let principal = actor.principal();
        let by = ReplayActor::Principal(ReplayAs { actor, source });

        let mut note =
            |tx: &mut worth_relational::Tx| crate::write::note(core, tx, principal, None);
        let replayed = if kind == TransactionKind::Revert {
            core.rel.revert_commit(target, commit, by, Some(&mut note))
        } else if kind == TransactionKind::Merge {
            core.rel
                .reapply_undone_merge(target, commit, by, Some(&mut note))
        } else {
            core.rel.cherry_pick(target, commit, by, Some(&mut note))
        };
        let receipt = replayed.map_err(|e| unknown_or(e, commit, (principal, source)))?;

        Ok(receipt)
    }
    /// Choose a readable source on one root. Replay authorizes it again.
    pub(super) fn source_of(
        &self,
        target: BranchId,
        commit: CommitId,
        review: bool,
    ) -> Result<BranchId, Error> {
        let viewer = self.core.open_view(target, self.reader(), None)?;
        if review && !viewer.view.has_unrestricted_read_disclosure(true)? {
            return Err(worth_relational::Error::UnknownCommit(commit).into());
        }
        let mut forbidden = None;
        for source in
            std::iter::once(target).chain(viewer.view.branches().filter(|id| *id != target))
        {
            let view = viewer.view.answer_on(source)?;
            if !view.allows_on_branch(Ability::Enter)? {
                continue;
            }
            match view.revision(commit) {
                Err(worth_relational::Error::UnknownCommit(_)) => continue,
                Err(error) => return Err(error.into()),
                Ok(_) => {}
            }
            if review && source != target && !view.has_unrestricted_read_disclosure(true)? {
                continue;
            }
            if source != target
                && let Err(error) = view
                    .branch_protection()?
                    .require(BranchOperation::MergeAsSource, source)
            {
                forbidden = Some(Error::from(error));
                continue;
            }
            return Ok(source);
        }
        Err(forbidden.unwrap_or(worth_relational::Error::UnknownCommit(commit).into()))
    }
}

/// An inaccessible history and an absent selection refuse alike.
fn unknown_or(
    refused: worth_relational::Error,
    commit: CommitId,
    (principal, source): (EntityId, BranchId),
) -> Error {
    use worth_relational::Error as Rel;
    if matches!(&refused, Rel::Authz(worth_authz::Error::MissingRight {
        principal: who, ability: Ability::Enter, target: GrantTarget::Branch(branch),
    }) if *who == principal && *branch == source)
    {
        return Rel::UnknownCommit(commit).into();
    }
    refused.into()
}

/// Lands `source` on `target` as `actor`; an approval counts only for
/// exactly this target, source and plan.
pub(super) fn land(
    refs: worth_home::RefTransaction<'_>,
    core: &Core,
    actor: Reader,
    BranchMergePair { target, source }: BranchMergePair,
    (intent, proof): (crate::BranchIntent, Option<&crate::FreshAuthProof>),
    Plan {
        resolutions,
        reviewed_heads,
        expected,
        approval,
    }: Plan<'_>,
) -> Result<Receipt, Error> {
    let approver = match approval {
        None => None,
        Some(approval)
            if matches!(approval.subject, worth_authz::ApprovalSubject::BranchSource {target:t,source:s,..} if t==target && s==source)
                && expected == Some(approval.digest) =>
        {
            Some(approval.approver)
        }
        Some(_) => return Err(worth_relational::Error::MergePlanChanged.into()),
    };
    let options = MergeOptions {
        settlement: None,
        intent,
        proof,
        resolutions,
        reviewed_heads,
        expected,
        actor: Some(actor.principal()),
        approver,
    };

    let receipt = refs.merge(
        source,
        &options,
        Some(&mut |tx| crate::write::note(core, tx, actor.principal(), None)),
    )?;

    Ok(receipt)
}

/// What a merge lands: its resolutions, the plan digest it expects and the approval it presents.
pub(super) struct Plan<'a> {
    pub resolutions: Resolutions,
    pub reviewed_heads: Option<(CommitId, CommitId)>,
    pub expected: Option<ApprovalDigest>,
    pub approval: Option<&'a Approval>,
}

pub(super) fn require_review(
    core: &Core,
    reader: Reader,
    target: BranchId,
    source: BranchId,
) -> Result<(), Error> {
    core.require_open()?;
    core.require(target, reader, Ability::Enter)?;
    if let Err(refused) = core.require(target, reader, Ability::Merge) {
        core.require(target, reader, Ability::Approve)
            .map_err(|_| refused)?;
    }
    core.require(source, reader, Ability::Enter)
}

pub(crate) fn divergence(
    core: &Core,
    reader: Reader,
    branch: BranchId,
    other: BranchId,
) -> Result<Divergence, Error> {
    let left = core.open_view(branch, reader, None)?;
    let right = core.open_view(other, reader, None)?;
    let fence = worth_home::ReleaseFence::Views(&[&left.view, &right.view]);
    core.release_after(fence, None, || {
        Ok(core.rel.divergence(BranchMergePair {
            target: branch,
            source: other,
        })?)
    })
}

pub(crate) fn saved_review<P: WorthProgram>(
    core: &std::sync::Arc<Core>,
    reader: Reader,
    target: BranchId,
    source: BranchId,
    intent: &crate::BranchIntent,
) -> Result<Option<ConflictReview<P>>, Error> {
    require_review(core, reader, target, source)?;
    let pair = BranchMergePair { target, source };
    let work = core.review_work();
    let Some((choices, landing, readiness)) =
        (core.rel).resume_merge_review(pair, reader, intent, &work)?
    else {
        return Ok(None);
    };
    super::review::merge_review(
        core,
        reader,
        intent.clone(),
        &choices,
        Default::default(),
        (landing, readiness),
    )
    .map(super::review::wrap_merge)
    .map(Some)
}
