//! One publication on the branch captured when the builder opens.
use super::{Approval, SessionBranches};
use crate::{
    Ability, ApprovalDigest, BranchId, BranchProtection, CommitId, Error, Receipt, RefOrigin,
    Resolutions, Sharing,
};

/// A session-bound ref publication. Edits are inert until merge or publish.
#[must_use]
pub struct RefTransaction<'s, P> {
    door: SessionBranches<'s, P>,
    target: BranchId,
    refs: worth_home::RefTransaction<'s>,
    sharing: Vec<BranchId>,
}

impl<'s, P> SessionBranches<'s, P> {
    /// Capture this session's target and principal for one atomic publication.
    pub fn ref_transaction(&self) -> Result<RefTransaction<'s, P>, Error> {
        let target = self.session.branch()?;
        let refs = self
            .session
            .core
            .rel
            .ref_transaction(target, self.session.reader());
        Ok(RefTransaction {
            door: SessionBranches::new(self.session).governed(self.intent.clone(), self.proof),
            target,
            refs,
            sharing: Vec::new(),
        })
    }
}

impl<P> RefTransaction<'_, P> {
    /// Open a durable immutable branch under the program's name rules.
    pub fn pin(mut self, name: &str, origin: RefOrigin) -> Self {
        let policy = self.door.core().program.protection_for(name);
        self.refs = self.refs.pin(name, origin, policy);
        self
    }

    /// Set a slot on the target. None expects an empty visible slot.
    pub fn tag(mut self, slot: u32, expected: Option<CommitId>, origin: RefOrigin) -> Self {
        self.refs = self.refs.tag(slot, expected, origin);
        self
    }

    pub fn protect(self, branch: BranchId, protection: BranchProtection) -> Self {
        self.set_sharing(branch, Sharing::Shared(protection))
    }

    pub fn set_sharing(mut self, branch: BranchId, sharing: Sharing) -> Self {
        self.sharing.push(branch);
        self.refs = self.refs.set_sharing(branch, sharing);
        self
    }

    fn enter(&self) -> Result<(), Error> {
        for branch in &self.sharing {
            if *branch != self.target {
                self.door.core().require_live(self.target)?;
            }
            self.door.require(*branch, Ability::Enter)?;
        }
        Ok(())
    }

    /// Publish against the captured head's branch without merging.
    pub fn preview_publication(
        &self,
    ) -> Result<(crate::ApprovalProposal, crate::ApprovalReadiness), Error> {
        self.door.require_review(self.target, self.target)?;
        self.enter()?;
        Ok(self.refs.preview_publication(&self.door.intent)?)
    }

    pub fn publish(self, expected: Option<ApprovalDigest>) -> Result<Receipt, Error> {
        self.door.require(self.target, Ability::Enter)?;
        self.enter()?;
        Ok(self
            .refs
            .publish(&self.door.intent, expected, self.door.proof)?)
    }

    /// Review the exact edits this builder will submit, on one disclosed root.
    pub fn preview_merge(
        &self,
        source: BranchId,
        choices: &Resolutions,
    ) -> Result<crate::MergeReview, Error> {
        self.review_for(source, choices, self.door.session.principal())
    }

    pub(super) fn review_for(
        &self,
        source: BranchId,
        choices: &Resolutions,
        lander: crate::EntityId,
    ) -> Result<crate::MergeReview, Error> {
        self.door.require_review(self.target, source)?;
        self.enter()?;
        // Source-pinned votes may survive target movement. A conflict
        // handle still belongs to the exact pair reviewed.
        let pinned_target = self
            .door
            .intent
            .source_pinned
            .then(|| {
                self.door
                    .core()
                    .open_view(self.target, self.door.session.reader(), None)
                    .map(|opened| opened.view.commit())
            })
            .transpose()?;
        let reviewed = self
            .refs
            .review_merge(source, choices, lander, &self.door.intent)?;
        super::review::review(
            &self.door.session.core,
            self.door.session.reader(),
            choices,
            pinned_target,
            reviewed,
        )
    }

    /// Land the merge and all requested edits in the same WAL frame.
    pub fn merge(
        self,
        source: BranchId,
        resolutions: &Resolutions,
        expected: Option<ApprovalDigest>,
        approval: Option<&Approval>,
    ) -> Result<Receipt, Error> {
        self.door.require(self.target, Ability::Merge)?;
        self.door.require(source, Ability::Enter)?;
        self.enter()?;
        super::merges::land(
            self.refs,
            self.door.core(),
            self.door.session.reader(),
            (self.target, source),
            (self.door.intent.clone(), self.door.proof),
            (resolutions, expected, approval),
        )
    }
}
