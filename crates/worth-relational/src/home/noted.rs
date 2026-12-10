//! Branch movements that carry global records in their own root delta: a
//! fork and the records naming it, a deletion and the records forgetting
//! it, land together or not at all, so a crash or a refusal never leaves a
//! branch its records do not describe, or a record naming a branch that is
//! gone. The records are edited against the root the movement publishes
//! onto ([`RecordEdit`]).

use worth_authz::BranchProtection;
use worth_id::{BranchId, CommitId};

use super::receipt::Receipt;
use super::record_edit::RecordEdit;
use super::Home;
use crate::commit::{DbRoot, RootDelta};
use crate::constraints::{fork_plane, protection_key, ForkGrantCeiling};
use crate::git::DurabilityPolicy;
use crate::lifecycle::{admit, DeleteBranchOp, ForkHistoryLineOp, ForkOp, GatePass, GatedOp};
use crate::rows::{BranchSharingRow, LoggedWrite};
use crate::Error;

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

/// A fork of `durability` with every branch grant and the protection of
/// its source.
impl From<DurabilityPolicy> for ForkPlan {
    fn from(durability: DurabilityPolicy) -> Self {
        Self {
            durability,
            ceiling: ForkGrantCeiling::inherit_all(),
            protection: ForkProtection::Inherit,
        }
    }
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

impl Home {
    /// Forks a new branch at `from`'s head under `plan` (a bare
    /// durability inherits every branch grant and the source's
    /// protection), writing in the same delta the records `note` answers
    /// for the new branch and the head it forked at ([`no_note`](super::no_note)
    /// writes none). The fork receives its protection and its branch
    /// grants, each allow clamped to the plan's ceiling, in its own delta;
    /// later changes to either branch's grants or protection, and any undo
    /// of either, never reach the other. A history line is its own
    /// lifecycle operation: no protection flag of its source refuses it.
    pub fn fork<E: From<Error>>(
        &self,
        from: BranchId,
        plan: impl Into<ForkPlan>,
        note: impl FnOnce(&mut RecordEdit<'_>, BranchId, CommitId) -> Result<(), E>,
    ) -> Result<BranchId, E> {
        let plan = plan.into();
        match plan.protection {
            ForkProtection::HistoryLine => {
                let pass = admit::<ForkHistoryLineOp>(&self.shared.admission)?;
                self.fork_with(&pass, from, plan, note)
            }
            ForkProtection::Inherit | ForkProtection::Set(_) => {
                let pass = admit::<ForkOp>(&self.shared.admission)?;
                self.fork_with(&pass, from, plan, note)
            }
        }
    }

    fn fork_with<Op: GatedOp, E: From<Error>>(
        &self,
        pass: &GatePass<Op>,
        from: BranchId,
        plan: ForkPlan,
        note: impl FnOnce(&mut RecordEdit<'_>, BranchId, CommitId) -> Result<(), E>,
    ) -> Result<BranchId, E> {
        let mut forked = None;
        self.moved_with(pass, &[from], |root| {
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
            let mut records = RecordEdit::over(&root.home_rows);
            note(&mut records, branch, root.head(from)?.id)?;
            forked = Some(branch);
            Ok::<_, E>(RootDelta::Fork {
                branch,
                from,
                durability: plan.durability,
                gesture_of: None,
                home: records.settled(home)?,
            })
        })?;
        Ok(forked.ok_or(Error::Poisoned)?)
    }

    /// Deletes `branch`, writing the records `note` edits in the same
    /// delta.
    pub fn delete_branch<E: From<Error>>(
        &self,
        branch: BranchId,
        note: impl FnOnce(&mut RecordEdit<'_>) -> Result<(), E>,
    ) -> Result<Receipt, E> {
        let pass = admit::<DeleteBranchOp>(&self.shared.admission)?;
        let mut branches = vec![branch];
        branches.extend(self.root()?.reference(branch)?.gesture_of);
        let receipt = self.moved_with(&pass, &branches, |root| {
            deletable(root, branch)?;
            pass.clear(branch, root.protection(branch)?)?;
            let mut records = RecordEdit::over(&root.home_rows);
            note(&mut records)?;
            Ok::<_, E>(RootDelta::Delete {
                branch,
                home: records.settled(Vec::new())?,
            })
        })?;
        self.shared.lanes.retire(branch);
        Ok(receipt)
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
