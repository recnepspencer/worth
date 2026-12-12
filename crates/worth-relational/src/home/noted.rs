//! Branch movements that carry global records in their own root delta: a
//! fork and the records naming it, a deletion and the records forgetting
//! it, land together or not at all, so a crash or a refusal never leaves a
//! branch its records do not describe, or a record naming a branch that is
//! gone. The records are edited against the root the movement publishes
//! onto ([`RecordEdit`]).

use worth_authz::{Ability, Audience, BranchOperation, BranchProtection, ProtectionRule};
use worth_id::{BranchId, CommitId, EntityId};

use super::receipt::Receipt;
use super::record_edit::RecordEdit;
use super::Home;
use crate::commit::{DbRoot, RootDelta};
use crate::constraints::{fork_plane, protection_key, ForkGrantCeiling};
use crate::git::DurabilityPolicy;
use crate::lifecycle::{admit, DeleteBranchOp, ForkHistoryLineOp, ForkOp, GatePass, GatedOp};
use crate::rows::{BranchSharingRow, LoggedWrite};
use crate::view::require_branch_right;
use crate::Error;

/// The protection a fork is born with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ForkProtection {
    /// Its source's protection; refused when the source forbids branching.
    Inherit,
    /// `protection`, whatever its source's; refused when the source forbids
    /// branching.
    Set(BranchProtection),
    /// Durable environment bound to the reader captured at admission.
    Environment(BranchProtection, crate::Reader),
    /// An inert one-commit proposal reverting the named mainline merge.
    UndoMerge(BranchProtection, crate::Reader, CommitId),
    /// A line of the source's own history: every branch grant and the
    /// source's protection, its governing policy included, except
    /// `forbid_delete` (retention and bookmark removal must be able to
    /// delete it), unclamped. It copies nothing the source does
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
    /// The principal forking, who must hold fork on the source as the
    /// root the fork publishes onto holds it; `None` for a fork no
    /// principal makes.
    pub by: Option<EntityId>,
}

/// A fork of `durability` with every branch grant and the protection of
/// its source, made by no principal.
impl From<DurabilityPolicy> for ForkPlan {
    fn from(durability: DurabilityPolicy) -> Self {
        Self {
            durability,
            ceiling: ForkGrantCeiling::inherit_all(),
            protection: ForkProtection::Inherit,
            by: None,
        }
    }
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
    /// A plan made [`by`](ForkPlan::by) a principal is refused unless it
    /// holds fork on the source as the root the fork publishes onto holds
    /// it, so no revocation slips between a front door's check and the
    /// fork. On an inert source the note can only name this new branch
    /// or register its history entry.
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
            ForkProtection::Inherit
            | ForkProtection::Set(_)
            | ForkProtection::Environment(..)
            | ForkProtection::UndoMerge(..) => {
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
        let rollback = match plan.protection {
            ForkProtection::UndoMerge(_, reader, merged) => {
                Some(self.rollback_for(from, reader, merged)?)
            }
            ForkProtection::Inherit
            | ForkProtection::Set(_)
            | ForkProtection::Environment(..)
            | ForkProtection::HistoryLine => None,
        };
        let mut forked = None;
        self.moved_with(pass, &[from], |root| {
            pass.clear(from, root.protection(from)?)?;
            if let ForkProtection::Environment(_, reader)
            | ForkProtection::UndoMerge(_, reader, _) = plan.protection
            {
                if let Some(binding) = rollback {
                    binding.check_base(root.reference(from)?)?;
                    self.require_history(root, from, reader)?;
                    super::replay::custody_admits(
                        root,
                        root.graph.get(binding.merged)?.as_ref(),
                        true,
                    )?;
                }
                if plan.by != Some(reader.principal())
                    || plan.durability != DurabilityPolicy::PowerLossDurable
                {
                    return Err(Error::Schema("environment fork binding").into());
                }
                require_branch_right(
                    root,
                    &self.shared.schema,
                    Some(reader.on(from, self.now()?)),
                    Ability::Fork,
                )?;
            } else {
                self.require_right(root, (from, plan.by), Ability::Fork)?;
            }
            let branch = BranchId::new(root.next_branch);
            if let ForkProtection::UndoMerge(protection, ..) = plan.protection {
                // An interrupted fork must be discardable under its own policy.
                for operation in [
                    BranchOperation::Delete,
                    BranchOperation::DirectWrite,
                    BranchOperation::MergeAsSource,
                ] {
                    protection.require(operation, branch).map_err(Error::from)?;
                }
            }
            let ceiling = match plan.protection {
                ForkProtection::HistoryLine => ForkGrantCeiling::inherit_all(),
                ForkProtection::Inherit
                | ForkProtection::Set(_)
                | ForkProtection::Environment(..)
                | ForkProtection::UndoMerge(..) => plan.ceiling,
            };
            let mut home = fork_plane(&root.home_rows, from, branch)?;
            let protection = match plan.protection {
                ForkProtection::Inherit => None,
                ForkProtection::Set(protection)
                | ForkProtection::Environment(protection, _)
                | ForkProtection::UndoMerge(protection, _, _) => Some(protection),
                ForkProtection::HistoryLine => Some(
                    root.protection(from)?
                        .without(ProtectionRule::Forbid(BranchOperation::Delete)),
                ),
            };
            if let Some(protection) = protection {
                let row = (protection != BranchProtection::open())
                    .then(|| BranchSharingRow::of(protection).cell());
                home.push(LoggedWrite::authored(protection_key(branch), row));
            }
            let mut records = RecordEdit::over(&root.home_rows);
            note(&mut records, branch, root.head(from)?.id)?;
            if !root.reference(from)?.is_live() {
                records.check_lifecycle(
                    branch,
                    true,
                    plan.protection == ForkProtection::HistoryLine && plan.by.is_none(),
                )?;
            }
            forked = Some(branch);
            Ok::<_, E>(RootDelta::Fork {
                branch,
                from,
                durability: plan.durability,
                gesture_of: None,
                rollback,
                live: false,
                ceiling: ceiling.masks(),
                home: records.settled(home)?,
            })
        })?;
        Ok(forked.ok_or(Error::Poisoned)?)
    }

    /// Deletes `branch`, writing the records `note` edits in the same
    /// delta. Bound to a principal by `by`, it is refused unless that
    /// principal holds delete on the branch as the root the deletion
    /// publishes onto holds it. Notes may only retire this branch's name
    /// or its history entry and the matching index.
    pub fn delete_branch<E: From<Error>>(
        &self,
        branch: BranchId,
        by: Option<EntityId>,
        note: impl FnOnce(&mut RecordEdit<'_>) -> Result<(), E>,
    ) -> Result<Receipt, E> {
        self.delete_with(branch, by, None, note)
    }

    /// On preparation failure the fork owner can release only this exact
    /// incomplete reference. A completed or replaced proposal never qualifies.
    pub(super) fn delete_with<E: From<Error>>(
        &self,
        branch: BranchId,
        by: Option<EntityId>,
        cancelling: Option<crate::git::Rollback>,
        note: impl FnOnce(&mut RecordEdit<'_>) -> Result<(), E>,
    ) -> Result<Receipt, E> {
        let pass = admit::<DeleteBranchOp>(&self.shared.admission)?;
        let mut branches = vec![branch];
        branches.extend(self.root()?.reference(branch)?.gesture_of);
        self.moved_with(&pass, &branches, |root| {
            deletable(root, branch)?;
            pass.clear(branch, root.protection(branch)?)?;
            if let Some(undo) = cancelling {
                if undo.state != crate::git::RollbackState::Incomplete
                    || by != Some(undo.author)
                    || root.reference(branch)?.rollback != Some(undo)
                {
                    return Err(Error::MergePlanChanged.into());
                }
            } else {
                self.require_right(root, (branch, by), Ability::Delete)?;
            }
            let mut records = RecordEdit::over(&root.home_rows);
            note(&mut records)?;
            records.check_lifecycle(branch, false, by.is_none())?;
            Ok::<_, E>(RootDelta::Delete {
                branch,
                home: records.settled(Vec::new())?,
            })
        })
    }

    /// Refuses `by`, when a principal is bound, unless it holds `ability`
    /// on `branch` as `root`, the root a movement publishes onto, holds it
    /// now.
    pub(super) fn require_right(
        &self,
        root: &DbRoot,
        (branch, by): (BranchId, Option<EntityId>),
        ability: Ability,
    ) -> Result<(), Error> {
        let actor = match by {
            Some(by) => Some(Audience::new(by, branch, self.now()?)),
            None => None,
        };
        require_branch_right(root, &self.shared.schema, actor, ability)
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
