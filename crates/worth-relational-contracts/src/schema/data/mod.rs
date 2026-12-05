pub mod aspect_merge_policy;
pub mod declaration_readmission;
pub mod identity_declarations;
use crate::internal_port::schema::data::current_publication_storage::CurrentPublicationStorageOwnerPort as _;
pub mod authority_projection;
pub mod current_publication_storage;
pub mod primary_schema_version;
pub mod program_activation;
pub use current_publication_storage::CurrentPublicationStorage;
pub mod aspect_contracts;
pub mod aspect_traces;
pub mod authority_snapshot;
pub mod continuity;
pub mod extension;
pub mod registry_errors;
pub mod relation_integrity;
pub mod structural_invariants;

use std::collections::BTreeMap;

use crate::config::data::{CascadeDeletePolicy, CrossContextPolicy};
use crate::identity::data::KindId;
use crate::schema::data::aspect_merge_policy::AspectMergePolicyDeclaration;
use crate::schema::data::identity_declarations::IdentityBasisDeclaration;
use serde::{Deserialize, Serialize};

pub use aspect_contracts::{
    AspectBinding, AspectContractPlanCatalog, AspectContractPlanRevision,
    AspectExclusionGroupDeclaration, DeclaredAspectContractBinding, KindAspectContractDeclarations,
    LoweredAspectContractBinding, LoweredAspectContractPlan, RelationalAspectChangeKind,
};
pub use aspect_traces::{
    AspectDeclarationTrace, AspectDeclarationTraceRow, AspectLoweringTrace, AspectLoweringTraceRow,
};
pub use authority_snapshot::schema_authority_snapshot_digest_for_compilation;
pub use authority_snapshot::{
    schema_authority_snapshot_digest_bytes, SchemaAuthorityKindSnapshot,
    SchemaAuthorityRelationSnapshot, SchemaAuthoritySnapshot, SchemaAuthoritySnapshotParts,
};
pub use continuity::{
    runtime_descriptor_canonical_basis_policy, runtime_descriptor_semantics_policy,
    DescriptorCanonicalBasisSupportPolicy, DescriptorCanonicalBasisVersion,
    DescriptorSemanticsSupportPolicy, DescriptorSemanticsVersion, FreeFormSchemaDiffIntent,
    HistoricalInterpretationSensitivity, LoweredSchemaTransitionPlan, ProposedSchemaTransition,
    SchemaBoundaryFingerprint, SchemaBridgeDescriptor, SchemaBridgeabilityClassification,
    SchemaChangeText, SchemaContinuationAdmissionObservation, SchemaContinuationClassification,
    SchemaContinuationDescriptor, SchemaDiffAtom, SchemaDiffDetail, SchemaElementKind,
    SchemaElementRef, SchemaLineageArtifact, SchemaLineageOrderingSemantics,
    SchemaPublicationImpact, SchemaReconciliationClassification, SchemaReconciliationDescriptor,
    SchemaReconciliationOrderingMode, SchemaReconciliationPolicy, SchemaStratum,
    SchemaSubscriberImpact, SchemaTransitionArtifact, SchemaTransitionBarrier,
    SchemaTransitionSummary, SubscriberBoundaryVisibility, ValidatedSchemaTransition,
};
pub use naming_schemes::update_naming_layout_digest;
pub use naming_schemes::{
    SchemaAuthorityKindNamingBindingSnapshot, SchemaAuthorityNamingSchemeSnapshot,
};
pub use registry_errors::{SchemaRegistryError, SchemaRegistryErrorClass};
pub use relation_integrity::{
    derive_relation_integrity_plan_revision,
    derive_relation_integrity_plan_revision_for_compilation,
};
pub use relation_integrity::{
    AggregateIdentityContractDeclaration, AggregateIdentitySource, AggregateIdentityStorage,
    AggregateProjectedMemberStorage, CardinalityContractDeclaration, ContractId,
    EndpointDeletionIntegrityDeclaration, EndpointDeletionIntegrityMode,
    EndpointKindContractDeclaration, LoweredCardinalityMaximumContract,
    LoweredCardinalityMinimumContract, LoweredEndpointDeletionIntegrityContract,
    LoweredEndpointKindContract, LoweredRelationIntegrityPlan, LoweredSymmetryContract,
    LoweredUniquenessContract, MinimumCardinalityEnforcement, PairMinimumSemantics,
    RelationIntegrityDeclarations, RelationIntegrityPlanCatalog, RelationIntegrityPlanRevision,
    SymmetryContractDeclaration, SymmetryMode, UniquenessContractDeclaration, UniquenessScope,
};
pub use structural_invariants::{
    AcyclicityContractDeclaration, AllowedCycleClass, ConnectivityMinimumContractDeclaration,
    ConnectivityMinimumEnforcement, DirectedTraversalKind, LoweredAcyclicityContract,
    LoweredConnectivityMinimumContract, LoweredPartitionIsolationContract,
    PartitionIsolationContractDeclaration, PartitionIsolationMode,
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SchemaId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SchemaVersionId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityKindRegistration {
    pub kind_id: KindId,
    pub kind_name: String,
    pub schema_id: SchemaId,
    pub schema_version_id: SchemaVersionId,
    pub aspect_contract_declarations: KindAspectContractDeclarations,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationKindRegistration {
    pub kind_id: KindId,
    pub kind_name: String,
    pub schema_id: SchemaId,
    pub schema_version_id: SchemaVersionId,
    pub cross_context_policy: CrossContextPolicy,
    pub cascade_delete_policy: CascadeDeletePolicy,
    pub aspect_contract_declarations: KindAspectContractDeclarations,
    pub relation_integrity: RelationIntegrityDeclarations,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindResolution {
    pub kind_id: KindId,
    pub kind_name: String,
    pub schema_id: SchemaId,
    pub schema_version_id: SchemaVersionId,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RelationalSchemaRegistry {
    pub(crate) content_formats: crate::content::registry::RelationalContentFormatRegistry,
    pub(crate) entity_kinds: BTreeMap<KindId, EntityKindRegistration>,
    pub(crate) relation_kinds: BTreeMap<KindId, RelationKindRegistration>,
    /// Compiled from accepted Native metadata contracts. The declarations in
    /// the schema snapshot, not this derived index, own the durable meaning.
    pub(crate) native_private_kinds: std::collections::BTreeSet<KindId>,
    pub(crate) current_publication_storage: Option<CurrentPublicationStorage>,
    pub(crate) derived_relations: BTreeMap<
        crate::derived_relation::definition::DerivedRelationIdentity,
        std::sync::Arc<crate::derived_relation::definition::RegisteredDerivedRelation>,
    >,
    pub(crate) projected_member_domains: BTreeMap<
        crate::projected_member_domain::ProjectedMemberDomainIdentity,
        std::sync::Arc<crate::projected_member_domain::RegisteredProjectedMemberDomain>,
    >,
    pub(crate) persistent_name_schemes: crate::lineage::data::InstalledPersistentNameSchemeRegistry,
    pub(crate) kind_name_schemes:
        BTreeMap<(crate::lineage::data::PersistentNameSubjectKind, KindId), String>,
}

impl RelationalSchemaRegistry {
    pub fn bind_content_field(
        mut self,
        field_meaning: worth_foundational_identities::facade::CanonicalDigestId,
        format: worth_foundational_identities::facade::CanonicalDigestId,
    ) -> Result<Self, crate::content::denial::RelationalContentDenial> {
        self.content_formats.bind_field(field_meaning, format)?;
        Ok(self)
    }

    pub fn register_content_format(
        mut self,
        identity: worth_foundational_identities::facade::CanonicalDigestId,
        codec: std::sync::Arc<dyn crate::content::codec::RelationalContentCodec>,
    ) -> Result<Self, crate::content::denial::RelationalContentDenial> {
        self.content_formats.register(identity, codec)?;
        Ok(self)
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_entity_kind(
        mut self,
        registration: EntityKindRegistration,
    ) -> Result<Self, SchemaRegistryError> {
        if self.entity_kinds.contains_key(&registration.kind_id) {
            return Err(SchemaRegistryError::duplicate_entity_kind(
                registration.kind_id,
            ));
        }
        if self.relation_kinds.contains_key(&registration.kind_id) {
            return Err(SchemaRegistryError::entity_relation_kind_collision(
                registration.kind_id,
            ));
        }
        let registration =
            crate::schema::aspect_plans::canonicalize_entity_registration(registration)?;
        self.entity_kinds.insert(registration.kind_id, registration);
        Ok(self)
    }

    pub fn register_relation_kind(
        mut self,
        registration: RelationKindRegistration,
    ) -> Result<Self, SchemaRegistryError> {
        if self.relation_kinds.contains_key(&registration.kind_id) {
            return Err(SchemaRegistryError::duplicate_relation_kind(
                registration.kind_id,
            ));
        }
        if self.entity_kinds.contains_key(&registration.kind_id) {
            return Err(SchemaRegistryError::entity_relation_kind_collision(
                registration.kind_id,
            ));
        }
        let registration =
            crate::schema::aspect_plans::canonicalize_relation_registration(registration)?;
        crate::schema::aggregate_identity::validate_binding(&self, &registration)?;
        crate::schema::current_publication_ownership::validate_binding(&self, &registration)?;
        if let Some(storage) = &registration.relation_integrity.current_publication_storage {
            self.native_private_kinds.extend(storage.metadata_kinds());
            self.current_publication_storage = Some(storage.clone());
        }
        if let Some(contract) = &registration.relation_integrity.aggregate_identity {
            self.native_private_kinds.extend([
                contract.storage.aggregate_kind,
                contract.storage.lineage_kind,
                contract.membership_kind,
            ]);
        }
        self.relation_kinds
            .insert(registration.kind_id, registration);
        Ok(self)
    }

    pub fn resolve_entity(&self, kind_id: KindId) -> Result<KindResolution, SchemaRegistryError> {
        self.entity_kinds
            .get(&kind_id)
            .map(|registration| KindResolution {
                kind_id: registration.kind_id,
                kind_name: registration.kind_name.clone(),
                schema_id: registration.schema_id.clone(),
                schema_version_id: registration.schema_version_id,
            })
            .ok_or_else(|| SchemaRegistryError::unknown_entity_kind(kind_id))
    }

    pub fn resolve_relation(&self, kind_id: KindId) -> Result<KindResolution, SchemaRegistryError> {
        self.relation_kinds
            .get(&kind_id)
            .map(|registration| KindResolution {
                kind_id: registration.kind_id,
                kind_name: registration.kind_name.clone(),
                schema_id: registration.schema_id.clone(),
                schema_version_id: registration.schema_version_id,
            })
            .ok_or_else(|| SchemaRegistryError::unknown_relation_kind(kind_id))
    }

    pub fn relation_registration(
        &self,
        kind_id: KindId,
    ) -> Result<&RelationKindRegistration, SchemaRegistryError> {
        self.relation_kinds
            .get(&kind_id)
            .ok_or_else(|| SchemaRegistryError::unknown_relation_kind(kind_id))
    }

    pub fn entity_registration(
        &self,
        kind_id: KindId,
    ) -> Result<&EntityKindRegistration, SchemaRegistryError> {
        self.entity_kinds
            .get(&kind_id)
            .ok_or_else(|| SchemaRegistryError::unknown_entity_kind(kind_id))
    }

    pub fn entity_aspect_declaration_trace(
        &self,
        kind_id: KindId,
    ) -> Result<AspectDeclarationTrace, SchemaRegistryError> {
        let registration = self
            .entity_kinds
            .get(&kind_id)
            .ok_or_else(|| SchemaRegistryError::unknown_entity_kind(kind_id))?;
        Ok(registration
            .aspect_contract_declarations
            .declaration_trace(kind_id))
    }

    pub fn relation_aspect_declaration_trace(
        &self,
        kind_id: KindId,
    ) -> Result<AspectDeclarationTrace, SchemaRegistryError> {
        let registration = self
            .relation_kinds
            .get(&kind_id)
            .ok_or_else(|| SchemaRegistryError::unknown_relation_kind(kind_id))?;
        Ok(registration
            .aspect_contract_declarations
            .declaration_trace(kind_id))
    }

    pub fn entity_identity_declarations(
        &self,
        kind_id: KindId,
    ) -> Result<&[IdentityBasisDeclaration], SchemaRegistryError> {
        let registration = self
            .entity_kinds
            .get(&kind_id)
            .ok_or_else(|| SchemaRegistryError::unknown_entity_kind(kind_id))?;
        Ok(&registration
            .aspect_contract_declarations
            .identity_declarations)
    }

    pub fn relation_identity_declarations(
        &self,
        kind_id: KindId,
    ) -> Result<&[IdentityBasisDeclaration], SchemaRegistryError> {
        let registration = self
            .relation_kinds
            .get(&kind_id)
            .ok_or_else(|| SchemaRegistryError::unknown_relation_kind(kind_id))?;
        Ok(&registration
            .aspect_contract_declarations
            .identity_declarations)
    }

    pub fn entity_merge_policy_declarations(
        &self,
        kind_id: KindId,
    ) -> Result<&[AspectMergePolicyDeclaration], SchemaRegistryError> {
        let registration = self
            .entity_kinds
            .get(&kind_id)
            .ok_or_else(|| SchemaRegistryError::unknown_entity_kind(kind_id))?;
        Ok(&registration
            .aspect_contract_declarations
            .merge_policy_declarations)
    }

    pub fn relation_merge_policy_declarations(
        &self,
        kind_id: KindId,
    ) -> Result<&[AspectMergePolicyDeclaration], SchemaRegistryError> {
        let registration = self
            .relation_kinds
            .get(&kind_id)
            .ok_or_else(|| SchemaRegistryError::unknown_relation_kind(kind_id))?;
        Ok(&registration
            .aspect_contract_declarations
            .merge_policy_declarations)
    }

    pub fn authoritative_schema_basis(
        &self,
    ) -> Result<Option<(SchemaId, SchemaVersionId)>, SchemaRegistryError> {
        let mut registrations = self
            .entity_kinds
            .values()
            .map(|registration| (&registration.schema_id, registration.schema_version_id))
            .chain(
                self.relation_kinds
                    .values()
                    .map(|registration| (&registration.schema_id, registration.schema_version_id)),
            );
        let Some((schema_id, schema_version_id)) = registrations.next() else {
            return Ok(None);
        };
        for (next_schema_id, next_schema_version_id) in registrations {
            if next_schema_id != schema_id || next_schema_version_id != schema_version_id {
                return Err(SchemaRegistryError::inconsistent_schema_basis(format!(
                    "found mixed schema basis {:?}/{:?} and {:?}/{:?}",
                    schema_id, schema_version_id, next_schema_id, next_schema_version_id
                )));
            }
        }
        Ok(Some((schema_id.clone(), schema_version_id)))
    }
}

pub mod naming_schemes;

pub use continuity::{SchemaTextReadmissionMemory, SchemaTransitionReadmissionMemory};

mod registry_fields;
pub use registry_fields::RelationalSchemaRegistryFieldsPort;
