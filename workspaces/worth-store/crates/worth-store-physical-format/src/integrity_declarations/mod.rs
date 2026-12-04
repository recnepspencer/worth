//! Stable declarations for checksum-protected physical artifact formats.
//!
//! Declarations describe persisted meaning. The WAL payload projection seam
//! also exposes the versioned copy and rewrite body grammar. Frame validation,
//! media access, recovery selection, and lifecycle belong to the caller.

mod algorithm;
mod coverage;
pub mod families;
mod family;
mod version;
pub mod wal_payloads;

pub use algorithm::PhysicalIntegrityAlgorithm;
pub use coverage::{
    PhysicalIntegrityChecksumDeclaration, PhysicalIntegrityChecksumField,
    PhysicalIntegrityCoverageBoundary, PhysicalIntegrityCoveredRange,
};
pub use family::{PhysicalIntegrityArtifactFamily, PhysicalIntegrityFormatDeclaration};
pub use version::PhysicalIntegrityFormatVersion;
