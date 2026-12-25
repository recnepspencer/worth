//! Principal-bound merges and direct replays. A disclosed merge projection
//! may omit disputes. Actual publication always checks the full decision.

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
            &self.intent,
            (choices.binding.target_head, expected),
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

        let mut note = |tx: &mut worth_relational::Tx| {
            tx.set_gate_purpose(self.session.purpose());
            crate::write::note(core, tx, principal, None)
        };
        let replayed = if kind == TransactionKind::Revert {
            core.rel.revert_commit(target, commit, by, Some(&mut note))
        } else if kind == TransactionKind::Merge {
            core.rel
                .reapply_undone_merge(target, commit, by, Some(&mut note))
        } else {
            core.rel.cherry_pick(target, commit, by, Some(&mut note))
        };
        let receipt = replayed.map_err(|e| unknown_or(e, commit, (principal, source)))?;
        if receipt.changed() {
            core.announce(actor, target, &receipt);
        }
        Ok(receipt)
    }

    fn holder(&self, branch: BranchId, commit: CommitId) -> Result<BranchId, Error> {
        let opened = (self.core()).try_open_view(branch, self.session.reader(), Some(commit))?;
        match opened {
            Some(_) => Ok(branch),
            None => Err(worth_relational::Error::UnknownCommit(commit).into()),
        }
    }

    /// Select a readable source. Replay checks it again inside the transaction.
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

    let receipt = refs.merge(
        source,
        &options,
        Some(&mut |tx| crate::write::note(core, tx, actor.principal(), None)),
    )?;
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
    let Some((choices, landing, readiness)) =
        core.rel
            .resume_merge_review((target, source), reader, intent)?
    else {
        return Ok(None);
    };
    super::review::review(core, reader, &choices, (landing, readiness)).map(Some)
}
