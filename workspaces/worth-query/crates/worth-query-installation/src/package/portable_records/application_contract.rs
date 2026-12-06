use std::collections::BTreeSet;
use worth_query_declaration::archive_decode_authority::ArchiveDecodeAuthority;

use worth_foundational::facade::{
    AspectBinding, AspectContract, AspectKey, AspectMask, FieldKey, ProjectionMask,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationExternalEffectProtocol, WorthQueryExternalEffectCorrelationFamily,
};
use worth_query_declaration::facade::portable_identity::WorthQueryPortableTypeIdentity;

use super::application_contract_parts::{
    WorthQueryPortableApplicationOperationContractParts,
    WorthQueryPortableExternalEffectContractParts, WorthQueryPortableNativeAspectContractParts,
};
use super::WorthQueryPortableInstalledReconciliationProcedureRecord;

mod operation;
mod operation_body;
mod reconstruction_work;
mod touch_scope;
pub use operation::WorthQueryPortableApplicationOperationContractRecord;
pub use touch_scope::WorthQueryPortableOperationTouchScope;

/// Runtime-neutral native aspect contract retained by package validation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryPortableNativeAspectContractRecord {
    schema: String,
    entity: String,
    aspect: AspectKey,
    contract: AspectContract,
    fields: BTreeSet<FieldKey>,
    binding: AspectBinding,
}

impl WorthQueryPortableNativeAspectContractRecord {
    pub fn from_untrusted_parts(
        _: ArchiveDecodeAuthority,
        parts: WorthQueryPortableNativeAspectContractParts,
    ) -> Self {
        Self {
            schema: parts.schema,
            entity: parts.entity,
            aspect: parts.aspect,
            contract: parts.contract,
            fields: parts.fields,
            binding: parts.binding,
        }
    }

    pub(crate) fn new(
        schema: String,
        entity: String,
        aspect: AspectKey,
        contract: AspectContract,
        fields: BTreeSet<FieldKey>,
        binding: AspectBinding,
    ) -> Self {
        Self {
            schema,
            entity,
            aspect,
            contract,
            fields,
            binding,
        }
    }

    pub fn schema(&self) -> &str {
        &self.schema
    }

    #[cfg(test)]
    pub(crate) fn replace_schema_for_test(&mut self, schema: impl Into<String>) {
        self.schema = schema.into();
    }

    pub fn entity(&self) -> &str {
        &self.entity
    }

    pub const fn aspect(&self) -> &AspectKey {
        &self.aspect
    }

    pub const fn contract(&self) -> &AspectContract {
        &self.contract
    }

    pub fn fields(&self) -> impl ExactSizeIterator<Item = &FieldKey> {
        self.fields.iter()
    }

    pub(crate) fn field(&self, field: &str) -> Option<&FieldKey> {
        self.fields
            .iter()
            .find(|candidate| candidate.as_str() == field)
    }

    pub(crate) fn retained_fields(&self) -> BTreeSet<FieldKey> {
        self.fields.clone()
    }

    pub const fn binding(&self) -> &AspectBinding {
        &self.binding
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryPortableOperationGraphReadScope {
    SharedDecisionRead { schema: String, identity: String },
    DerivedSource {
        schema: String,
        relation: String,
    },
    Components {
        schema: String,
        definition: worth_query_declaration::facade::application_schema::ApplicationOperationComponentReadMeaning,
    },
    Entity {
        schema: String,
        entity: String,
    },
    NativeProjection {
        schema: String,
        entity: String,
        aspect: AspectKey,
        contract: AspectContract,
        mask: AspectMask<ProjectionMask>,
    },
    Relation {
        schema: String,
        relation: String,
        from: String,
        to: String,
    },
    RelationField {
        schema: String,
        relation: String,
        from: String,
        to: String,
        aspect: String,
        field: String,
    },
}

impl WorthQueryPortableOperationGraphReadScope {
    pub fn schema(&self) -> &str {
        match self {
            Self::SharedDecisionRead { schema, .. } => schema,
            Self::Components { schema, .. } | Self::DerivedSource { schema, .. } => schema,
            Self::Entity { schema, .. }
            | Self::NativeProjection { schema, .. }
            | Self::Relation { schema, .. }
            | Self::RelationField { schema, .. } => schema,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryPortableExternalEffectContractRecord {
    correlation_family: WorthQueryExternalEffectCorrelationFamily,
    effect: String,
    payload_type: WorthQueryPortableTypeIdentity,
    protocol: ApplicationExternalEffectProtocol,
    maximum_payload_bytes: u64,
}

impl WorthQueryPortableExternalEffectContractRecord {
    pub fn from_untrusted_parts(
        _: ArchiveDecodeAuthority,
        parts: WorthQueryPortableExternalEffectContractParts,
    ) -> Self {
        Self {
            correlation_family: parts.correlation_family,
            effect: parts.effect,
            payload_type: parts.payload_type,
            protocol: parts.protocol,
            maximum_payload_bytes: parts.maximum_payload_bytes,
        }
    }

    pub(crate) fn new(
        correlation_family: WorthQueryExternalEffectCorrelationFamily,
        effect: String,
        payload_type: WorthQueryPortableTypeIdentity,
        protocol: ApplicationExternalEffectProtocol,
        maximum_payload_bytes: u64,
    ) -> Self {
        Self {
            correlation_family,
            effect,
            payload_type,
            protocol,
            maximum_payload_bytes,
        }
    }

    pub const fn correlation_family(&self) -> &WorthQueryExternalEffectCorrelationFamily {
        &self.correlation_family
    }

    pub fn effect(&self) -> &str {
        &self.effect
    }

    pub const fn payload_type(&self) -> &WorthQueryPortableTypeIdentity {
        &self.payload_type
    }

    pub const fn protocol(&self) -> &ApplicationExternalEffectProtocol {
        &self.protocol
    }

    pub const fn maximum_payload_bytes(&self) -> u64 {
        self.maximum_payload_bytes
    }
}
