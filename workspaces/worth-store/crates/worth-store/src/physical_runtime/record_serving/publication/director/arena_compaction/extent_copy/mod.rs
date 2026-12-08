//! Root-independent evacuation copying. Final publication is a separate owner
//! transition. An unfinished durable intent survives the transient copy.

mod adoption;
mod advance;
mod begin;
mod copying;
mod evidence;
mod obligation;
mod reopen;
mod residue;
mod resolution;
mod verification;

pub use advance::{PhysicalExtentCopyPhase, PhysicalExtentCopyProgress};
pub use resolution::PhysicalExtentCopyResolutionProgress;

pub(in super::super) use advance::{CopyProducer, ExtentCopySession};
pub(in super::super) use obligation::{
    CopyFailureObligation, SharedCopyDestination, SharedCopyObligation,
};

pub(in crate::physical_runtime) use adoption::{AdoptedExtentCopy, CompletedExtentCopy};
pub(in crate::physical_runtime) use evidence::{
    ExtentCopySynchronization, ExtentCopyWriteEvidence,
};
pub(in crate::physical_runtime) use residue::ExtentCopyResidue;
