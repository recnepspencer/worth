use crate::evidence_identity::WorthQueryEvidenceIdentityDerivationDenial;
mod artifact_union;

pub use artifact_union::QueryCausalInspectionArtifact;
mod payload;
pub(in crate::causal_inspection::materialization) use payload::BridgeBackedCausalArtifact;
pub use payload::{AdmittedQueryCausalInspectionArtifact, AdvisoryQueryCausalInspectionArtifact};

use crate::evidence_identity::{
    WorthQueryEvidenceIdentity, WorthQueryEvidenceScope, WorthQueryEvidenceTag,
};

use worth_runtime_bridge::facade::{
    BridgeCausalEvidenceBinding, BridgeCausalEvidenceBindingClass, BridgeCausalEvidenceFamily,
    BridgeCausalEvidenceOwner,
};

use super::super::CausalInspectionRedactionPolicy;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueryCausalEvidenceReferenceArtifact {
    owner: BridgeCausalEvidenceOwner,
    family: BridgeCausalEvidenceFamily,
    reference_identity: WorthQueryEvidenceIdentity,
    binding_identity: WorthQueryEvidenceIdentity,
    retained_record_identity: Option<WorthQueryEvidenceIdentity>,
    detail_redacted: bool,
    reference_receipt_identity: WorthQueryEvidenceIdentity,
}

impl QueryCausalEvidenceReferenceArtifact {
    pub(in crate::causal_inspection::materialization) fn from_bridge_binding(
        binding: &BridgeCausalEvidenceBinding,
        redaction_policy: CausalInspectionRedactionPolicy,
    ) -> Result<Self, WorthQueryEvidenceIdentityDerivationDenial> {
        let detail_redacted = redaction_policy == CausalInspectionRedactionPolicy::DigestOnly;
        let retained_record_identity = if detail_redacted {
            None
        } else {
            binding.retained_record_evidence_identity()
        };
        let bridge_reference_identity = binding.reference_evidence_identity();
        let bridge_binding_identity = binding.binding_evidence_identity();
        let reference_identity = WorthQueryEvidenceIdentity::compose(
            WorthQueryEvidenceScope::CausalEvidenceReferenceReceipt,
        )
        .field_shape(
            WorthQueryEvidenceTag::new("role"),
            "bridge-causal-evidence-reference",
        )
        .field_shape(
            WorthQueryEvidenceTag::new("owner"),
            binding.owner().as_str(),
        )
        .field_shape(
            WorthQueryEvidenceTag::new("family"),
            binding.family().as_str(),
        )
        .field_bridge_retained_evidence_identity(
            WorthQueryEvidenceTag::new("reference"),
            &bridge_reference_identity,
        )
        .seal()?;
        let binding_identity = WorthQueryEvidenceIdentity::compose(
            WorthQueryEvidenceScope::CausalEvidenceReferenceReceipt,
        )
        .field_shape(
            WorthQueryEvidenceTag::new("role"),
            "bridge-causal-evidence-binding",
        )
        .field_shape(
            WorthQueryEvidenceTag::new("binding_class"),
            bridge_causal_evidence_binding_class_label(binding.binding_class()),
        )
        .field_evidence_identity(WorthQueryEvidenceTag::new("reference"), &reference_identity)
        .field_bridge_retained_evidence_identity(
            WorthQueryEvidenceTag::new("binding"),
            &bridge_binding_identity,
        )
        .seal()?;
        let retained_record_identity = retained_record_identity
            .as_ref()
            .map(|retained_record| {
                WorthQueryEvidenceIdentity::compose(
                    WorthQueryEvidenceScope::CausalEvidenceReferenceReceipt,
                )
                .field_shape(WorthQueryEvidenceTag::new("role"), "retained-bridge-record")
                .field_shape(
                    WorthQueryEvidenceTag::new("owner"),
                    binding.owner().as_str(),
                )
                .field_shape(
                    WorthQueryEvidenceTag::new("family"),
                    binding.family().as_str(),
                )
                .field_evidence_identity(
                    WorthQueryEvidenceTag::new("reference"),
                    &reference_identity,
                )
                .field_evidence_identity(WorthQueryEvidenceTag::new("binding"), &binding_identity)
                .field_bridge_retained_evidence_identity(
                    WorthQueryEvidenceTag::new("retained"),
                    retained_record,
                )
                .seal()
            })
            .transpose()?;
        let reference_receipt_identity = WorthQueryEvidenceIdentity::compose(
            WorthQueryEvidenceScope::CausalEvidenceReferenceReceipt,
        )
        .field_shape(
            WorthQueryEvidenceTag::new("owner"),
            binding.owner().as_str(),
        )
        .field_shape(
            WorthQueryEvidenceTag::new("family"),
            binding.family().as_str(),
        )
        .field_evidence_identity(WorthQueryEvidenceTag::new("reference"), &reference_identity)
        .field_evidence_identity(WorthQueryEvidenceTag::new("binding"), &binding_identity)
        .optional_evidence_identity(
            WorthQueryEvidenceTag::new("retained"),
            retained_record_identity.as_ref(),
        )
        .field_bool(WorthQueryEvidenceTag::new("redacted"), detail_redacted)
        .seal()?;
        Ok(Self {
            owner: binding.owner(),
            family: binding.family(),
            reference_identity,
            binding_identity,
            retained_record_identity,
            detail_redacted,
            reference_receipt_identity,
        })
    }

    pub fn owner(&self) -> &str {
        self.owner.as_str()
    }

    pub fn owner_kind(&self) -> BridgeCausalEvidenceOwner {
        self.owner
    }

    pub fn family(&self) -> &str {
        self.family.as_str()
    }

    pub fn family_kind(&self) -> BridgeCausalEvidenceFamily {
        self.family
    }

    pub fn reference_identity(&self) -> &WorthQueryEvidenceIdentity {
        &self.reference_identity
    }

    pub fn binding_identity(&self) -> &WorthQueryEvidenceIdentity {
        &self.binding_identity
    }

    pub fn retained_record_identity(&self) -> Option<&WorthQueryEvidenceIdentity> {
        self.retained_record_identity.as_ref()
    }

    pub fn reference_evidence_for_reporting(&self) -> &str {
        self.reference_identity.as_str()
    }

    pub fn binding_for_reporting(&self) -> &str {
        self.binding_identity.as_str()
    }

    pub fn retained_record_for_reporting(&self) -> Option<&str> {
        self.retained_record_identity
            .as_ref()
            .map(WorthQueryEvidenceIdentity::as_str)
    }

    pub fn detail_redacted(&self) -> bool {
        self.detail_redacted
    }

    pub fn reference_for_reporting(&self) -> &str {
        self.reference_receipt_identity.as_str()
    }

    pub fn reference_receipt_evidence_identity(&self) -> &WorthQueryEvidenceIdentity {
        &self.reference_receipt_identity
    }
}

fn bridge_causal_evidence_binding_class_label(
    binding_class: BridgeCausalEvidenceBindingClass,
) -> &'static str {
    match binding_class {
        BridgeCausalEvidenceBindingClass::RetainedBridgeRecord => "retained_bridge_record",
        BridgeCausalEvidenceBindingClass::QueryObservationReport => "query_observation_report",
        BridgeCausalEvidenceBindingClass::RetainedNativeObservation => {
            "retained_native_observation"
        }
        BridgeCausalEvidenceBindingClass::ExternalAuthorityReference => {
            "external_authority_reference"
        }
    }
}
