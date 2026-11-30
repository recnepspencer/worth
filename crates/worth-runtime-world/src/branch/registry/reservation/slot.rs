//! Room for one more branch, admitted before its creation has an effect.
use super::super::{ProductBranchRegistryDenial, ProductBranchRegistryState};

pub(in crate::branch::registry) fn reserve_slot(
    state: &mut ProductBranchRegistryState,
) -> Result<(), ProductBranchRegistryDenial> {
    let occupied = state
        .entries
        .len()
        .checked_add(state.reserved_branches)
        .ok_or(ProductBranchRegistryDenial::CapacityExhausted)?;
    if state
        .maximum_branches
        .is_some_and(|maximum| occupied >= maximum)
    {
        return Err(ProductBranchRegistryDenial::CapacityExhausted);
    }
    let reserved = state
        .reserved_branches
        .checked_add(1)
        .ok_or(ProductBranchRegistryDenial::CapacityExhausted)?;
    state
        .entries
        .try_reserve(reserved)
        .map_err(|_| ProductBranchRegistryDenial::CapacityExhausted)?;
    state
        .lifecycles
        .try_reserve(reserved)
        .map_err(|_| ProductBranchRegistryDenial::CapacityExhausted)?;
    state.reserved_branches = reserved;
    Ok(())
}
