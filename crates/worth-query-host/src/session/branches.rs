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

use crate::{Acted, Committed, EffectPosture, ExpectedHeadToken, Home, RunKey};
use worth_authz::{Ability, BranchProtection};
use worth_id::BranchId;
use worth_relational::{
    BranchBinding, DurabilityPolicy, ForkGrantCeiling, ForkPlan, ForkProtection, Sharing,
};

use super::Session;
use crate::home::{BranchName, Core, RecordTxn};
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// The session's branch operations.
pub struct SessionBranches<'s, P> {
    pub(super) session: &'s Session<P>,
}

fn lookup(core: &Core, name: &str) -> Result<Option<BranchId>, Error> {
    let named = core.records().get::<BranchName>(name.as_bytes())?;
    Ok(named.map(|named| named.binding.branch()))
}

fn fork_named(core: &Core, from: BranchId, name: &str, plan: ForkPlan) -> Result<BranchId, Error> {
    core.rel.fork(from, plan, |edit, branch, _| {
        BranchName::install(edit, name, BranchBinding::Named(branch))
    })
}

impl<P: worth_query_decl::WorthProgram> Home<P> {
    /// Shares the admitted branch head in a durable, permanently inert environment.
    pub fn fork_environment(&self, source: &Session<P>, name: &str) -> Result<BranchId, Error> {
        if !std::sync::Arc::ptr_eq(&self.core, &source.core) {
            return Err(Error::BranchName { exists: false });
        }
        self.core.admit(FrontDoorOp::Branches)?;
        let from = source.branch()?;
        let plan = ForkPlan::environment(source.reader(), self.core.program.protection_for(name));
        fork_named(&self.core, from, name, plan)
    }
}

impl<'s, P> SessionBranches<'s, P> {
    /// Create a permanently inert preview once per principal and key. Keep
    /// the original key and expected head across retries. On
    /// [`Acted::Replayed`] recover the ID with [`Self::created_environment`]
    /// from the same source. The token cannot outlive the process, so after
    /// a restart ask `created_environment` first. A source that forbids
    /// branching refuses a first submission as it does the unkeyed fork.
    pub fn fork_environment_keyed(
        &self,
        name: &str,
        key: RunKey,
        expected: ExpectedHeadToken,
    ) -> Result<Acted<BranchId>, Error> {
        let core = self.core();
        core.admit(FrontDoorOp::Branches)?;
        let from = self.session.branch()?;
        let outcome = core.rel.fork_environment_keyed(
            from,
            self.session.reader(),
            (name, core.program.protection_for(name)),
            (key.raw(), key.issued()),
            expected,
            |edit, binding| BranchName::install(edit, name, binding),
        )?;
        crate::write::acted(core, outcome, |receipt| {
            Ok(Committed::new(receipt, core.rel.store().epoch(), from, 1))
        })
    }

    /// Resolve only the original creation for this source, principal and
    /// purpose. Missing access, deletion and name reuse all return
    /// [`Error::CreationNoLongerVisible`]. Retired keys remain unknown.
    pub fn created_environment(&self, key: RunKey) -> Result<BranchId, Error> {
        self.core().admit(FrontDoorOp::Branches)?;
        Ok(self.core().rel.created_environment(
            self.session.branch()?,
            self.session.reader(),
            (key.raw(), key.issued()),
        )?)
    }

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
        Self { session }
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
        self.fork(
            name,
            DurabilityPolicy::PowerLossDurable,
            ForkGrantCeiling::inherit_all(),
        )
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
        let plan = ForkPlan {
            durability,
            ceiling,
            protection: ForkProtection::Set(self.core().program.protection_for(name)),
            by: Some(self.session.principal()),
        };
        fork_named(self.core(), from, name, plan)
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
        for (name, branch) in core.records().names()? {
            if name.starts_with(prefix) && self.readable(branch)? {
                named.push((name, branch));
            }
        }
        named.sort();
        Ok(named)
    }

    /// Whether the principal may enter `branch`.
    fn readable(&self, branch: BranchId) -> Result<bool, Error> {
        self.session.readable(branch)
    }

    /// Moves the session to `branch`; the next read and batch use it.
    pub fn switch(&self, branch: BranchId) -> Result<(), Error> {
        self.require(branch, Ability::Enter)?;
        self.session.move_to(branch)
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
        core.rel
            .delete_branch(branch, Some(self.session.principal()), |edit| {
                BranchName::forget(&mut RecordTxn::new(edit), name, branch)
            })?;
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
