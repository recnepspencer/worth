//! The references already reinstalled, by their recorded coordinates.
use super::{Denial, Observations};
use worth_execution::ExecutionOrderedMap;

pub(super) fn find<'a>(
    map: &'a Observations,
    head: &crate::durability::DurableWorldHead,
) -> Result<&'a crate::branch::ProductBranchObservation, Denial> {
    let observed = map
        .get(&(head.incarnation, head.generation))
        .ok_or(Denial::MissingPredecessor)?;
    if observed.owner_identity().durable() != Some(head.branch.owner())
        || observed.branch_identity().name().as_str() != head.branch.name()
        || observed.selected_commit().ordinal() != head.commit.ordinal()
    {
        return Err(Denial::BranchLineage);
    }
    Ok(observed)
}

pub(super) fn insert<K: Ord + Clone, V: Clone>(
    map: &mut ExecutionOrderedMap<K, V>,
    key: &K,
    value: &V,
    request: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    map.insert_cloned_native_for_request(key, value, *request)
        .map_err(|cause| {
            Denial::Medium(crate::durability::WorldDurableMediumDenial::Ordered(cause))
        })
}
