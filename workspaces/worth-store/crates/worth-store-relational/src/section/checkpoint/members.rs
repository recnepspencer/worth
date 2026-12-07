//! Request-funded opaque physical transport, preserving canonical locator order.
//!
//! New members leave as shared handles on the checkpoint's own byte custody:
//! no member byte is copied here. Members the previous value holds are
//! carried, and members a staging session already made durable are adopted:
//! neither is written again. The transport bills what it adds: its member
//! table, and only those payload bytes no owner has funded yet. A member the
//! capture placed through a staging session is adopted from that session.
use super::staging::StagedCheckpointMember;
use super::{RelationalCheckpointStaging, RelationalSectionCheckpointDenial as Denial};
use worth_execution::{
    ExecutionImmutableBytes, ExecutionMemoryReservation, ExecutionOrderedMap, ExecutionRequest,
};
use worth_relational::facade::durability::{
    RelationalCheckpointMember, RelationalDurableMemberLocator as Key, RelationalNativeCheckpoint,
};
use worth_store::physical_runtime::{
    AnchoredRecordMember, AnchoredRecordMemberLocator, AnchoredRecords,
};

/// The chunks a checkpoint staging session made durable, by content.
pub(super) type StagedChunks = std::collections::BTreeMap<Key, StagedCheckpointMember>;

#[derive(Clone, Copy)]
enum TransportMember {
    Carried(AnchoredRecordMemberLocator),
    /// Durable through this checkpoint's staging session; adopted as staged.
    Staged,
    New(usize),
}
pub(super) type Transport = (
    Vec<AnchoredRecordMember>,
    Option<ExecutionMemoryReservation>,
);
fn allocation(cause: worth_execution::ExecutionOrderedMapDenial) -> Denial {
    Denial::MemberSelection(crate::RelationalStoreMemberSelectionDenial::Allocation(
        cause,
    ))
}
pub(super) fn prepare(
    checkpoint: &RelationalNativeCheckpoint,
    retained: &crate::cold_source::RetainedMemberPublication,
    previous: &[AnchoredRecordMemberLocator],
    staged: &StagedChunks,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<Transport, Denial> {
    transport(
        checkpoint.members(),
        checkpoint.isolated_members(),
        retained.member_locators(),
        (previous, staged),
        execution,
    )
}

pub(super) fn prepare_staging(
    checkpoint: &RelationalNativeCheckpoint,
    retained: &crate::cold_source::RetainedMemberPublication,
    previous: &[AnchoredRecordMemberLocator],
    (staging, records): (&mut RelationalCheckpointStaging, &AnchoredRecords<'_>),
    minimum_bytes: u64,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<Transport, Denial> {
    let members = checkpoint.members();
    let isolated = checkpoint.isolated_members();
    let plan = plan(
        members,
        retained.member_locators(),
        (previous, staging.chunks()),
        execution,
    )?;
    for (key, member) in plan.iter() {
        if let TransportMember::New(index) = member
            && key.length >= minimum_bytes
            && isolated.binary_search(key).is_err()
        {
            execution.consult().map_err(Denial::Execution)?;
            let (_, bytes) = new_member(members, *index)?;
            staging
                .stage_member(records, *key, bytes.clone(), None)
                .map_err(Denial::Staging)?;
        }
    }
    retain_transport(&plan, members, isolated, staging.chunks(), execution)
}

/// Plans the canonical member order, admits its bill, then emits each member.
fn transport(
    members: &[RelationalCheckpointMember],
    isolated: &[Key],
    retained: impl Iterator<Item = Key>,
    (previous, staged): (&[AnchoredRecordMemberLocator], &StagedChunks),
    execution: &ExecutionRequest<'_, '_>,
) -> Result<Transport, Denial> {
    let plan = plan(members, retained, (previous, staged), execution)?;
    retain_transport(&plan, members, isolated, staged, execution)
}

fn retain_transport(
    plan: &ExecutionOrderedMap<Key, TransportMember>,
    members: &[RelationalCheckpointMember],
    isolated: &[Key],
    staged: &StagedChunks,
    execution: &ExecutionRequest<'_, '_>,
) -> Result<Transport, Denial> {
    let memory = execution
        .reserve_retained_memory(bill(plan, members)?)
        .map_err(Denial::Execution)?;
    let mut result = Vec::new();
    result
        .try_reserve_exact(plan.len())
        .map_err(Denial::Allocation)?;
    for (key, member) in plan.iter() {
        execution.consult().map_err(Denial::Execution)?;
        result.push(match member {
            TransportMember::Carried(locator) => {
                AnchoredRecordMember::Carried { locator: *locator }
            }
            TransportMember::Staged | TransportMember::New(_) if staged.contains_key(key) => {
                AnchoredRecordMember::Staged {
                    member: staged
                        .get(key)
                        .and_then(StagedCheckpointMember::transport)
                        .ok_or(Denial::MissingStagedMember)?
                        .clone(),
                }
            }
            TransportMember::New(index) => {
                let (locator, bytes) = new_member(members, *index)?;
                let (key, bytes) = (locator.sha256, bytes.clone());
                if isolated.binary_search(&locator).is_ok() {
                    AnchoredRecordMember::SharedIsolated { key, bytes }
                } else {
                    AnchoredRecordMember::Shared { key, bytes }
                }
            }
            TransportMember::Staged => return Err(Denial::MissingStagedMember),
        });
    }
    Ok((result, memory))
}

/// Every member of the next value in locator order: carried where the
/// previous value already holds it, adopted where this checkpoint's staging
/// session holds it, new otherwise.
fn plan(
    members: &[RelationalCheckpointMember],
    retained: impl Iterator<Item = Key>,
    (previous, staged): (&[AnchoredRecordMemberLocator], &StagedChunks),
    execution: &ExecutionRequest<'_, '_>,
) -> Result<ExecutionOrderedMap<Key, TransportMember>, Denial> {
    let mut old = ExecutionOrderedMap::default();
    for member in previous {
        old.insert_cloned_native_for_request(
            &Key {
                sha256: member.sha256(),
                length: member.length(),
            },
            member,
            *execution,
        )
        .map_err(allocation)?;
    }
    let mut plan = ExecutionOrderedMap::default();
    for (index, member) in members.iter().enumerate() {
        let key = member.locator();
        let placed = if let Some(original) = old.get(&key) {
            TransportMember::Carried(*original)
        } else if staged.contains_key(&key) {
            TransportMember::Staged
        } else {
            match member {
                RelationalCheckpointMember::New { .. } => TransportMember::New(index),
                RelationalCheckpointMember::Carried { .. } => {
                    return Err(Denial::MissingCarriedMember)
                }
                RelationalCheckpointMember::Placed { .. } => {
                    return Err(Denial::MissingStagedMember)
                }
            }
        };
        plan.insert_cloned_native_for_request(&key, &placed, *execution)
            .map_err(allocation)?;
    }
    for key in retained {
        execution.consult().map_err(Denial::Execution)?;
        if !plan.contains_key(&key) {
            let placed = match old.get(&key) {
                Some(original) => TransportMember::Carried(*original),
                None if staged.contains_key(&key) => TransportMember::Staged,
                None => return Err(Denial::MissingCarriedMember),
            };
            plan.insert_cloned_native_for_request(&key, &placed, *execution)
                .map_err(allocation)?;
        }
    }
    Ok(plan)
}

/// The member table and any unfunded payload still owned by the capture.
/// New members staged during transport preparation still have their capture
/// backing. Streaming producers report placed members without that backing.
fn bill(
    plan: &ExecutionOrderedMap<Key, TransportMember>,
    members: &[RelationalCheckpointMember],
) -> Result<u64, Denial> {
    let table = std::alloc::Layout::array::<AnchoredRecordMember>(plan.len())
        .map_err(|_| Denial::SizeLimit)?
        .size() as u64;
    plan.values().try_fold(table, |total, member| match member {
        TransportMember::Carried(_) | TransportMember::Staged => Ok(total),
        TransportMember::New(index) => total
            .checked_add(unfunded_payload(new_member(members, *index)?.1))
            .ok_or(Denial::SizeLimit),
    })
}

/// Payload bytes a shared handle keeps alive that no owner has billed.
fn unfunded_payload(bytes: &ExecutionImmutableBytes) -> u64 {
    (bytes.len() as u64).saturating_sub(bytes.charged_payload_bytes().unwrap_or(0))
}

fn new_member(
    members: &[RelationalCheckpointMember],
    index: usize,
) -> Result<(Key, &ExecutionImmutableBytes), Denial> {
    match &members[index] {
        RelationalCheckpointMember::New { locator, bytes } => Ok((*locator, bytes)),
        RelationalCheckpointMember::Carried { .. } | RelationalCheckpointMember::Placed { .. } => {
            Err(Denial::MissingCarriedMember)
        }
    }
}

#[cfg(test)]
mod tests;
