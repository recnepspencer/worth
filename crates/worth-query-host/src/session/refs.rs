//! One publication on the branch captured when the builder opens.
use super::{MergeApproval, SessionBranches};
use crate::{
    Ability, BranchId, BranchProtection, CommitId, Error, MergePlanDigest, Receipt, RefOrigin,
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
            door: SessionBranches::new(self.session),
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
    pub fn publish(self) -> Result<Receipt, Error> {
        self.door.require(self.target, Ability::Enter)?;
        self.enter()?;
        Ok(self.refs.publish()?)
    }

    /// Land the merge and all requested edits in the same WAL frame.
    pub fn merge(
        self,
        source: BranchId,
        resolutions: &Resolutions,
        expected: Option<MergePlanDigest>,
        approval: Option<&MergeApproval>,
    ) -> Result<Receipt, Error> {
        self.door.require(self.target, Ability::Merge)?;
        self.door.require(source, Ability::Enter)?;
        self.enter()?;
        super::merges::land(
            self.refs,
            self.door.core(),
            self.door.session.reader(),
            (self.target, source),
            (resolutions, expected, approval),
        )
    }
}
