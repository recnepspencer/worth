//! Bounded read-only diagnostics for closed Store Format v1 directories.

mod blobs;
mod cli;
mod denial;
mod inspection;
mod manifest;
mod media;
mod records;
mod root;
mod verification;
mod wal;

pub use blobs::{BlobEntry, BlobSelection, BlobSummary};
pub use cli::{run_cli, STORE_USAGE};
pub use denial::{InspectionDenial, InspectionDenialKind};
pub use inspection::{
    InspectedRecord, RecoveryDryRun, StoreInspection, StoreInventory, DEFAULT_MEMORY_MB,
};
pub use manifest::{
    observe_record_manifest, ManifestObservation, RecordManifestEvent, RecordManifestSelection,
};
pub use records::ArenaRangeSummary;
pub use root::RootSelectors;
pub use verification::{VerificationCursor, VerificationSummary};
pub use wal::WalInventory;
