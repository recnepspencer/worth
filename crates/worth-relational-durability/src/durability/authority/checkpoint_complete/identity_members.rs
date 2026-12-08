//! `CHK24` record-identity pages of one complete capture.
//!
//! An allocator unchanged since it reopened carries its checkpoint pages:
//! as carried members when the destination already holds them, otherwise
//! by copying their exact bytes. A changed allocator encodes new pages.
use super::permanent_members::PermanentMembers;
use crate::durability::data::*;
use contracts::durability::data::native_checkpoint_capture_denial::{
    array_capture_stop, capture_stop, RelationalNativeCheckpointCaptureDenial as Denial,
};
use worth_execution::{
    ExecutionImmutableBytes, ExecutionOrderedMap, ExecutionRequest, ExecutionRequestArrayBuilder,
};
use worth_relational_contracts::internal_port as contracts;
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableMemberLocator;
use worth_relational_storage::internal_port::runtime::state::subsystems::record_identity::paged_base::FrozenRecordIdentity;
use worth_relational_storage::internal_port::storage::data::record_identity_pages::{
    encode_record_identity, PagedRecordIdentity,
};

pub(super) fn capture(
    identity: &FrozenRecordIdentity,
    destination: &[RelationalDurableMemberLocator],
    members: &mut PermanentMembers<'_, '_, '_, '_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<PagedRecordIdentity, Denial> {
    match identity {
        FrozenRecordIdentity::Resident(state) => {
            let paged = encode_record_identity(state, members).map_err(|cause| {
                capture_stop(
                    DurabilityError::new(
                        RecoveryFailureClass::CorruptCheckpoint,
                        format!("record identity directory: {cause:?}"),
                    )
                    .into(),
                )
            });
            members.page_result(paged)
        }
        FrozenRecordIdentity::Carried(base) => {
            let mut held = ExecutionOrderedMap::default();
            for locator in destination {
                held.insert_cloned_native_for_request(locator, &(), *request)
                    .map_err(|cause| {
                        capture_stop(contracts::durability::data::recovery_stop::map_stop(cause))
                    })?;
            }
            for &locator in &base.paged().pages {
                contracts::execution::request_custody::check_request(request)
                    .map_err(Denial::Request)?;
                if members.contains(&locator) {
                    continue;
                }
                let member = if held.contains_key(&locator) {
                    RelationalCheckpointMember::Carried { locator }
                } else {
                    let bytes = base.page_bytes(locator).map_err(|cause| {
                        capture_stop(
                            DurabilityError::new(
                                RecoveryFailureClass::ColdStorageUnavailable,
                                format!("record identity page unavailable: {cause:?}"),
                            )
                            .into(),
                        )
                    })?;
                    RelationalCheckpointMember::New {
                        locator,
                        bytes: request_bytes(&bytes, request)?,
                    }
                };
                members.record(member)?;
            }
            Ok(base.paged().clone())
        }
    }
}

fn request_bytes(
    bytes: &[u8],
    request: &ExecutionRequest<'_, '_>,
) -> Result<ExecutionImmutableBytes, Denial> {
    let mut buffer = ExecutionRequestArrayBuilder::allocate(*request, bytes.len())
        .map_err(array_capture_stop)?;
    buffer
        .extend_from_slice(bytes)
        .map_err(array_capture_stop)?;
    buffer.seal_immutable_bytes().map_err(array_capture_stop)
}
