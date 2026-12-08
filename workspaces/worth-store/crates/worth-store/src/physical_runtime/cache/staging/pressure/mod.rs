mod admission;
mod runtime_denial;

pub(crate) use admission::PhysicalResidencyLimitsBuilder;
pub(in crate::physical_runtime::cache::staging) use runtime_denial::PhysicalResidencyPressureDemand;
pub(crate) use runtime_denial::{PhysicalResidencyPressureDenial, ResidencyLimitAuthority};
