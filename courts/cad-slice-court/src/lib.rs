//! Funding Gate 1: a 200-body spatial assembly driven end to end through
//! the consumer facades `worth-query-decl` and `worth-query-host` alone,
//! on RAM and directory homes.
//!
//! The court declares the assembly ([`Slice`]), its geometry producer
//! ([`GeometryProducer`]), the world it builds on one home ([`populate`],
//! [`settle_edit`], [`reconcile`]), what readers observe of it
//! ([`survey`], [`spatial_answers`], [`mesh_digests`]) and its memoized
//! tier-two reading ([`memoized_mass`]); the gates live in `tests/suite`.
//! [`allocations_during`] counts heap allocations through a global
//! allocator the court installs, so warm point reads are measured from
//! outside the platform.

mod allocations;
mod assembly;
mod geometry;
mod model;
mod observe;
mod reading;

pub use allocations::{allocations_during, Allocations};
pub use assembly::{
    open_dir, open_ram, populate, reconcile, scope_of, settle_edit, upload, Cast, Placed,
};
pub use geometry::{expected, Features, GeometryProducer, Settled};
pub use model::{
    BodiesByKey, BodiesInBounds, Body, BodyByKey, Feature, MassReading, MassReadingV2, MeshOutput,
    MeshProducer, Slice, SliceV2, SolidProducer, SolidSummary,
};
pub use observe::{
    keys_meeting, mesh_digests, read_mesh, spatial_answers, survey, Observed, PROBES,
};
pub use reading::{memoized_mass, DENSITY};
