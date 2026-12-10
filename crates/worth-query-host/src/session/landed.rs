//! The rows a merge would land, as the previewing principal may observe
//! them: the merge runs on a scratch, memory-only fork of the target that
//! never outlives the preview, and its result is diffed against the
//! target head through the principal's own view, so a hidden row neither
//! appears nor counts.

use worth_authz::BranchProtection;
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{
    DurabilityPolicy, ForkGrantCeiling, ForkPlan, ForkProtection, MergeOptions, Resolutions,
};

use super::changes::{changes_between, RowChange};
use crate::home::Core;
use crate::Error;

/// The rows merging `source` into `target` under `resolutions` would
/// change, as `principal` may observe them; `None` while a conflict is
/// unresolved, so the merge would not land.
pub(super) fn landed_rows(
    core: &Core,
    principal: EntityId,
    (target, source): (BranchId, BranchId),
    resolutions: &Resolutions,
) -> Result<Option<Vec<RowChange>>, Error> {
    let plan = ForkPlan {
        durability: DurabilityPolicy::MemoryOnly,
        ceiling: ForkGrantCeiling::inherit_all(),
        protection: ForkProtection::Set(BranchProtection::open()),
    };
    let mut base = None;
    let scratch = core.rel.fork(target, plan, |_, _, head| {
        base = Some(head);
        Ok::<(), worth_relational::Error>(())
    })?;
    let landed = base
        .ok_or(worth_relational::Error::Poisoned.into())
        .and_then(|base| merged(core, principal, (scratch, source), resolutions, base));
    core.rel
        .delete_branch(scratch, |_| Ok::<(), worth_relational::Error>(()))?;
    landed
}

fn merged(
    core: &Core,
    principal: EntityId,
    (scratch, source): (BranchId, BranchId),
    resolutions: &Resolutions,
    base: CommitId,
) -> Result<Option<Vec<RowChange>>, Error> {
    let options = MergeOptions {
        resolutions: resolutions.clone(),
        expected: None,
        actor: None,
        approver: None,
    };
    match core.rel.merge_branch(scratch, source, &options, None) {
        Ok(_) => {}
        Err(worth_relational::Error::MergeConflicts { .. }) => return Ok(None),
        Err(other) => return Err(other.into()),
    }
    let view = core.rel.view(scratch, principal, None)?;
    Ok(Some(
        changes_between(core, &view, base, usize::MAX)?.unwrap_or_default(),
    ))
}
