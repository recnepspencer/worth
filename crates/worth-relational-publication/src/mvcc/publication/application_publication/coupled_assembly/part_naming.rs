//! A coupled part's naming plan travels with its commands. Every create
//! coordinate assembly rewrites in a part's batches (its scoped local keys, a
//! successor's chain keys and partitions, prefix-created endpoints) is
//! rewritten by the same closure in the part's plan, so each pending birth
//! still names the record its commands create. At completion the envelope's
//! plans compose into the one plan Relational's commit finalization validates
//! and mints, exactly as for a direct operation.
use crate::mvcc::publication::application_publication::custody;
use contracts::execution::request_stage::checkpoint;
use contracts::lineage::data::{CommitNamingPlan, PendingBirthTarget, PendingMergeTarget};
use contracts::symbols::data::client_key::ClientKey;
use contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use contracts::transactions::data::primitives::EntityReference;
use worth_execution::ExecutionRequest;
use worth_relational_contracts::internal_port as contracts;

/// Each pending create target the plan binds: births, split pieces and a
/// merge survivor created by this commit. Existing targets carry allocated
/// identities, which assembly never rewrites.
pub fn visit_targets_mut<E>(
    plan: &mut CommitNamingPlan,
    mut visit: impl FnMut(&mut PendingBirthTarget) -> Result<(), E>,
) -> Result<(), E> {
    for birth in &mut plan.pending_births {
        visit(&mut birth.target)?;
    }
    for split in &mut plan.pending_splits {
        for child in &mut split.children {
            visit(&mut child.target)?;
        }
    }
    for merge in &mut plan.pending_merges {
        if let PendingMergeTarget::Created(target) = &mut merge.target {
            visit(target)?;
        }
    }
    Ok(())
}

/// Each client key a target carries, in the order a create intent's own
/// visitor yields them: the created record's key, then created endpoints.
pub fn visit_client_keys_mut<E>(
    plan: &mut CommitNamingPlan,
    mut visit: impl FnMut(&mut ClientKey) -> Result<(), E>,
) -> Result<(), E> {
    visit_targets_mut(plan, |target| match target {
        PendingBirthTarget::CreatedEntity(created) => visit(&mut created.client_key),
        PendingBirthTarget::CreatedRelation(created) => {
            visit(&mut created.client_key)?;
            for endpoint in [&mut created.source, &mut created.target] {
                if let EntityReference::Created(endpoint) = endpoint {
                    visit(&mut endpoint.client_key)?;
                }
            }
            Ok(())
        }
    })
}

/// Every existing record the plan names: postures, split and merge parents,
/// an existing merge target, and `Existing` endpoints of created relation
/// targets (#119 `RetiredReference` and stale-identity guards).
/// O(plan size).
pub fn visit_all_record_refs(
    plan: &CommitNamingPlan,
    mut visit: impl FnMut(contracts::transactions::data::primitives::RecordRef),
) {
    use contracts::lineage::data::{LineagePostureClaim as Claim, LineageRecordTarget as Target};
    use contracts::transactions::data::primitives::RecordRef;
    let mut target = |record: &Target| {
        visit(match *record {
            Target::Entity(id) => RecordRef::Entity(id),
            Target::Relation(id) => RecordRef::Relation(id),
        })
    };
    for split in &plan.pending_splits {
        target(&split.parent_target);
    }
    for merge in &plan.pending_merges {
        for (parent, _) in &merge.parents {
            target(parent);
        }
        if let PendingMergeTarget::Existing(existing) = &merge.target {
            target(existing);
        }
    }
    for posture in &plan.postures {
        match posture {
            Claim::Create { target: record, .. }
            | Claim::Preserve { target: record, .. }
            | Claim::Retire { target: record, .. }
            | Claim::Restore { target: record, .. } => target(record),
            Claim::AdoptSplit { children, .. } => {
                for child in children {
                    target(&child.target);
                }
            }
            Claim::Split {
                parent_target,
                children,
                ..
            } => {
                target(parent_target);
                for child in children {
                    target(&child.target);
                }
            }
            Claim::Merge {
                parents,
                target: record,
                ..
            } => {
                for (parent, _) in parents {
                    target(parent);
                }
                target(record);
            }
        }
    }
    let merges = plan
        .pending_merges
        .iter()
        .filter_map(|merge| match &merge.target {
            PendingMergeTarget::Created(created) => Some(created),
            PendingMergeTarget::Existing(_) => None,
        });
    let births = plan
        .pending_births
        .iter()
        .map(|birth| &birth.target)
        .chain(
            plan.pending_splits
                .iter()
                .chain(&plan.pending_adopted_splits)
                .flat_map(|split| split.children.iter().map(|child| &child.target)),
        )
        .chain(merges);
    for birth in births {
        if let PendingBirthTarget::CreatedRelation(created) = birth {
            for endpoint in [&created.source, &created.target] {
                if let EntityReference::Existing(id) = endpoint {
                    target(&Target::Entity(*id));
                }
            }
        }
    }
}

/// Each endpoint reference of a created relation target.
pub fn visit_endpoints_mut<E>(
    plan: &mut CommitNamingPlan,
    mut visit: impl FnMut(&mut EntityReference) -> Result<(), E>,
) -> Result<(), E> {
    visit_targets_mut(plan, |target| match target {
        PendingBirthTarget::CreatedEntity(_) => Ok(()),
        PendingBirthTarget::CreatedRelation(created) => {
            visit(&mut created.source)?;
            visit(&mut created.target)
        }
    })
}

/// The envelope's one naming plan: the authored prefix's own plan, then each
/// later authored stage's, then each producer chain's latest round. Nothing is
/// merged or deduplicated; Relational's finalization judges the whole plan,
/// so a name two parts mint refuses `DuplicateBirth` and a schemed record no
/// part names refuses `MissingBirth`, with no effect committed. Group
/// partitions compose the same way: claims over one scheme join one changed
/// scope, so a member two parts both group refuses `OverlappingMember`.
/// `None` when no member declared a name.
pub fn compose(
    execution: &ExecutionRequest<'_, '_>,
    root: Option<&CommitNamingPlan>,
    parts: impl IntoIterator<Item = Option<CommitNamingPlan>>,
) -> Result<Option<CommitNamingPlan>, TransactionCommitError> {
    let mut composed: Option<CommitNamingPlan> = root.cloned();
    execution
        .run_native_with_checkpoint(|context| {
            for part in parts.into_iter().flatten() {
                let charge = part.pending_births.len()
                    + part.pending_splits.len()
                    + part.pending_merges.len()
                    + part.postures.len()
                    + part.groups.len();
                checkpoint(context, charge as u64 + 1).map_err(custody::execution_stop)?;
                let plan = composed.get_or_insert_with(CommitNamingPlan::default);
                append(&mut plan.pending_births, part.pending_births)?;
                append(&mut plan.pending_splits, part.pending_splits)?;
                append(&mut plan.pending_merges, part.pending_merges)?;
                append(&mut plan.postures, part.postures)?;
                append(&mut plan.groups, part.groups)?;
            }
            Ok::<_, TransactionCommitError>(())
        })
        .map_err(custody::execution_stop)?
        .0?;
    Ok(composed)
}

fn append<T>(into: &mut Vec<T>, from: Vec<T>) -> Result<(), TransactionCommitError> {
    into.try_reserve_exact(from.len()).map_err(|_| {
        custody::execution_stop(
            contracts::execution::denial_cause::RelationalExecutionDenialCause::AllocationFailed,
        )
    })?;
    into.extend(from);
    Ok(())
}

/// Whether the plans the envelope composes so far (`compose`'s root and
/// members) claim group scheme `scheme`: a partition or dissolve its commit
/// finalizes against the basis's groups.
pub fn claims_group_scheme<'p>(
    root: Option<&'p CommitNamingPlan>,
    members: impl IntoIterator<Item = Option<&'p CommitNamingPlan>>,
    scheme: &str,
) -> bool {
    root.into_iter()
        .chain(members.into_iter().flatten())
        .flat_map(|plan| &plan.groups)
        .any(|claim| claim.scheme.id().as_str() == scheme)
}
