use crate::admission_digest::hash_parts;

use super::lanes::BasisOperationLane;
pub use super::normalized_intent::NormalizedBasisIntent;
use super::taxonomy::{BasisIntentDenialKind, DeniedBasisCapabilityKind};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BasisIntentDenial {
    denial_kind: BasisIntentDenialKind,
    message: &'static str,
}

impl BasisIntentDenial {
    #[cfg(test)]
    pub(crate) fn new(denial_kind: BasisIntentDenialKind, message: &'static str) -> Self {
        Self {
            denial_kind,
            message,
        }
    }

    pub fn denial_kind(&self) -> BasisIntentDenialKind {
        self.denial_kind
    }

    pub fn message(&self) -> &'static str {
        self.message
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeniedBasisCapability {
    denial_kind: DeniedBasisCapabilityKind,
    message: &'static str,
}

impl DeniedBasisCapability {
    pub(crate) fn new(denial_kind: DeniedBasisCapabilityKind, message: &'static str) -> Self {
        Self {
            denial_kind,
            message,
        }
    }

    pub fn denial_kind(&self) -> DeniedBasisCapabilityKind {
        self.denial_kind
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BasisEligibility<L: BasisOperationLane> {
    pub(super) normalized: NormalizedBasisIntent,
    pub(super) lane: L,
}

impl<L: BasisOperationLane> BasisEligibility<L> {
    pub(crate) fn new(normalized: NormalizedBasisIntent, lane: L) -> Self {
        Self { normalized, lane }
    }

    pub fn normalized(&self) -> &NormalizedBasisIntent {
        &self.normalized
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdvisoryBasisEligibility<L: BasisOperationLane> {
    normalized: NormalizedBasisIntent,
    lane: L,
}

impl<L: BasisOperationLane> AdvisoryBasisEligibility<L> {
    pub(crate) fn new(normalized: NormalizedBasisIntent, lane: L) -> Self {
        Self { normalized, lane }
    }

    pub fn normalized(&self) -> &NormalizedBasisIntent {
        &self.normalized
    }

    pub fn authoring_digest(&self) -> String {
        hash_parts(&[
            "advisory_basis_authoring_v1".to_string(),
            format!("normalized:{}", self.normalized.normalized_digest()),
            format!("lane:{}", L::lane_name()),
        ])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeferredBasisEligibility<L: BasisOperationLane> {
    normalized: NormalizedBasisIntent,
    lane: L,
    denial_kind: DeniedBasisCapabilityKind,
}

impl<L: BasisOperationLane> DeferredBasisEligibility<L> {
    pub(crate) fn new(
        normalized: NormalizedBasisIntent,
        lane: L,
        denial_kind: DeniedBasisCapabilityKind,
    ) -> Self {
        Self {
            normalized,
            lane,
            denial_kind,
        }
    }

    pub fn normalized(&self) -> &NormalizedBasisIntent {
        &self.normalized
    }

    pub fn denial_kind(&self) -> DeniedBasisCapabilityKind {
        self.denial_kind
    }

    pub fn authoring_digest(&self) -> String {
        hash_parts(&[
            "deferred_basis_authoring_v1".to_string(),
            format!("normalized:{}", self.normalized.normalized_digest()),
            format!("lane:{}", L::lane_name()),
            format!("denial_kind:{}", self.denial_kind.as_str()),
        ])
    }
}

crate::query_denial_report!(BasisIntentDenial, _denial => crate::query_denial_description!("query.admission.basis_intent", InvalidInput, "Basis intent denied."));

impl std::error::Error for BasisIntentDenial {}

crate::query_denial_report!(DeniedBasisCapability, _denial => crate::query_denial_description!("query.admission.denied_basis_capability", Authorization, "The requested basis capability was denied."));

impl std::error::Error for DeniedBasisCapability {}
