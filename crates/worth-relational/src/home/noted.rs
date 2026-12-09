//! Branch movements that carry global records in their own root delta: a
//! fork and the records naming it, a deletion and the records forgetting
//! it, land together or not at all, so a crash or a refusal never leaves a
//! branch its records do not describe, or a record naming a branch that is
//! gone.

use std::collections::BTreeMap;

use worth_authz::BranchProtection;
use worth_id::{BranchId, CommitId, EntityId};
use worth_value::Value;

use super::publish::Receipt;
use super::Home;
use crate::commit::{record_key, DbRoot, RootDelta};
use crate::constraints::{fork_plane, protection_key, ForkGrantCeiling};
use crate::git::DurabilityPolicy;
use crate::lifecycle::{
    admit, DeleteBranchOp, ForkHistoryLineOp, ForkOp, GatePass, GatedOp, WriteRecordsOp,
};
use crate::rows::{cell, BranchSharingRow, LoggedWrite, RowKey, RowSpace};
use crate::Error;

/// Global records one root delta writes beside a branch movement.
#[derive(Clone, Debug, Default)]
pub struct RecordWrites {
    writes: Vec<LoggedWrite>,
}

impl RecordWrites {
    /// Writes global record `record` (`None` deletes it). A later write of
    /// the same record in one delta replaces an earlier one.
    pub fn put(&mut self, record: EntityId, fields: Option<Vec<Value>>) {
        self.writes
            .push(LoggedWrite::authored(record_key(record), fields.map(cell)));
    }

    pub fn is_empty(&self) -> bool {
        self.writes.is_empty()
    }
}

/// The protection a fork is born with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ForkProtection {
    /// Its source's protection; refused when the source forbids branching.
    Inherit,
    /// `protection`, whatever its source's; refused when the source forbids
    /// branching.
    Set(BranchProtection),
    /// A line of the source's own history: every branch grant and the
    /// source's protection except `forbid_delete`, unclamped. It copies nothing the source does
    /// not already expose to the same principals, so a source that forbids
    /// branching still keeps its own history.
    HistoryLine,
}

/// How one fork is made.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct ForkPlan {
    pub durability: DurabilityPolicy,
    pub ceiling: ForkGrantCeiling,
    pub protection: ForkProtection,
}

/// `protection` without `forbid_delete`: a history line keeps every
/// other setting of its source, but retention and bookmark removal must
/// be able to delete it.
fn releasable(protection: BranchProtection) -> BranchProtection {
    let mut kept = BranchProtection::open();
    let flags: [(bool, fn(BranchProtection) -> BranchProtection); 6] = [
        (
            protection.forbids_direct_writes(),
            BranchProtection::forbid_direct_writes,
        ),
        (
            protection.requires_distinct_approver(),
            BranchProtection::require_distinct_approver,
        ),
        (
            protection.forbids_merge_as_source(),
            BranchProtection::forbid_merge_as_source,
        ),
        (
            protection.forbids_merge_into(),
            BranchProtection::forbid_merge_into,
        ),
        (
            protection.forbids_branch_from(),
            BranchProtection::forbid_branch_from,
        ),
        (
            protection.shares_workspace(),
            BranchProtection::share_workspace,
        ),
    ];
    for (set, apply) in flags {
        if set {
            kept = apply(kept);
        }
    }
    kept
}

/// `writes` as one delta's home writes: the last write of each key wins,
/// a deletion of an absent row is dropped, and keys are in order.
fn settled(home: &RowSpace, writes: Vec<LoggedWrite>) -> Result<Vec<LoggedWrite>, Error> {
    let mut last: BTreeMap<RowKey, LoggedWrite> = BTreeMap::new();
    for write in writes {
        last.insert(write.key, write);
    }
    let mut kept = Vec::with_capacity(last.len());
    for (key, write) in last {
        if write.after.is_some() || home.get(&key)?.is_some() {
            kept.push(write);
        }
    }
    Ok(kept)
}

impl Home {
    /// Forks a new branch at `from`'s head under `plan`, writing in the
    /// same delta the records `note` answers for the new branch and the
    /// head it forked at. A history line is its own lifecycle operation:
    /// no protection flag of its source refuses it.
    pub fn fork_noted(
        &self,
        from: BranchId,
        plan: ForkPlan,
        note: impl FnOnce(BranchId, CommitId) -> RecordWrites,
    ) -> Result<BranchId, Error> {
        let mut note = Some(note);
        let mut note = |branch, head| note.take().map(|note| note(branch, head));
        match plan.protection {
            ForkProtection::HistoryLine => {
                let pass = admit::<ForkHistoryLineOp>(&self.shared.admission)?;
                self.fork_with(&pass, from, plan, &mut note)
            }
            ForkProtection::Inherit | ForkProtection::Set(_) => {
                let pass = admit::<ForkOp>(&self.shared.admission)?;
                self.fork_with(&pass, from, plan, &mut note)
            }
        }
    }

    fn fork_with<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        from: BranchId,
        plan: ForkPlan,
        note: &mut dyn FnMut(BranchId, CommitId) -> Option<RecordWrites>,
    ) -> Result<BranchId, Error> {
        let mut forked = None;
        self.moved(pass, |root| {
            pass.clear(from, root.protection(from)?)?;
            let branch = BranchId::new(root.next_branch);
            let ceiling = match plan.protection {
                ForkProtection::HistoryLine => ForkGrantCeiling::inherit_all(),
                ForkProtection::Inherit | ForkProtection::Set(_) => plan.ceiling,
            };
            let mut home = fork_plane(&root.home_rows, from, branch, ceiling)?;
            let protection = match plan.protection {
                ForkProtection::Inherit => None,
                ForkProtection::Set(protection) => Some(protection),
                ForkProtection::HistoryLine => Some(releasable(root.protection(from)?)),
            };
            if let Some(protection) = protection {
                let row = (protection != BranchProtection::open())
                    .then(|| BranchSharingRow::of(protection).cell());
                home.push(LoggedWrite::authored(protection_key(branch), row));
            }
            let noted = note(branch, root.head(from)?.id).ok_or(Error::Poisoned)?;
            home.extend(noted.writes);
            forked = Some(branch);
            Ok(RootDelta::Fork {
                branch,
                from,
                durability: plan.durability,
                gesture_of: None,
                home: settled(&root.home_rows, home)?,
            })
        })?;
        forked.ok_or(Error::Poisoned)
    }

    /// Deletes `branch`, writing `note` in the same delta.
    pub fn delete_branch_noted(
        &self,
        branch: BranchId,
        note: RecordWrites,
    ) -> Result<Receipt, Error> {
        let pass = admit::<DeleteBranchOp>(&self.shared.admission)?;
        self.moved(&pass, |root| {
            deletable(root, branch)?;
            pass.clear(branch, root.protection(branch)?)?;
            Ok(RootDelta::Delete {
                branch,
                home: settled(&root.home_rows, note.writes.clone())?,
            })
        })
    }

    /// Writes `note` alone, in one durable delta.
    pub fn write_records(&self, note: RecordWrites) -> Result<Receipt, Error> {
        let pass = admit::<WriteRecordsOp>(&self.shared.admission)?;
        self.moved(&pass, |root| {
            Ok(RootDelta::Home {
                writes: settled(&root.home_rows, note.writes.clone())?,
                effects: Vec::new(),
            })
        })
    }

    /// The commit an undo of `branch` would rewind it to.
    pub fn undo_target(&self, branch: BranchId) -> Result<CommitId, Error> {
        Ok(super::git::undo_span(&*self.root()?, branch)?.1)
    }
}

/// Refuses deleting `branch` when it is main or a gesture is open over it;
/// its protection is the delete pass's own check.
fn deletable(root: &DbRoot, branch: BranchId) -> Result<(), Error> {
    if branch == crate::commit::MAIN {
        return Err(Error::MainBranch);
    }
    if let Some(open) = root.reference(branch)?.gesture {
        return Err(Error::GestureActive(open));
    }
    Ok(())
}
