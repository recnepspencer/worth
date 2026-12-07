//! The Home's durable custody of branch governance.
//!
//! A reviewed merge outlives the process that opened it, a promotion outlives
//! the fork it came from, and who did what to a branch outlives both. Each is
//! a record here before its caller learns of it. The catalog folds facts; the
//! Query host decides what they mean.
//!
//! Every transition of a review names the review revision it was decided
//! against, and the catalog refuses it once another transition has recorded
//! first. Two resumers of one review therefore never both win.

mod candidate_wire;
mod catalog;
mod denial;
mod import_vocabulary;
mod ledger;
mod occurrences;
mod record;
mod record_decode;
mod session_state;
mod undo;
mod vocabulary;
mod wire;

pub use catalog::HomeBranchCustody;
pub use denial::HomeBranchCustodyDenial;
pub use import_vocabulary::{HomeImportedReview, HomeReviewImport};
pub use occurrences::HomeMergeOccurrence;
pub use undo::{HomeRedoTip, HomeUndoStep, HomeUndoStepLabel};
pub use vocabulary::{
    HomeBranchAudit, HomeCommitProvenance, HomeCommitProvenanceKind, HomeCustodyPrincipal,
    HomePromotionEntry, HomePromotionFate, HomePromotionIntent, HomePromotionKey,
    HomeReviewCandidate, HomeReviewChoice, HomeReviewEntry, HomeReviewId, HomeReviewOpening,
    HomeReviewPhase, HomeReviewSettlement,
};

pub(crate) const HOME_BRANCH_CUSTODY_JOURNAL: &str = "home.branch-custody";

#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod ledger_tests;
#[cfg(test)]
mod occurrence_tests;
#[cfg(test)]
mod occurrence_trace_tests;
#[cfg(test)]
mod session_trace_tests;
#[cfg(test)]
mod undo_tests;
