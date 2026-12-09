//! Branches: create and fork (under a grant ceiling), switch, list by
//! name prefix, protection, merge preview and merge, cherry-pick and
//! revert. Branch names are home records: a branch keeps its name across
//! undo, and the name never rewinds with a branch.

use worth_authz::BranchProtection;
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId, TableId};
use worth_relational::{
    DurabilityPolicy, ForkGrantCeiling, MergeOptions, MergePreview, Receipt, Resolutions,
};
use worth_value::Value;

use super::Session;
use crate::diagnostics::{TransactionEvent, TransactionKind};
use crate::home::Core;
use crate::schema::name_id;
use crate::Error;

/// The session's branch operations.
pub struct SessionBranches<'s, P> {
    session: &'s Session<P>,
}

fn names_key(slot: u64) -> (EntityId, SchemaAspectId) {
    let table = TableId::new(name_id("table", "worth.host.branch-name"));
    (
        EntityId::new(table, slot, 0),
        SchemaAspectId::new(name_id("aspect", "worth.host.branch-name")),
    )
}

fn name_slot(name: &str) -> u64 {
    let digest = blake3::Hasher::new_derive_key("worth.host.branch-name.v1")
        .update(name.as_bytes())
        .finalize();
    (u64::from_le_bytes(digest.as_bytes()[..8].try_into().expect("eight bytes")) >> 1).max(1)
}

/// Every named branch, in name order.
fn named(core: &Core) -> Result<Vec<(String, BranchId)>, Error> {
    let (index, aspect) = names_key(0);
    let mut names = Vec::new();
    for value in core.rel.memo(index, aspect)?.unwrap_or_default() {
        let Value::Text(name) = value else { continue };
        let (key, aspect) = names_key(name_slot(&name));
        if let Some([Value::UInt(branch)]) = core.rel.memo(key, aspect)?.as_deref() {
            names.push((name, BranchId::new(*branch)));
        }
    }
    Ok(names)
}

fn record_name(core: &Core, name: &str, branch: Option<BranchId>) -> Result<(), Error> {
    let _records = core.records.lock()?;
    let mut names: Vec<String> = named(core)?
        .into_iter()
        .map(|(name, _)| name)
        .filter(|held| held != name)
        .collect();
    if branch.is_some() {
        names.push(name.to_owned());
        names.sort();
    }
    let (key, aspect) = names_key(name_slot(name));
    core.rel.memo_put(
        key,
        aspect,
        branch.map(|branch| vec![Value::UInt(branch.get())]),
    )?;
    let (index, aspect) = names_key(0);
    core.rel.memo_put(
        index,
        aspect,
        Some(names.into_iter().map(Value::Text).collect()),
    )?;
    Ok(())
}

impl<'s, P> SessionBranches<'s, P> {
    pub(super) fn new(session: &'s Session<P>) -> Self {
        Self { session }
    }

    fn core(&self) -> &Core {
        &self.session.core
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
    /// branch grant beyond `ceiling`.
    pub fn fork(
        &self,
        name: &str,
        durability: DurabilityPolicy,
        ceiling: ForkGrantCeiling,
    ) -> Result<BranchId, Error> {
        self.core().admit()?;
        if self.lookup(name).is_ok() {
            return Err(Error::BranchName { exists: true });
        }
        let branch = self
            .core()
            .rel
            .fork_under(self.session.branch()?, durability, ceiling)?;
        record_name(self.core(), name, Some(branch))?;
        Ok(branch)
    }

    /// The branch named `name`.
    pub fn lookup(&self, name: &str) -> Result<BranchId, Error> {
        let (key, aspect) = names_key(name_slot(name));
        match self.core().rel.memo(key, aspect)?.as_deref() {
            Some([Value::UInt(branch)]) => Ok(BranchId::new(*branch)),
            _ => Err(Error::BranchName { exists: false }),
        }
    }

    /// Every named branch whose name starts with `prefix`, in name order.
    pub fn list(&self, prefix: &str) -> Result<Vec<(String, BranchId)>, Error> {
        Ok(named(self.core())?
            .into_iter()
            .filter(|(name, _)| name.starts_with(prefix))
            .collect())
    }

    /// Moves the session to `branch`; the next read and batch use it.
    pub fn switch(&self, branch: BranchId) -> Result<(), Error> {
        self.core().rel.branch(branch)?;
        self.session.move_to(branch)
    }

    /// Deletes the branch named `name` and its name.
    pub fn delete(&self, name: &str) -> Result<(), Error> {
        let branch = self.lookup(name)?;
        self.core().rel.delete_branch(branch)?;
        record_name(self.core(), name, None)
    }

    pub fn protection(&self, branch: BranchId) -> Result<BranchProtection, Error> {
        Ok(self.core().rel.protection(branch)?)
    }

    /// What merging `source` into the session's branch would do under
    /// `resolutions`: its conflicts and the digest sealing the plan.
    pub fn preview_merge(
        &self,
        source: BranchId,
        resolutions: &Resolutions,
    ) -> Result<MergePreview, Error> {
        Ok(self
            .core()
            .rel
            .preview_merge(self.session.branch()?, source, resolutions)?)
    }

    /// Merges `source` into the session's branch three-way, every
    /// conflict settled by `options.resolutions`, refused unless the plan
    /// still has digest `options.expected` when one is given. The session
    /// principal is the recorded actor.
    pub fn merge_branch(&self, source: BranchId, options: &MergeOptions) -> Result<Receipt, Error> {
        let mut options = options.clone();
        options.actor = Some(self.session.principal());
        let target = self.session.branch()?;
        let receipt = self.core().rel.merge_branch(target, source, &options)?;
        self.publish(TransactionKind::Merge, &receipt)?;
        Ok(receipt)
    }

    /// Replays `commit`'s changes onto the session's branch.
    pub fn cherry_pick(&self, commit: CommitId) -> Result<Receipt, Error> {
        let receipt = self
            .core()
            .rel
            .cherry_pick(self.session.branch()?, commit)?;
        self.publish(TransactionKind::CherryPick, &receipt)?;
        Ok(receipt)
    }

    /// Commits the inverse of `commit` on the session's branch.
    pub fn revert_commit(&self, commit: CommitId) -> Result<Receipt, Error> {
        let receipt = self
            .core()
            .rel
            .revert_commit(self.session.branch()?, commit)?;
        self.publish(TransactionKind::Revert, &receipt)?;
        Ok(receipt)
    }

    fn publish(&self, kind: TransactionKind, receipt: &Receipt) -> Result<(), Error> {
        let event = TransactionEvent {
            kind,
            branch: self.session.branch()?,
            commit: receipt.commit(),
            actor: Some(self.session.principal()),
            lsn: receipt.lsn(),
        };
        self.core().transactions.lock()?.publish(event);
        Ok(())
    }
}
