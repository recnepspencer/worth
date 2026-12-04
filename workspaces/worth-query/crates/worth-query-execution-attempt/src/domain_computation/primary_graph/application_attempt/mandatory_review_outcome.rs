use worth_foundational::facade::AspectValue;
use worth_query_execution_lineage::facade::ports::CommitReceiptInternalPort as _;
use worth_relational::facade::identity::EntityId;

use super::{WorthQueryApplicationCommitReceipt, WorthQueryMandatoryReview};
use crate::domain_computation::authorization::WorthQueryMandatoryReviewBinding;
use worth_query_execution_contracts::facade::WorthQueryElevationClosureKind;

/// Terminal move-only lifecycle receipt produced by exact mandatory review.
#[derive(Debug)]
pub struct WorthQueryReviewedElevation {
    binding: WorthQueryMandatoryReviewBinding,
    review_commit: WorthQueryApplicationCommitReceipt,
}

impl WorthQueryReviewedElevation {
    pub fn publication_source(&self) -> super::WorthQueryApplicationCommitPublicationSource {
        self.review_commit.publication_source()
    }

    /// The canonical work of the review commit, by phase. A replay reports the
    /// admission work of its own request.
    pub const fn canonical_work(
        &self,
    ) -> worth_query_installation::facade::WorthQueryCanonicalWorkPhases {
        self.review_commit.canonical_work()
    }

    pub const fn reviewer(&self) -> EntityId {
        self.binding.reviewer()
    }

    pub const fn reviewed_at(&self) -> &AspectValue {
        self.binding.reviewed_at()
    }

    pub const fn closure_kind(&self) -> WorthQueryElevationClosureKind {
        self.binding.mandatory().closure_kind()
    }

    super::elevation_receipt_subject::elevation_receipt_subject!(
        self,
        self.binding.mandatory(),
        self.binding.mandatory()
    );
    super::elevation_receipt_subject::elevation_receipt_entities!(self, self.binding.mandatory());

    pub const fn closer(&self) -> EntityId {
        self.binding.mandatory().closer()
    }
}

super::governance_transition_outcome::governance_transition_outcome! {
    /// Completing a closed elevation’s mandatory review.
    ///
    /// The sealed program takes the binding at materialization.
    /// Commit currentness is explicitly `None`. Review settles the obligation
    /// issued at closure and can commit after the elevation window expires. A
    /// direct denial returns the obligation after advancement readmission.
    WorthQueryMandatoryReviewOutcome,
    Reviewed(WorthQueryReviewedElevation) = reviewed,
    reviewed_outcome(WorthQueryMandatoryReviewBinding) => into_mandatory: WorthQueryMandatoryReview,
    recovered {
        receipt: super::governance_transition_outcome::WorthQueryRecoveredApplicationCommitReceipt,
        mandatory: WorthQueryMandatoryReview,
    } using mandatory,
}

fn reviewed(
    binding: WorthQueryMandatoryReviewBinding,
    review_commit: WorthQueryApplicationCommitReceipt,
) -> WorthQueryReviewedElevation {
    WorthQueryReviewedElevation {
        binding,
        review_commit,
    }
}
