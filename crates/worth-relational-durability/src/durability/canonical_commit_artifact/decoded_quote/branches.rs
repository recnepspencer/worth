//! Exact descriptive branch axes own names and parent vectors, never roots.
use super::*;

pub(super) fn descriptor(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = shared_root::<
        worth_relational_contracts::internal_port::history::data::coordinates::BranchId,
    >()?;
    value.fields(request, |field, value| {
        add(
            &mut bytes,
            match field {
                "branch_id" => text(value, request)?,
                "reference" => observation(value, request)?,
                _ => OwnerAllocation::default(),
            },
        )
    })?;
    Ok(bytes)
}
pub(super) fn cell(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        add(
            &mut bytes,
            match field {
                "branch_id" => text(value, request)?,
                "observation" => observation(value, request)?,
                "fork_provenance" => optional(value, |value| observation(value, request))?,
                "fork_source_branch_id" => optional(value, |value| text(value, request))?,
                _ => OwnerAllocation::default(),
            },
        )
    })?;
    Ok(bytes)
}
fn observation(
    value: BorrowedPayload<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<OwnerAllocation, Refusal> {
    let mut bytes = OwnerAllocation::default();
    value.fields(request, |field, value| {
        if field == "branch_id" {
            add(&mut bytes, text(value, request)?)?;
        }
        if field == "target" && value.is_map() {
            value.fields(request, |variant, value| {
                if variant == "Basis" {
                    value.fields(request, |field, value| {
                        if field == "parent_commit_ids" {
                            add(
                                &mut bytes,
                                vector::<u64>(value, request, |_| Ok(OwnerAllocation::default()))?,
                            )?;
                        }
                        Ok(())
                    })?;
                }
                Ok(())
            })?;
        }
        Ok(())
    })?;
    Ok(bytes)
}
