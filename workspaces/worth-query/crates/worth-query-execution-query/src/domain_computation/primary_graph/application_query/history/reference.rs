//! Blinds runtime history references before they cross a disclosure boundary.

use std::{
    hash::{BuildHasher, RandomState},
    sync::LazyLock,
};
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_query::HistoryRefValue;
use worth_runtime_world::facade::{CompositeCommitIdentity, RuntimeWorldHistoryCustodyPort};

use super::WorthQueryApplicationHistoryDenial as Denial;

/// The value a commit is disclosed as. It names the commit without revealing
/// its coordinates and confers no permission.
pub fn occurrence_reference(
    history: &RuntimeWorldHistoryCustodyPort,
    request: &ExecutionRequest<'_, '_>,
    commit: &CompositeCommitIdentity,
) -> Result<HistoryRefValue, Denial> {
    let reference = history
        .blind_history_occurrence(request, commit)
        .map_err(|cause| Denial::OccurrenceReference(Box::new(cause)))?;
    Ok(match reference {
        Some(bytes) => HistoryRefValue::from_opaque_bytes(bytes),
        None => blind_reference(
            b"memory-occurrence",
            [commit.owner_identity().get(), commit.ordinal()],
        ),
    })
}

pub(super) fn blind_reference(domain: &[u8], coordinates: [u64; 2]) -> HistoryRefValue {
    // These positions live in one process. Independent random hash keys keep
    // small ordinal domains opaque. The references confer no read permission.
    static BLINDS: LazyLock<[RandomState; 4]> =
        LazyLock::new(|| std::array::from_fn(|_| RandomState::new()));
    let mut bytes = [0; 32];
    for (chunk, (index, blind)) in bytes.chunks_exact_mut(8).zip(BLINDS.iter().enumerate()) {
        chunk.copy_from_slice(&blind.hash_one((domain, coordinates, index)).to_le_bytes());
    }
    HistoryRefValue::from_opaque_bytes(bytes)
}
