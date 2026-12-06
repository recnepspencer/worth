//! Harness helpers that must exercise production-owned capabilities through
//! public lifecycle facades.

pub use super::fixtures::{
    require_native_store_aspect_fixture, AllocationSentinel, AspectDerivedSegmentReference,
    LargeRecordStreamPressure, LargeStorePressureClass, LargeStorePressureFixture,
    MemoryPressureDriverInput, NativeAspectPhysicalReferenceDenial, NativeStoreAspectFixture,
    StoreHostileReadmissionJsonFixture, StoreHostileReadmissionJsonFixtureBoundaryOutcome,
    StoreHostileReadmissionJsonFixtureBoundaryWitness, StoreJsonFixtureBoundaryDenial,
    StoreTerminalProjectionJsonFixture, StoreTerminalProjectionJsonFixtureBoundaryOutcome,
    StoreTerminalProjectionJsonFixtureBoundaryWitness,
};
#[cfg(feature = "layout-fixtures")]
pub use super::layout::*;
#[cfg(feature = "physical-isolation-fixtures")]
pub use super::physical_isolation::*;
#[cfg(feature = "physical-residency-fixtures")]
pub use super::physical_residency::*;
#[cfg(feature = "physical-isolation-fixtures")]
pub use super::recovery::*;
