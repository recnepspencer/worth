#![doc = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../plans/worth-store/physical-integrity-and-offline-verification.md"))]

mod cancellation;
mod handle;
mod owner;
mod progress;
pub mod report;
mod request;
mod selected_record;
mod step;
pub(in crate::physical_runtime) use step::{validate_budget, LiveScrubMedia};
pub use step::{
    DirectoryScrub, IntegrityFinding, PhysicalArtifactScope, PhysicalByteRange,
    PhysicalDamageCause, PhysicalIntegrityRejection, ScrubBudget, ScrubCursor, ScrubStepDenial,
    ScrubStepReport,
};
mod target;
mod window_inspection;

pub use cancellation::PhysicalIntegrityScrubCancellation;
pub use handle::{ManagedPhysicalIntegrityScrubHandle, PhysicalIntegrityScrubResume};
pub(in crate::physical_runtime) use owner::PhysicalIntegrityScrubOwner;
pub use progress::{
    ManagedPhysicalIntegrityScrubProgress, PhysicalIntegrityScrubCounters,
    PhysicalIntegrityScrubDeferral, PhysicalIntegrityScrubWindowObservation,
};
pub use request::{ManagedPhysicalIntegrityScrubRequest, PhysicalIntegrityScrubRequestDenial};
pub(in crate::physical_runtime) use target::SelectedRecordScrubBasis;
pub use target::{PhysicalIntegrityScrubSource, PhysicalIntegrityScrubTarget};
