//! Refusals when a restored generated output's required invariants are checked.

use worth_relational::facade::mvcc::CustomInvariantNonApplicability;
use worth_relational::facade::runtime::InvariantDecisionKind;

/// Why the invariant evidence of a prepared output was not admitted. Nothing
/// was published.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryGeneratedOutputInvariantAdmissionDenial {
    /// The evidence was recorded for a different branch.
    ForeignBranchEvidence,
    /// The evidence does not cover every required execution point.
    IncompleteOwnerEvidence,
    /// A required invariant did not run at its execution point.
    MissingRequiredInvariant,
    /// A required invariant ran at a different version.
    RequiredInvariantVersionMismatch,
    /// A required invariant ran more than once at the same version.
    DuplicateRequiredInvariant,
    /// A required invariant ran but neither affirmed the output nor was
    /// proven untouched by it.
    RequiredInvariantDidNotPass {
        /// The receipt's verdict.
        verdict: InvariantDecisionKind,
        /// Why the rule was not applicable, when the verdict says so.
        non_applicability: Option<CustomInvariantNonApplicability>,
    },
}

worth_query_admission::query_denial_report!(WorthQueryGeneratedOutputInvariantAdmissionDenial, denial => {
    use worth_query_admission::query_denial_description as description;
    match denial {
        Self::ForeignBranchEvidence => description!(
            "query.contracts.generated_output_invariant_admission.foreign_branch_evidence",
            Conflict,
            "Generated output invariant admission: foreign branch evidence.",
        ),
        Self::IncompleteOwnerEvidence => description!(
            "query.contracts.generated_output_invariant_admission.incomplete_owner_evidence",
            InvalidInput,
            "Generated output invariant admission: incomplete owner evidence.",
        ),
        Self::MissingRequiredInvariant => description!(
            "query.contracts.generated_output_invariant_admission.missing_required_invariant",
            NotFound,
            "Generated output invariant admission: missing required invariant.",
        ),
        Self::RequiredInvariantVersionMismatch => description!(
            "query.contracts.generated_output_invariant_admission.required_invariant_version_mismatch",
            Conflict,
            "Generated output invariant admission: required invariant version mismatch.",
        ),
        Self::DuplicateRequiredInvariant => description!(
            "query.contracts.generated_output_invariant_admission.duplicate_required_invariant",
            Defect,
            "Generated output invariant admission: duplicate required invariant.",
        ),
        Self::RequiredInvariantDidNotPass { .. } => description!(
            "query.contracts.generated_output_invariant_admission.required_invariant_did_not_pass",
            Invariant,
            "Generated output invariant admission: required invariant did not pass.",
        ),
    }
});

impl std::error::Error for WorthQueryGeneratedOutputInvariantAdmissionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
