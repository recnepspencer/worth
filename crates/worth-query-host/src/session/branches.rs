//! Branches: create and fork (under a grant ceiling), switch, list by name
//! prefix, protection and delete. Branch names are host home records: a
//! branch keeps its name across undo, and the name never rewinds. A new
//! branch is born with the protection the program's branch rules declare
//! for its name, and its name, protection and branch grants land in the
//! fork's own delta; a deletion forgets the name in its own. Every
//! operation is authorized for the session's principal on the branch
//! itself: `Read` to fork from, find, list or stand on a branch, `Write`
//! to delete one. A branch the principal may not read is not found by
//! name and is never listed.

use worth_authz::{Ability, BranchProtection};
use worth_id::BranchId;
use worth_relational::{DurabilityPolicy, ForkGrantCeiling, ForkPlan, ForkProtection, Sharing};
use worth_value::Value;

use super::Session;
use crate::home::{corrupt, Core, HostRecord, RecordTxn};
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// The branch a name names.
struct BranchName {
    name: String,
    branch: BranchId,
}

impl HostRecord for BranchName {
    const SPACE: &'static str = "worth.host.branch-name";
    const INDEXED: bool = true;

    fn key(&self) -> Vec<u8> {
        self.name.as_bytes().to_vec()
    }

    fn fields(&self) -> Vec<Value> {
        vec![Value::UInt(self.branch.get())]
    }

    fn decode(key: &[u8], fields: &[Value]) -> Result<Self, Error> {
        let name = String::from_utf8(key.to_vec()).map_err(|_| corrupt("branch name key"))?;
        match fields {
            [Value::UInt(branch)] => Ok(Self {
                name,
                branch: BranchId::new(*branch),
            }),
            _ => Err(corrupt("branch name record")),
        }
    }
}

/// The session's branch operations.
pub struct SessionBranches<'s, P> {
    pub(super) session: &'s Session<P>,
}

fn lookup(core: &Core, name: &str) -> Result<Option<BranchId>, Error> {
    let named = core.records().get::<BranchName>(name.as_bytes())?;
    Ok(named.map(|named| named.branch))
}

/// Forks `from` as `name`: the name, its protection and the fork land in
/// one delta.
fn fork_named(
    core: &Core,
    from: BranchId,
    name: &str,
    durability: DurabilityPolicy,
    ceiling: ForkGrantCeiling,
) -> Result<BranchId, Error> {
    let plan = ForkPlan {
        durability,
        ceiling,
        protection: ForkProtection::Set(core.program.protection_for(name)),
    };
    // The name is checked and taken in the fork's own edit, against the
    // root it publishes onto: two forks racing for one name never both
    // win it.
    core.rel.fork(from, plan, |edit, branch, _| {
        let mut records = RecordTxn::new(edit);
        if records.get::<BranchName>(name.as_bytes())?.is_some() {
            return Err(Error::BranchName { exists: true });
        }
        records.put(&BranchName {
            name: name.to_owned(),
            branch,
        })
    })
}

impl<'s, P> SessionBranches<'s, P> {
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
        fork_named(self.core(), from, name, durability, ceiling)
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
        for BranchName { name, branch } in core.records().list::<BranchName>()? {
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

    /// Deletes the branch named `name` and its name. Refused when its
    /// protection forbids deleting it.
    pub fn delete(&self, name: &str) -> Result<(), Error> {
        let branch = self.lookup(name)?;
        self.require(branch, Ability::Merge)?;
        let core = self.core();
        core.rel.delete_branch(branch, |edit| {
            RecordTxn::new(edit).remove::<BranchName>(name.as_bytes())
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
        self.require(branch, Ability::Protect)?;
        let sharing = Sharing::Shared(protection);
        self.core().rel.set_sharing(branch, sharing)?;
        Ok(())
    }
}
