//! Branches: create and fork (under a grant ceiling), switch, list by name prefix, protection
//! and delete. Branch names are host home records: a branch keeps its name across undo, and the
//! name never rewinds. A new branch is born with the protection the program's branch rules
//! declare for its name, and its name, protection and branch grants land in the fork's own
//! delta; a deletion forgets the name in its own. Every operation is authorized for the
//! session's principal on the branch itself: `Read` to fork from, find, list or stand on a
//! branch, `Delete` to delete one. The spine decides a fork's, a deletion's and a protection's
//! right again on the root it publishes onto, so a revocation landing after this door's own
//! check still refuses it. A branch the principal may not read is not found by name and is never
//! listed.

use super::Session;
use crate::{
    error::Unknown,
    home::{Core, Standing},
    EffectPosture, Error, Home,
};
use worth_authz::{Ability, BranchProtection, Rights};
use worth_home::{DeleteNote, ForkNote, ForkPlan, ForkProtection};
use worth_id::BranchId;
use worth_relational::{
    DurabilityPolicy, ExpectedHeadToken, ExpectedSharingToken, ForkGrantCeiling, Sharing,
};

/// The session's branch operations.
pub struct SessionBranches<'s, P> {
    pub(super) session: &'s Session<P>,
    pub(super) intent: crate::BranchIntent,
    pub(super) proof: Option<&'s crate::FreshAuthProof>,
}

fn lookup(core: &Core, name: &str) -> Result<Option<BranchId>, Error> {
    Ok(core.rel.home_records()?.named_branch(name)?)
}

/// Forks `from` as `name` by `by`: the name, its protection and the fork land in one delta,
/// which the spine admits only while `by` holds fork on `from`.
fn fork_named(
    core: &Core,
    (from, by): (BranchId, worth_id::EntityId),
    protection: ForkProtection,
    name: &str,
    durability: DurabilityPolicy,
    ceiling: ForkGrantCeiling,
) -> Result<BranchId, Error> {
    let plan = ForkPlan {
        durability,
        ceiling,
        protection,
        by: Some(by),
    };
    // The name is checked and taken in the fork's own edit, against the root it publishes onto:
    // two forks racing for one name never both win it.
    Ok(core.rel.fork(from, plan, ForkNote::Name(name.to_owned()))?)
}

impl<P: worth_query_decl::WorthProgram> Home<P> {
    /// Authorizes a durable feature fork to send external effects and write
    /// keyed records. The source must itself dispatch and allow this actor to fork.
    /// Ordinary forks, including further forks of this branch, remain inert.
    #[inline]
    pub fn fork_feature(&self, source: &Session<P>, name: &str) -> Result<BranchId, Error> {
        self.core.fork_feature(&source.inner, name)
    }

    /// Shares the admitted branch head in a durable, permanently inert environment.
    #[inline]
    pub fn fork_environment(&self, source: &Session<P>, name: &str) -> Result<BranchId, Error> {
        self.core.fork_environment(&source.inner, name)
    }
}

impl crate::home::Core {
    fn fork_feature(
        self: &std::sync::Arc<Self>,
        source: &crate::session::SessionCore,
        name: &str,
    ) -> Result<BranchId, Error> {
        if !std::sync::Arc::ptr_eq(self, &source.core) {
            return Err(Error::BranchName { exists: false });
        }
        let from = source.branch()?;
        source.require_branch(from, Ability::Enter)?;
        if !self.rel.branch(from)?.dispatches() {
            self.require_live(from)?;
        }
        fork_named(
            self,
            (from, source.principal()),
            ForkProtection::Feature(self.program.protection_for(name), source.reader()),
            name,
            DurabilityPolicy::PowerLossDurable,
            ForkGrantCeiling::inherit_all(),
        )
    }

    fn fork_environment(
        self: &std::sync::Arc<Self>,
        source: &crate::session::SessionCore,
        name: &str,
    ) -> Result<BranchId, Error> {
        if !std::sync::Arc::ptr_eq(self, &source.core) {
            return Err(Error::BranchName { exists: false });
        }
        self.require_open()?;
        let from = source.branch()?;
        let reader = source.reader();
        let protection = ForkProtection::Environment(self.program.protection_for(name), reader);
        fork_named(
            self,
            (from, reader.principal()),
            protection,
            name,
            DurabilityPolicy::PowerLossDurable,
            ForkGrantCeiling::inherit_all(),
        )
    }
}

impl<'s, P> SessionBranches<'s, P> {
    /// The effective dispatch policy at the captured branch.
    #[inline]
    pub fn effect_posture(&self) -> Result<EffectPosture, Error> {
        let branch = self.session.branch()?;
        self.require(branch, Ability::Enter)?;
        if !self.core().rel.branch(branch)?.dispatches() {
            return Ok(EffectPosture::Inert);
        }
        Ok(self.core().rel.effect_posture()?)
    }
    pub(super) fn new(session: &'s Session<P>) -> Self {
        Self {
            session,
            intent: Default::default(),
            proof: None,
        }
    }
    /// Apply to the next preview, merge, or ref transaction on this handle.
    #[must_use]
    pub fn governed(
        mut self,
        intent: crate::BranchIntent,
        proof: Option<&'s crate::FreshAuthProof>,
    ) -> Self {
        self.intent = intent;
        self.proof = proof;
        self
    }
    pub(super) fn core(&self) -> &Core {
        &self.session.inner.core
    }
    /// Refuses unless the session holds `ability` on `branch`, evaluated with the session's
    /// audience: `worth-authz` honors purpose-bound allows for disclosing rights like `Enter`
    /// and ignores them for changing branch rights (`Fork`, `Merge`, `Protect`, `Delete`). A
    /// branch that does not exist refuses alike.
    pub(super) fn require(&self, branch: BranchId, ability: Ability) -> Result<(), Error> {
        self.session.inner.require_branch(branch, ability)
    }
    /// Forks the session's branch as `name`, durable, inheriting every branch grant.
    pub fn create(&self, name: &str) -> Result<BranchId, Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        self.create_withholding(name, Rights::NONE)
    }
    /// Forks the session's branch as `name`, durable, inheriting every branch grant without the
    /// rights `withheld`, domain abilities kept. The name, the protection its branch rules
    /// declare and the copied grants land in the fork's one delta, so withholding
    /// [`Ability::Protect`] and [`Ability::Fork`] seals a release branch: no copied grant ever
    /// lets its creator reopen it or branch from it.
    #[inline]
    pub fn create_withholding(&self, name: &str, withheld: Rights) -> Result<BranchId, Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        self.session.inner.create_withholding(name, withheld)
    }
    /// Forks the session's branch as `name` with `durability`, carrying no branch grant beyond
    /// `ceiling`. Refused when the source's protection forbids branching from it.
    #[inline]
    pub fn fork(
        &self,
        name: &str,
        durability: DurabilityPolicy,
        ceiling: ForkGrantCeiling,
    ) -> Result<BranchId, Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        self.session.inner.fork(name, durability, ceiling)
    }
    /// The branch named `name`; a branch the principal may not read is
    /// not found, exactly like one that does not exist.
    #[inline]
    pub fn lookup(&self, name: &str) -> Result<BranchId, Error> {
        self.session.inner.lookup(name)
    }
    /// Every named branch the principal may read whose name starts with `prefix`, in name order.
    #[inline]
    pub fn list(&self, prefix: &str) -> Result<Vec<(String, BranchId)>, Error> {
        self.session.inner.list(prefix)
    }

    /// Moves the session to `branch`; the next read and batch use it.
    #[inline]
    pub fn switch(&self, branch: BranchId) -> Result<(), Error> {
        self.session.inner.switch(branch)
    }
    /// Deletes the branch named `name` and its name, as a principal holding [`Ability::Delete`]
    /// on it: no data, merge or protect right stands in for it. A fork copies its source's
    /// grants under its ceiling, so `Delete` held on `main`, where it deletes nothing, reaches
    /// each fork whose ceiling keeps it. Refused when its protection forbids deleting it; a
    /// branch the principal may not read is not found.
    #[inline]
    pub fn delete(&self, name: &str) -> Result<(), Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        self.session.inner.delete(name)
    }
    /// Deletes `branch` and its name only if it is still the branch the caller looked at: at
    /// `head` ([`Session::expected_head`]) and shared as `sharing` saw it
    /// ([`Session::expected_sharing`]), both decided as the deletion lands. Rights and
    /// protection are [`Self::delete`]'s. A commit, undo or protection change since refuses with
    /// [`Error::HeadMoved`]; a grant on the branch made or revoked since refuses as
    /// `REL_SHARING_MOVED`. A branch deleted since refuses exactly as one the principal may not
    /// enter, whoever holds its name now. An unnamed branch (a history line, a bookmark's pin, a
    /// gesture) is retired by its own door and refused here.
    ///
    /// ```no_run
    /// # use worth_query_host::{Error, Session};
    /// # fn abandon<P: worth_query_decl::WorthProgram>(draft: &Session<P>, elsewhere: &Session<P>) -> Result<(), Error> {
    /// let (branch, sharing) = (draft.branch()?, draft.expected_sharing()?);
    /// let head = draft.expected_head()?;
    /// // The user reviews the draft and abandons it.
    /// match elsewhere.branches().delete_expected(branch, &head, &sharing) {
    ///     Err(Error::HeadMoved { .. }) => println!("someone else committed; keep it"),
    ///     deleted => deleted?,
    /// }
    /// # Ok(())
    /// # }
    /// ```
    #[inline]
    pub fn delete_expected(
        &self,
        branch: BranchId,
        head: &ExpectedHeadToken,
        sharing: &ExpectedSharingToken,
    ) -> Result<(), Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        self.session.inner.delete_expected(branch, head, sharing)
    }
    #[inline]
    pub fn protection(&self, branch: BranchId) -> Result<BranchProtection, Error> {
        self.session.inner.protection(branch)
    }
    /// Shares `branch` under `protection`, as the session's principal: refused unless it holds
    /// protect on the branch. A branch's protection is a home row no undo or checkout rewinds.
    #[inline]
    pub fn protect(&self, branch: BranchId, protection: BranchProtection) -> Result<(), Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        self.session.inner.protect(branch, protection)
    }
}

impl super::SessionCore {
    fn create_withholding(&self, name: &str, withheld: Rights) -> Result<BranchId, Error> {
        let ceiling = match withheld.is_empty() {
            true => ForkGrantCeiling::inherit_all(),
            // An undeclared domain ability is never held, so the built-in
            // rights and the declared ones are every right a grant holds.
            false => {
                let domain = self.core.program.domain_rights();
                let every = Rights::of(&Ability::ALL).union(domain);
                ForkGrantCeiling::at_most(every.without(withheld))
            }
        };
        self.fork(name, DurabilityPolicy::PowerLossDurable, ceiling)
    }

    fn fork(
        &self,
        name: &str,
        durability: DurabilityPolicy,
        ceiling: ForkGrantCeiling,
    ) -> Result<BranchId, Error> {
        let from = self.branch()?;
        self.require_branch(from, Ability::Fork)?;
        let by = self.principal();
        fork_named(
            &self.core,
            (from, by),
            ForkProtection::Set(self.core.program.protection_for(name)),
            name,
            durability,
            ceiling,
        )
    }

    fn lookup(&self, name: &str) -> Result<BranchId, Error> {
        self.core.require_open()?;
        match lookup(&self.core, name)? {
            Some(branch) if self.branch_readable(branch)? => Ok(branch),
            _ => Err(Error::BranchName { exists: false }),
        }
    }

    fn list(&self, prefix: &str) -> Result<Vec<(String, BranchId)>, Error> {
        let core = &self.core;
        core.require_open()?;
        Ok(core.rel.visible_branches(self.reader(), prefix)?)
    }

    fn branch_readable(&self, branch: BranchId) -> Result<bool, Error> {
        // The directory snapshot can still name a branch the live writer
        // deleted or revoked. A withheld view must not reveal that name.
        match self.readable(branch) {
            Err(Error::ReleaseUnavailable) => Ok(false),
            result => result,
        }
    }

    fn switch(&self, branch: BranchId) -> Result<(), Error> {
        self.require_branch(branch, Ability::Enter)?;
        let target = Standing::claim(&self.core, branch)?
            .ok_or(worth_relational::Error::UnknownBranch(branch))?;
        self.settle(target)
    }

    fn delete(&self, name: &str) -> Result<(), Error> {
        let branch = self.lookup(name)?;
        self.require_branch(branch, Ability::Delete)?;
        let by = Some(self.principal());
        let note = DeleteNote::Name(name.to_owned());
        self.core.rel.delete_branch(branch, by, note)?;
        Ok(())
    }

    fn delete_expected(
        &self,
        branch: BranchId,
        head: &ExpectedHeadToken,
        sharing: &ExpectedSharingToken,
    ) -> Result<(), Error> {
        self.require_branch(branch, Ability::Enter)?;
        self.require_branch(branch, Ability::Delete)?;
        let by = Some(self.principal());
        let deleted = self
            .core
            .rel
            .delete_branch_expected(branch, by, head, sharing);
        let refused = match deleted {
            Ok(_) => return Ok(()),
            Err(refused) => Error::from(refused),
        };
        if Unknown::Branch.says(&refused) {
            // Deleted since the checks above: refuse as they now do.
            self.require_branch(branch, Ability::Enter)?;
        }
        Err(refused)
    }

    fn protection(&self, branch: BranchId) -> Result<BranchProtection, Error> {
        self.require_branch(branch, Ability::Enter)?;
        Ok(self.core.rel.protection(branch)?)
    }

    fn protect(&self, branch: BranchId, protection: BranchProtection) -> Result<(), Error> {
        let from = self.branch()?;
        if from != branch {
            self.core.require_live(from)?;
        }
        self.require_branch(branch, Ability::Protect)?;
        let sharing = Sharing::Shared(protection);
        let by = Some(self.principal());
        self.core.rel.set_sharing(branch, sharing, by)?;
        Ok(())
    }
}
