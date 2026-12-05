//! Reads domain evidence from the original publication denial.
use super::WorthQueryApplicationCommitDenial;
use crate::domain_computation::primary_graph::application_invariant::{
    refusal, WorthQueryInvariantRefusalDecodeDenial,
};
use crate::domain_computation::primary_graph::{
    WorthQueryDomainRefusal, WorthQueryDomainRefusalBinding,
};
use crate::domain_computation::provider_session::invariant_refusal_payload;
use worth_query_declaration::facade::application_schema::ApplicationReadableScalarValueBinding;
use worth_relational::facade::runtime::CustomInvariantRefusal;

impl WorthQueryApplicationCommitDenial {
    /// Decode with the installed rule's declared value binding. A different
    /// binding is refused before its decoder runs.
    pub fn decode_invariant_refusal<Binding: ApplicationReadableScalarValueBinding>(
        &self,
    ) -> Result<Binding::Value, WorthQueryInvariantRefusalDecodeDenial> {
        refusal::decode::<Binding>(self.invariant_refusal()?)
    }

    /// The application's structured reason when the refusing invariant
    /// declares `WorthQueryDomainRefusalBinding` (a violation or an evaluation
    /// `Cause`); `None` for every other refusal, including another binding's.
    pub fn domain_refusal(&self) -> Option<WorthQueryDomainRefusal> {
        self.decode_invariant_refusal::<WorthQueryDomainRefusalBinding>()
            .ok()
    }

    /// The exact canonical bytes evaluated by the refusing invariant.
    pub fn invariant_refusal_bytes(&self) -> Option<&[u8]> {
        match self.invariant_refusal().ok()? {
            CustomInvariantRefusal::Empty => None,
            CustomInvariantRefusal::DeclaredValue { bytes, .. } => Some(bytes),
        }
    }

    fn invariant_refusal(
        &self,
    ) -> Result<&CustomInvariantRefusal, WorthQueryInvariantRefusalDecodeDenial> {
        self.custom_invariant_denial()
            .and_then(invariant_refusal_payload)
            .ok_or(WorthQueryInvariantRefusalDecodeDenial::NoDomainRefusal)
    }
}

impl std::fmt::Debug for WorthQueryApplicationCommitDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut detail = formatter.debug_struct("WorthQueryApplicationCommitDenial");
        detail
            .field("kind", &self.kind)
            .field("stage", &self.stage)
            .field("detail", &self.detail);
        if let Some(refusal) = self.domain_refusal() {
            if let Some(identity) = self.custom_invariant_violation_identity() {
                detail.field("invariant", identity);
            }
            if let Some(failure) = self.custom_invariant_failure() {
                detail.field("failure", &failure);
            }
            detail.field("domain_refusal", &refusal);
        } else {
            detail.field("cause", &self.cause);
        }
        detail.finish()
    }
}
