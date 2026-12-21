//! Branches: create and fork (under a grant ceiling), switch, list by name
//! prefix, protection and delete. Branch names are host home records: a
//! branch keeps its name across undo, and the name never rewinds. A new
//! branch is born with the protection the program's branch rules declare
//! for its name, and its name, protection and branch grants land in the
//! fork's own delta; a deletion forgets the name in its own. Every
//! operation is authorized for the session's principal on the branch
//! itself: `Read` to fork from, find, list or stand on a branch, `Delete`
//! to delete one. The spine decides a fork's, a deletion's and a
//! protection's right again on the root it publishes onto, so a
//! revocation landing after this door's own check still refuses it. A branch the principal may not read is not found by
//! name and is never listed.

use crate::{EffectPosture, Home};
use worth_authz::{Ability, BranchProtection, Rights};
use worth_home::{ForkPlan, ForkProtection};
use worth_id::BranchId;
use worth_relational::{DurabilityPolicy, ForkGrantCeiling, Sharing};

use super::Session;
use crate::home::{Core, Standing};
use crate::lifecycle::FrontDoorOp;
use crate::Error;
use worth_home::{DeleteNote, ForkNote};

/// The session's branch operations.
pub struct SessionBranches<'s, P> {
    pub(super) session: &'s Session<P>,
    pub(super) intent: crate::BranchIntent,
    pub(super) proof: Option<&'s crate::FreshAuthProof>,
}

fn lookup(core: &Core, name: &str) -> Result<Option<BranchId>, Error> {
    Ok(core.rel.home_records()?.named_branch(name)?)
}

/// Forks `from` as `name` by `by`: the name, its protection and the fork
/// land in one delta, which the spine admits only while `by` holds fork on
/// `from`.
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
    // The name is checked and taken in the fork's own edit, against the
    // root it publishes onto: two forks racing for one name never both
    // win it.
    Ok(core.rel.fork(from, plan, ForkNote::Name(name.to_owned()))?)
}

impl<P: worth_query_decl::WorthProgram> Home<P> {
    /// Shares the admitted branch head in a durable, permanently inert environment.
    pub fn fork_environment(&self, source: &Session<P>, name: &str) -> Result<BranchId, Error> {
        if !std::sync::Arc::ptr_eq(&self.core, &source.core) {
            return Err(Error::BranchName { exists: false });
        }
        self.core.admit(FrontDoorOp::Branches)?;
        let from = source.branch()?;
        let reader = source.reader();
        let protection =
            ForkProtection::Environment(self.core.program.protection_for(name), reader);
        fork_named(
            &self.core,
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
    pub fn effect_posture(&self) -> Result<EffectPosture, Error> {
        let branch = self.session.branch()?;
        self.require(branch, Ability::Enter)?;
        if !self.core().rel.branch(branch)?.is_live() {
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
        &self.session.core
    }

    /// Refuses unless the session holds `ability` on `branch`: entering it
    /// as the session reads, for its purpose; acting on it (fork, merge,
    /// protect) as its [`writer`](crate::write::writer). A branch that
    /// does not exist refuses alike.
    pub(super) fn require(&self, branch: BranchId, ability: Ability) -> Result<(), Error> {
        self.core().admit(FrontDoorOp::Branches)?;
        let actor = match ability == Ability::Enter {
            true => self.session.reader(),
            false => crate::write::writer(self.session.reader()),
        };
        self.core().require(branch, actor, ability)
    }

    /// Forks the session's branch as `name`, durable, inheriting every
    /// branch grant.
    pub fn create(&self, name: &str) -> Result<BranchId, Error> {
        self.create_withholding(name, Rights::NONE)
    }

    /// Forks the session's branch as `name`, durable, inheriting every
    /// branch grant without the rights `withheld`, domain abilities kept.
    /// The name, the protection its branch rules declare and the copied
    /// grants land in the fork's one delta, so withholding
    /// [`Ability::Protect`] and [`Ability::Fork`] seals a release branch:
    /// no copied grant ever lets its creator reopen it or branch from it.
    pub fn create_withholding(&self, name: &str, withheld: Rights) -> Result<BranchId, Error> {
        let ceiling = match withheld.is_empty() {
            true => ForkGrantCeiling::inherit_all(),
            // An undeclared domain ability is never held, so the built-in
            // rights and the declared ones are every right a grant holds.
            false => {
                let domain = self.core().program.domain_rights();
                let every = Rights::of(&Ability::ALL).union(domain);
                ForkGrantCeiling::at_most(every.without(withheld))
            }
        };
        self.fork(name, DurabilityPolicy::PowerLossDurable, ceiling)
    }

    /// Forks the session's branch as `name` with `durability`, carrying no
    /// branch grant beyond `ceiling`. Refused when the source's protection
    /// forbids branching from it.
    pub fn fork(
        &self,
        name: &str,
        durability: DurabilityPolicy,
        ceiling: ForkGrantCeiling,
    ) -> Result<BranchId, Error> {
        let from = self.session.branch()?;
        self.require(from, Ability::Fork)?;
        let by = self.session.principal();
        fork_named(
            self.core(),
            (from, by),
            ForkProtection::Set(self.core().program.protection_for(name)),
            name,
            durability,
            ceiling,
        )
    }

    /// The branch named `name`; a branch the principal may not read is
    /// not found, exactly like one that does not exist.
    pub fn lookup(&self, name: &str) -> Result<BranchId, Error> {
        self.core().admit(FrontDoorOp::Branches)?;
        match lookup(self.core(), name)? {
            Some(branch) if self.readable(branch)? => Ok(branch),
            _ => Err(Error::BranchName { exists: false }),
        }
    }

    /// Every named branch the principal may read whose name starts with
    /// `prefix`, in name order.
    pub fn list(&self, prefix: &str) -> Result<Vec<(String, BranchId)>, Error> {
        let core = self.core();
        core.admit(FrontDoorOp::Branches)?;
        let mut named = Vec::new();
        for (name, branch) in core.rel.home_records()?.branch_names()? {
            if name.starts_with(prefix) && self.readable(branch)? {
                named.push((name, branch));
            }
        }
        named.sort();
        Ok(named)
    }

    /// Whether the principal may enter `branch`.
    fn readable(&self, branch: BranchId) -> Result<bool, Error> {
        // The directory snapshot can still name a branch the live writer
        // deleted or revoked. A withheld view must not reveal that name.
        match self.session.readable(branch) {
            Err(Error::ReleaseUnavailable) => Ok(false),
            result => result,
        }
    }

    /// Moves the session to `branch`; the next read and batch use it.
    pub fn switch(&self, branch: BranchId) -> Result<(), Error> {
        self.require(branch, Ability::Enter)?;
        let target = Standing::claim(&self.session.core, branch)?
            .ok_or(worth_relational::Error::UnknownBranch(branch))?;
        self.session.settle(target)
    }

    /// Deletes the branch named `name` and its name, as a principal
    /// holding [`Ability::Delete`] on it: no data, merge or protect right
    /// stands in for it. A fork copies its source's grants under its
    /// ceiling, so `Delete` held on `main`, where it deletes nothing,
    /// reaches each fork whose ceiling keeps it. Refused when its
    /// protection forbids deleting it; a branch the principal may not
    /// read is not found.
    pub fn delete(&self, name: &str) -> Result<(), Error> {
        let branch = self.lookup(name)?;
        self.require(branch, Ability::Delete)?;
        let core = self.core();
        core.rel.delete_branch(
            branch,
            Some(self.session.principal()),
            DeleteNote::Name(name.to_owned()),
        )?;
        Ok(())
    }

    pub fn protection(&self, branch: BranchId) -> Result<BranchProtection, Error> {
        self.require(branch, Ability::Enter)?;
        Ok(self.core().rel.protection(branch)?)
    }

    /// Shares `branch` under `protection`, as the session's principal:
    /// refused unless it holds protect on the branch. A branch's
    /// protection is a home row no undo or checkout rewinds.
    pub fn protect(&self, branch: BranchId, protection: BranchProtection) -> Result<(), Error> {
        let from = self.session.branch()?;
        if from != branch {
            self.core().require_live(from)?;
        }
        self.require(branch, Ability::Protect)?;
        let sharing = Sharing::Shared(protection);
        let by = Some(self.session.principal());
        self.core().rel.set_sharing(branch, sharing, by)?;
        Ok(())
    }
}
