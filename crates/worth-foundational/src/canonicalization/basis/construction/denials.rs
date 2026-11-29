use crate::canonicalization::basis::{
    CanonicalBasisDomain, CanonicalBasisEntryKind, CanonicalBasisLocus,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanonicalBasisConstructionDenial {
    EmptySequence,
    DomainMismatch {
        expected: CanonicalBasisDomain,
        actual: CanonicalBasisDomain,
    },
    DuplicateEntry {
        domain: CanonicalBasisDomain,
        locus: CanonicalBasisLocus,
        kind: CanonicalBasisEntryKind,
    },
    BundleRuleVersionMismatch,
    DuplicateBundleDomain {
        domain: CanonicalBasisDomain,
    },
}

impl std::fmt::Display for CanonicalBasisConstructionDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::EmptySequence => "canonical basis is empty",
            Self::DomainMismatch { .. } => "canonical basis domain mismatch",
            Self::DuplicateEntry { .. } => "duplicate canonical basis entry",
            Self::BundleRuleVersionMismatch => "canonical basis bundle rule version mismatch",
            Self::DuplicateBundleDomain { .. } => "duplicate canonical basis bundle domain",
        })
    }
}

impl std::error::Error for CanonicalBasisConstructionDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
