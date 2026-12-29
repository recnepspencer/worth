//! Principal-bound merges and direct replays. A disclosed merge projection
//! may omit disputes. Actual publication always checks the full decision.

use super::{approval::Approval, branches::SessionBranches, MergeResolutions, MergeReview};
use crate::{diagnostics::TransactionKind, home::Core, Error};
use worth_authz::{Ability, BranchOperation, GrantTarget};
use worth_home::{ApprovalReadiness, Divergence, MergeOptions, Receipt, ReplayActor, ReplayAs};
use worth_id::{BranchId, BranchMergePair, CommitId, EntityId};
use worth_merge::ApprovalDigest;
use worth_query_decl::WorthProgram;
use worth_relational::{Reader, Resolutions};

impl<P: WorthProgram> SessionBranches<'_, P> {
    /// What merging `source` into the session's branch would do under
    /// `resolutions`, for a principal that may land it or approve it.
    pub fn preview_merge(
        &self,
        source: BranchId,
        resolutions: Option<&MergeResolutions<P>>,
    ) -> Result<MergeReview<P>, Error> {
        self.ref_transaction()?.preview_merge(source, resolutions)
    }
    /// Judge `lander` against the disclosed authors and approvals, including
    /// linked identities. Requires access to approver identities.
    pub fn readiness_for(
        &self,
        source: BranchId,
        resolutions: Option<&MergeResolutions<P>>,
        lander: EntityId,
    ) -> Result<ApprovalReadiness, Error> {
        Ok(self
            .ref_transaction()?
            .review_for(source, resolutions, lander)?
            .readiness)
    }
    /// Merge bases and exclusive commits. Both branches require Enter.
    pub fn divergence(&self, other: BranchId) -> Result<Divergence, Error> {
        divergence(
            self.core(),
            self.session.reader(),
            self.session.branch()?,
            other,
        )
    }
    /// Replace your draft with all choices so far. Pass the digest from
    /// previewing these choices, including when some conflicts remain.
    /// Continue with the returned review and its own resolutions.
    pub fn save_merge_review_choices(
        &self,
        source: BranchId,
        choices: &MergeResolutions<P>,
        expected: ApprovalDigest,
    ) -> Result<MergeReview<P>, Error> {
        let refs = self.ref_transaction()?;
        self.require_review(refs.target, source)?;
        let work = self.core().review_work();
        let (into, from) = refs.validate(source, choices, &work)?;
        let reader = self.session.reader();
        let reviewed = self.core().rel.save_merge_review_choices(
            BranchMergePair {
                target: refs.target,
                source,
            },
            reader,
            &choices.choices,
            &self.intent,
            ([into, from], expected),
            &work,
        )?;
        super::review::review(
            &self.session.core,
            reader,
            &choices.choices,
            Default::default(),
            reviewed,
        )
    }
    /// Resume only at the saved heads and under today's disclosure.
    pub fn resume_merge_review(&self, source: BranchId) -> Result<Option<MergeReview<P>>, Error> {
        saved_review(
            &self.session.core,
            self.session.reader(),
            self.session.branch()?,
            source,
            &self.intent,
        )
    }
    /// Forget your own choices even after access to the source has lapsed.
    pub fn discard_merge_review(&self, source: BranchId) -> Result<(), Error> {
        self.core().require_open()?;
        let target = self.session.branch()?;
        self.core()
            .rel
            .discard_merge_review(BranchMergePair { target, source }, self.session.principal())?;
        Ok(())
    }
    /// Merge as the session principal, checking any expected digest and
    /// approval against exactly this target, source and resolved plan.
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
    #[doc = include_str!("revert_commit.md")]
    pub fn revert_commit(&self, commit: CommitId) -> Result<Receipt, Error> {
        self.replay(TransactionKind::Revert, commit)
    }
    /// Reapplies a merge in this branch's history, including its redo tip.
    pub fn reapply_undone_merge(&self, commit: CommitId) -> Result<Receipt, Error> {
        self.replay(TransactionKind::Merge, commit)
    }
    /// The transaction checks source membership, row access and direct protection.
    fn replay(&self, kind: TransactionKind, commit: CommitId) -> Result<Receipt, Error> {
        let target = self.session.branch()?;
        self.require(target, Ability::Commit)?;
        let source = if kind == TransactionKind::CherryPick {
            self.source_of(target, commit, false)?
        } else {
            target
        };
        let (core, actor) = (self.core(), self.session.reader());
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
        let viewer = self.core().open_view(target, self.session.reader(), None)?;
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

pub(super) fn divergence(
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

pub(super) fn saved_review<P: WorthProgram>(
    core: &std::sync::Arc<Core>,
    reader: Reader,
    target: BranchId,
    source: BranchId,
    intent: &crate::BranchIntent,
) -> Result<Option<MergeReview<P>>, Error> {
    require_review(core, reader, target, source)?;
    let pair = BranchMergePair { target, source };
    let work = core.review_work();
    let Some((choices, landing, readiness)) =
        (core.rel).resume_merge_review(pair, reader, intent, &work)?
    else {
        return Ok(None);
    };
    super::review::review(
        core,
        reader,
        &choices,
        Default::default(),
        (landing, readiness),
    )
    .map(Some)
}
