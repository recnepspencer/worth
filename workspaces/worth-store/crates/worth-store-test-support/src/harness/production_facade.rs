//! Harness helpers that must exercise production-owned capabilities through
//! public lifecycle facades.

pub use super::fixtures::{
    require_native_store_aspect_fixture, AllocationSentinel, LargeRecordStreamPressure,
    LargeStorePressureClass, LargeStorePressureFixture, MemoryPressureDriverInput,
    NativeStoreAspectFixture, StoreHostileReadmissionJsonFixture,
    StoreHostileReadmissionJsonFixtureBoundaryOutcome,
    StoreHostileReadmissionJsonFixtureBoundaryWitness, StoreJsonFixtureBoundaryDenial,
    StoreTerminalProjectionJsonFixture, StoreTerminalProjectionJsonFixtureBoundaryOutcome,
    StoreTerminalProjectionJsonFixtureBoundaryWitness,
};
#[cfg(feature = "physical-residency-fixtures")]
pub use super::physical_residency::*;
#[cfg(feature = "physical-isolation-fixtures")]
pub use super::recovery::*;
