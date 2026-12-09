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
use worth_relational::{
    DurabilityPolicy, ForkGrantCeiling, ForkPlan, ForkProtection, RecordWrites,
};
use worth_value::Value;

use super::Session;
use crate::home::{key_bytes, note_record, Core};
use crate::Error;

const NAMES: &str = "worth.host.branch-name";

/// The session's branch operations.
pub struct SessionBranches<'s, P> {
    pub(super) session: &'s Session<P>,
}

fn lookup(core: &Core, name: &str) -> Result<Option<BranchId>, Error> {
    Ok(match core.record(NAMES, name.as_bytes())?.as_deref() {
        Some([Value::UInt(branch)]) => Some(BranchId::new(*branch)),
        _ => None,
    })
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
    // One registry lock from the name check to its record: two forks
    // racing for one name never both win it.
    let _records = core.records.lock()?;
    if lookup(core, name)?.is_some() {
        return Err(Error::BranchName { exists: true });
    }
    let mut named = RecordWrites::default();
    let pending = [(name.as_bytes(), Some(Vec::new()))];
    core.note_records(&mut named, NAMES, &pending, true)?;
    let plan = ForkPlan {
        durability,
        ceiling,
        protection: ForkProtection::Set(core.program.protection_for(name)),
    };
    let key = key_bytes(name.as_bytes())?;
    let branch = core.rel.fork_noted(from, plan, |branch, _| {
        let record = vec![Value::UInt(branch.get())];
        note_record(&mut named, NAMES, &key, Some(record));
        named
    })?;
    Ok(branch)
}

impl<'s, P> SessionBranches<'s, P> {
    pub(super) fn new(session: &'s Session<P>) -> Self {
        Self { session }
    }

    pub(super) fn core(&self) -> &Core {
        &self.session.core
    }

    pub(super) fn require(&self, branch: BranchId, ability: Ability) -> Result<(), Error> {
        self.core().admit()?;
        self.core()
            .require(branch, self.session.principal(), ability)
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
        self.require(from, Ability::Read)?;
        fork_named(self.core(), from, name, durability, ceiling)
    }

    /// The branch named `name`; a branch the principal may not read is
    /// not found, exactly like one that does not exist.
    pub fn lookup(&self, name: &str) -> Result<BranchId, Error> {
        self.core().admit()?;
        match lookup(self.core(), name)? {
            Some(branch) if self.readable(branch)? => Ok(branch),
            _ => Err(Error::BranchName { exists: false }),
        }
    }

    /// Every named branch the principal may read whose name starts with
    /// `prefix`, in name order.
    pub fn list(&self, prefix: &str) -> Result<Vec<(String, BranchId)>, Error> {
        let core = self.core();
        core.admit()?;
        let mut named = Vec::new();
        for key in core.record_keys(NAMES)? {
            let Ok(name) = String::from_utf8(key.into_vec()) else {
                continue;
            };
            if name.starts_with(prefix)
                && let Some(branch) = lookup(core, &name)?
                && self.readable(branch)?
            {
                named.push((name, branch));
            }
        }
        named.sort();
        Ok(named)
    }

    /// Whether the principal holds `Read` on `branch`.
    fn readable(&self, branch: BranchId) -> Result<bool, Error> {
        self.session.readable(branch)
    }

    /// Moves the session to `branch`; the next read and batch use it.
    pub fn switch(&self, branch: BranchId) -> Result<(), Error> {
        self.require(branch, Ability::Read)?;
        self.session.move_to(branch)
    }

    /// Deletes the branch named `name` and its name. Refused when its
    /// protection forbids deleting it.
    pub fn delete(&self, name: &str) -> Result<(), Error> {
        let branch = self.lookup(name)?;
        self.require(branch, Ability::Write)?;
        let core = self.core();
        let _records = core.records.lock()?;
        let mut forgotten = RecordWrites::default();
        core.note_records(&mut forgotten, NAMES, &[(name.as_bytes(), None)], true)?;
        core.rel.delete_branch_noted(branch, forgotten)?;
        Ok(())
    }

    pub fn protection(&self, branch: BranchId) -> Result<BranchProtection, Error> {
        self.require(branch, Ability::Read)?;
        Ok(self.core().rel.protection(branch)?)
    }
}
