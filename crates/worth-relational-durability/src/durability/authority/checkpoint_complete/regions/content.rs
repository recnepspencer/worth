//! Original component content owns its roster and member backing before growth.
use super::PermanentMembers;
use crate::durability::data::{
    RelationalCheckpointContent, RelationalNativeCheckpointCaptureDenial,
};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest, ExecutionRequestArrayBuilder};
use worth_relational_contracts::internal_port::content::denial::RelationalContentDenial as Denial;
use worth_relational_contracts::internal_port::durability::data::native_checkpoint_capture_denial::array_capture_stop;
use worth_relational_storage::internal_port::content::directory::ContentDirectory;
use worth_relational_storage::internal_port::storage::data::member_frame;

pub(super) fn capture(
    request: &ExecutionRequest<'_, '_>,
    directory: &ContentDirectory,
    members: &mut PermanentMembers<'_, '_, '_, '_>,
) -> Result<
    (
        Vec<RelationalCheckpointContent>,
        Option<ExecutionMemoryReservation>,
    ),
    RelationalNativeCheckpointCaptureDenial,
> {
    let mut count = 0usize;
    directory.visit_frames(request, &mut |_| {
        count = count.checked_add(1).ok_or(Denial::ArithmeticOverflow)?;
        Ok::<(), Denial>(())
    })?;
    let bytes = std::alloc::Layout::array::<RelationalCheckpointContent>(count)
        .map_err(|_| Denial::ArithmeticOverflow)?
        .size();
    let memory = request
        .reserve_retained_memory(bytes as u64)
        .map_err(|cause| RelationalNativeCheckpointCaptureDenial::Request(cause.into()))?;
    let mut rows = Vec::with_capacity(count);
    directory.visit_frames(request, &mut |frame| {
        if rows.len() == count {
            return Err(Denial::EncodingInconsistency.into());
        }
        let locator = member_frame::locator_for_request(request, frame.bytes())
            .map_err(RelationalNativeCheckpointCaptureDenial::Request)?;
        if !members.contains(&locator) {
            let mut bytes =
                ExecutionRequestArrayBuilder::<u8>::allocate(*request, frame.bytes().len())
                    .map_err(array_capture_stop)?;
            for chunk in frame.bytes().chunks(4096) {
                worth_relational_storage::internal_port::content::charge_bytes(
                    request,
                    chunk.len(),
                )?;
                bytes.extend_from_slice(chunk).map_err(array_capture_stop)?;
            }
            let bytes = bytes
                .seal()
                .map_err(array_capture_stop)?
                .into_immutable_bytes();
            members.emit(locator, bytes)?;
        }
        rows.push(RelationalCheckpointContent {
            identity: frame.identity(),
            member: locator,
        });
        Ok::<(), RelationalNativeCheckpointCaptureDenial>(())
    })?;
    if rows.len() != count {
        return Err(Denial::EncodingInconsistency.into());
    }
    Ok((rows, memory))
}
