//! Descriptive wire projections for extent-copy and extent-rewrite WAL bodies.
//!
//! Offline callers independently establish frame integrity and bind the
//! member to its observed Store and LSN interval before using these projections.

pub use crate::{
    ExtentArenaRange, PersistedRecordIdentity, PhysicalExtentCopyIntent, PhysicalExtentCopyRecord,
    PhysicalExtentCopyResolutionKind, PhysicalPageSizeClass, PhysicalRecordFormatDeclaration,
    PhysicalRecordFormatVersion, PhysicalRewriteRedo, PhysicalTierClass,
    SelectedRecordRouteMetadata,
};

use crate::{decode_source_copy_publication, PersistedExtentCopyRecipe};

/// Returns the source root generation and copy recipe described by a bound
/// member. Root selection, inventory, and recovery stay with their owners.
pub fn project_source_copy_publication(
    bytes: &[u8],
    lsn: (u64, u64),
    operation: [u8; 32],
    format: PhysicalRecordFormatDeclaration,
) -> Option<(u64, PersistedExtentCopyRecipe)> {
    let (projection, recipe) = decode_source_copy_publication(bytes, lsn, operation, format)?;
    Some((projection.source_root_generation(), recipe))
}
