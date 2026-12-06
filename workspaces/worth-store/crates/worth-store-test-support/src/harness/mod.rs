//! Named harness topology for Store certification and replay scenarios.
//!
//! `production_facade` contains helpers that exercise production-owned
//! capabilities through their public lifecycle. `test_authority` contains the
//! synthetic courtroom-only witnesses and shortcut attempts that exist only to
//! falsify production topology.

#[cfg(feature = "boundary-fixtures")]
pub mod fixtures;
#[cfg(feature = "physical-isolation-fixtures")]
pub mod physical_reference;
#[cfg(feature = "physical-residency-fixtures")]
pub mod physical_residency;
#[cfg(feature = "boundary-fixtures")]
pub mod production_facade;
#[cfg(feature = "physical-isolation-fixtures")]
pub mod recovery;
#[cfg(feature = "scheduling-fixtures")]
pub mod scheduling;
#[cfg(feature = "physical-isolation-fixtures")]
pub mod test_authority;

#[cfg(feature = "boundary-fixtures")]
pub use production_facade::*;
