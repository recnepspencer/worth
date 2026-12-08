pub use worth_foundational::facade::RelationDirection;

mod application_capability_authoring;
mod application_managed_index_authoring;
mod application_mutation_authoring;
mod application_naming_authoring;
pub(crate) mod application_query_authoring;
mod application_resource_authoring;
mod authoring_context;
#[cfg(test)]
mod authorization_absence_tests;
mod authorization_path_components;
#[cfg(test)]
mod authorization_path_components_tests;
mod authorization_policy;
mod authorization_roles;
mod authorization_rule_denial;
mod binding_context;
mod binding_identity;
mod canonical_authorization_identity;
mod canonical_basis;
mod canonical_capability_identity;
mod canonical_decision_read_identity;
mod canonical_identity;
mod canonical_operation_identity;
mod capabilities;
mod content;
mod correction_coverage;
pub use correction_coverage::ApplicationCorrectionCoverageGap;
mod correction_fields;
mod principal_fields;
mod root_scope_keys;
pub use content::*;
mod capability_identifier_validation;
mod capability_member_closure;
mod component_set;
mod contribution;
mod decision_read_authoring;
pub use decision_read_authoring::application_decision_read_scope_physical_targets;
pub(crate) use decision_read_authoring::operation_declares_decision_read;
pub use decision_read_authoring::{
    application_operation_decision_read_targets, application_operation_derived_read_relations,
};
pub use decision_read_authoring::{
    ApplicationDecisionReadScopeDefinition, ApplicationDecisionReadScopeMeaning,
    ApplicationDecisionReadScopeRef,
};
mod declaration;
mod declaration_denial;
mod declared_operation;
mod derived_component_set;
mod derived_relation;
pub use derived_component_set::{
    ApplicationDerivedComponentSetDefinition, ApplicationDerivedComponentSetMeaning,
};
pub use derived_relation::{
    application_derived_relation_physical_sources, application_derived_relation_source_closure,
    ApplicationDerivedRelation, ApplicationDerivedRelationDefinitionDenial,
    ApplicationDerivedRelationExpression, ApplicationDerivedRelationNode,
    ApplicationDerivedRelationOperand, ApplicationDerivedRelationRecipe,
    ApplicationDerivedRelationRef, ApplicationDerivedRelationSource,
    ApplicationDerivedRelationSourceClosure, ApplicationDerivedRelationSourceKind,
    ApplicationRuleReadableCollectionAssociation, ErasedApplicationDerivedRelationDefinition,
    WorthQueryPortableDerivedRelationParts,
};
mod effect_authoring;
mod effect_binding;
mod effect_marker_identity;
mod external_effect_correlation_family;
mod external_effect_protocol;
mod field_reference;
pub mod fragment;
mod graph_member;
pub use graph_member::{ApplicationGraphMemberMeaning, ApplicationGraphMemberSelector};
mod identifier_validation;
mod inbound_occurrence;
mod invariant;
mod member_closure;
mod member_identity_uniqueness;
mod member_provenance;
mod mutation_authoring;
mod mutation_description_validation;
mod mutation_intent_traits;
mod mutation_precondition;
mod mutation_precondition_authoring;
mod mutation_references;
mod operation_authorization;
mod operation_component_read;
mod operation_contract_cardinality;
mod operation_definition;
mod operation_marker_identity;
pub(crate) use operation_definition::AftermathAssociationAuthority;
mod operation_dependency_locus;
mod operation_program;
mod portable_schema;
mod principal_binding_authoring;
mod principal_binding_reference;
mod projected_member_domain;
pub use projected_member_domain::{
    ApplicationProjectedDomain, ApplicationProjectedMemberCaseRef,
    ApplicationProjectedMemberDomainDefinition, ApplicationProjectedMemberDomainDefinitionDenial,
    ApplicationProjectedMemberDomainRef, ErasedApplicationProjectedMemberDomainDefinition,
    FiniteCase, WorthQueryPortableProjectedMemberDomainParts,
};
mod query_member_closure;
#[cfg(test)]
pub(crate) use query_member_closure::validate_application_query_members;
mod read_authoring;
mod references;
mod relation_aspect;
mod relation_integrity;
mod resource_member_closure;
pub use relation_aspect::{
    ApplicationRelationAspectDefinitionDenial, ApplicationRelationFieldDefinition,
    ErasedApplicationRelationAspectDefinition, WorthQueryPortableRelationAspectParts,
};
pub use relation_integrity::ApplicationRelationGraphLaws;
mod relation_family;
pub use relation_family::{ApplicationRelationFamily, ApplicationRelationFamilyMember};

mod root_path_closure;
pub(crate) use relation_integrity::ApplicationRelationLawMeaning;
mod schema_identity;
mod schema_member;
mod schema_read_closure;
mod shape;
mod signing_provenance;
mod signing_supersession;
pub use signing_provenance::{
    ApplicationSigningEntityCoordinates, ApplicationSigningGraphSubjectDependency,
    ApplicationSigningGraphSubjectProvenance, ApplicationSigningGraphSubjectProvenanceBinding,
    ApplicationSigningGraphSubjectProvenanceParts, ApplicationSigningProvenance,
    ApplicationSigningProvenanceBinding, ApplicationSigningProvenanceEncoding,
    ApplicationSigningProvenanceMetadata, ApplicationSigningProvenanceParts,
    ApplicationSigningProvenanceValueBinding, ApplicationSigningSubjectDependency,
    ApplicationSigningSubjectObservedFieldVersion, ApplicationSigningSubjectProvenance,
    ApplicationSigningSubjectProvenanceBinding, ApplicationSigningSubjectProvenanceParts,
    ApplicationSigningSubjectSelectionDependency,
};
pub use signing_supersession::{
    ApplicationSigningSupersession, ApplicationSigningSupersessionBinding,
    ApplicationSigningSupersessionParts,
};
mod value_binding;
pub use value_binding::UnitApplicationValueBinding;
mod values;

#[cfg(test)]
mod application_query_control_identity_tests;
#[cfg(test)]
mod application_query_identity_tests;
#[cfg(test)]
mod application_query_lifecycle_identity_tests;
#[cfg(test)]
mod capability_member_closure_tests;
#[cfg(test)]
mod external_effect_closure_tests;
#[cfg(test)]
mod field_presence_tests;
#[cfg(test)]
mod generic_marker_affinity_tests;
#[cfg(test)]
mod operation_contract_cardinality_tests;
#[cfg(test)]
mod portable_member_identity_tests;
#[cfg(test)]
mod preimage_canonical_identity_tests;
#[cfg(test)]
mod relation_integrity_tests;
#[cfg(test)]
mod stable_aspect_identity_tests;
#[cfg(test)]
mod unique_field_tests;
#[cfg(test)]
mod value_binding_tests;

pub use authoring_context::{
    ApplicationSchemaAuthoringContext, ApplicationSchemaAuthoringDenial,
    ApplicationSchemaAuthoringDenialKind,
};
pub use authorization_path_components::{
    application_authorization_path_canonical_components,
    ApplicationAuthorizationPathCanonicalComponent,
};
pub use authorization_policy::{
    ApplicationAuthorizationActor, ApplicationAuthorizationComparison,
    ApplicationAuthorizationCondition, ApplicationAuthorizationFieldConditions,
    ApplicationAuthorizationFieldConstraint, ApplicationAuthorizationPath,
    ApplicationAuthorizationPathBuilder, ApplicationAuthorizationPathEffect,
    ApplicationAuthorizationPathSet, ApplicationAuthorizationPredicate,
    ApplicationAuthorizationReadSide, ApplicationAuthorizationRule,
    ApplicationAuthorizationStepPlan, ApplicationAuthorizationTransitiveDepth,
    ApplicationAuthorizationTraversal, ApplicationAuthorizationTraversalDirection,
    ApplicationAuthorizationTraversalMode, ApplicationOrderFaithfulBinding, AuthoredPath,
    ExactPath, NoActor, PrincipalActor,
    WorthQueryPortableApplicationAuthorizationFieldConstraintParts,
    WorthQueryPortableApplicationAuthorizationPathParts,
    WorthQueryPortableApplicationAuthorizationPredicateParts,
    WorthQueryPortableApplicationAuthorizationTraversalParts, DECLARED_DEGREE_PLAN_BOUND,
};
pub use authorization_roles::{
    ApplicationAbilityVocabulary, ApplicationRoleMatrix, ApplicationValueVocabulary,
};
pub use authorization_rule_denial::ApplicationAuthorizationRuleDenial;
pub use binding_context::ApplicationBindingContext;
pub use binding_identity::ApplicationSchemaBindingIdentity;
pub use capabilities::{
    ApplicationFieldUnit, ApplicationUnitMarker, CreatableBy, DeclaredApplicationUnit,
    EqualityCapable, EqualityPosture, EqualityPredicate, NoApplicationUnit, NoEqualityPredicate,
    OperationCreates, OperationDeletes, OperationEmits, OperationExpectsFact,
    OperationExpectsVersion, OperationLinks, OperationReads, OperationRemovesAspects,
    OperationRequiresAbility, OperationUnlinks, OperationWrites, ReadOnly, ReadWrite,
    WritableCapability, WritePosture,
};
pub use component_set::{
    ApplicationComponentSetDefinition, ApplicationComponentSetMeaning, ApplicationComponentSetRef,
    Projected, Stored, WorthQueryPortableApplicationComponentSetParts,
};
pub use contribution::{
    ApplicationSchemaComposition, ApplicationSchemaContribution,
    ApplicationSchemaContributionDenial, ApplicationSchemaContributionIdentity,
    ApplicationSchemaContributionProvenance, ApplicationSchemaContributionRef,
};
pub use declaration::{
    ApplicationSchema, ApplicationSchemaDeclaration, ApplicationSchemaDeclarationBuilder,
    ErasedApplicationSchemaDeclaration,
};
pub use declaration_denial::ApplicationSchemaDeclarationDenial;
pub use declared_operation::ApplicationDeclaredOperation;
pub use effect_authoring::{TypedEffectIntent, TypedEffectIntentBuilder};
pub use effect_binding::{
    ApplicationExternalEffectBinding, ApplicationExternalEffectPayloadProjection,
};
pub use effect_marker_identity::ApplicationEffectMarkerIdentity;
pub use external_effect_correlation_family::WorthQueryExternalEffectCorrelationFamily;
pub use external_effect_protocol::ApplicationExternalEffectProtocol;
pub use field_reference::ApplicationEntityMarkerIdentity;
pub use inbound_occurrence::{
    ApplicationInboundOccurrenceBinding, ApplicationInboundOccurrenceLimits,
    ApplicationInboundOccurrenceProtocol,
};
pub use invariant::{
    ApplicationInvariantCostPosture, ApplicationInvariantDefinition,
    ApplicationInvariantEnforcement, ApplicationInvariantExecutionPoint, ApplicationInvariantGroup,
    ApplicationInvariantMarkerIdentity, ApplicationInvariantOperationalContract,
    ApplicationInvariantRef, ApplicationInvariantScopeTarget, RelationalInvariantWorkBudget,
    PRIMARY_RELATIONAL_PROVIDER,
};
pub use member_provenance::ApplicationSchemaMemberProvenance;
pub use mutation_authoring::{
    TypedMutationIntent, TypedMutationIntentBuilder, TypedMutationWrite, TypedOperationBuilder,
    TypedRelationMutation,
};
pub use mutation_precondition::{
    ApplicationMutationPreconditionFamily, ApplicationMutationPreconditionTarget,
    TypedMutationPrecondition, TypedMutationPreconditions,
};
pub use operation_authorization::{
    ApplicationOperationAuthorization, AuthorizationMode, PrincipalOnly, RequiresAbilities,
};
pub use operation_component_read::{
    ApplicationOperationComponentReadDefinition, ApplicationOperationComponentReadMeaning,
    WorthQueryPortableOperationComponentReadParts,
};
pub use operation_definition::{
    ApplicationBodyRelationKey, ApplicationOperationBody, ApplicationOperationBodyAuthoringDenial,
    ApplicationOperationBodyBuilder, ApplicationOperationBodyCaptureRole,
    ApplicationOperationBodyChildCreation, ApplicationOperationBodyChildCreationBuilder,
    ApplicationOperationBodyCreatedField, ApplicationOperationBodyCreation,
    ApplicationOperationBodyCreationBuilder, ApplicationOperationBodyCreationLink,
    ApplicationOperationBodyCreationLinkDirection, ApplicationOperationBodyCreationLinkPosture,
    ApplicationOperationBodyCreationLinkSource, ApplicationOperationBodyCreationPathLink,
    ApplicationOperationBodyEffectEmission, ApplicationOperationBodyEffectPayload,
    ApplicationOperationBodyEffectRecipe, ApplicationOperationBodyEnrollment,
    ApplicationOperationBodyEvaluationSnapshot, ApplicationOperationBodyExpression,
    ApplicationOperationBodyExternalEffectRecipe, ApplicationOperationBodyExternalEmission,
    ApplicationOperationBodyExternalPayloadSource, ApplicationOperationBodyOutput,
    ApplicationOperationBodyOutputTarget, ApplicationOperationBodyOwnedSelectionRetirement,
    ApplicationOperationBodyPathFieldSource, ApplicationOperationBodyPathInputExpectation,
    ApplicationOperationBodyPathValueAssignment, ApplicationOperationBodyProgram,
    ApplicationOperationBodyReferenceInput, ApplicationOperationBodyReferenceInputMode,
    ApplicationOperationBodyRelatedFieldSource, ApplicationOperationBodyRequirement,
    ApplicationOperationBodyRequirementDenial, ApplicationOperationBodyRequirementDirection,
    ApplicationOperationBodyRequirementExpression, ApplicationOperationBodyRequirementOperand,
    ApplicationOperationBodyRequirementOperands, ApplicationOperationBodyRequirementProgram,
    ApplicationOperationBodyRequirementSource, ApplicationOperationBodyScopeField,
    ApplicationOperationBodySigningLifecycleSpec, ApplicationOperationBodySigningSpec,
    ApplicationOperationBodySuccession, ApplicationOperationBodySuccessionOutputMatch,
    ApplicationOperationBodyValue, ApplicationOperationBodyValueProgram,
    ApplicationOperationBodyValueSnapshot, ApplicationOperationDefinition,
    ApplicationOperationDefinitionBuilder, ApplicationSigningEvidenceRef,
    ApplicationSigningEvidenceSource, InputMember, TypedApplicationOperationBodyBuilder,
    TypedApplicationOperationBodyCreationBuilder,
};
pub use operation_dependency_locus::ApplicationOperationDependencyLocus;
pub use operation_marker_identity::ApplicationOperationMarkerIdentity;
pub use portable_schema::{
    observe_portable_application_schema_reconstruction_work,
    validate_portable_application_schema_freshly,
    validate_portable_application_schema_freshly_with_work,
    WorthQueryPortableApplicationSchemaParts, WorthQueryPortableApplicationSchemaReadmissionWork,
    WorthQueryPortableApplicationSchemaRecord,
    WorthQueryPortableApplicationSchemaWorkObservationDenial,
};
pub use principal_binding_authoring::{
    ApplicationPrincipalBindingRequirements, ApplicationPrincipalIdentityRequirement,
    ApplicationPrincipalMappingIdentityRequirement, ApplicationPrincipalMappingStatusRequirement,
    ApplicationPrincipalTargetRequirement,
};
pub use principal_binding_reference::ApplicationPrincipalBindingRef;
pub use read_authoring::{
    TypedEqualityPredicate, TypedProjection, TypedReadDeclaration, TypedReadDeclarationBuilder,
    TypedTraversal,
};
pub use references::{
    ApplicationAbilityRef, ApplicationEffectRef, ApplicationEntityRef, ApplicationOperationRef,
    ApplicationPolicyRef, ApplicationRelationRef, ApplicationUnitRef,
};
pub use relation_integrity::{
    ApplicationOwnedChildKey, ApplicationRelationCardinality,
    ApplicationRelationCrossContextPolicy, ApplicationRelationDeletionPolicy,
    ApplicationRelationEndpoints, ApplicationRelationIntegrity, ApplicationRelationIntegrityRecord,
    ApplicationRelationMinimumReachability, ApplicationRelationMinimumReachabilityRecord,
    ApplicationRelationOwnership, ApplicationRelationOwnershipDenial,
    ApplicationRelationOwnershipRecord, ApplicationRelationRecursion,
    ApplicationRelationRecursionRecord, ApplicationRelationUniquenessScope,
    UNINDEXED_TRANSITIVE_DEPTH_CEILING,
};
pub use schema_identity::ApplicationSchemaIdentity;
pub use schema_member::{
    ApplicationOperationDecisionReadTarget, ApplicationOperationProgramTarget,
    ApplicationSchemaMember,
};
pub use shape::{
    ApplicationAspectMeaningChange, ApplicationAspectMeaningPredecessorDenial,
    ApplicationAspectValueMeaning, ApplicationFieldValueMeaning, ApplicationValueMeaningDenial,
};
#[doc(hidden)]
pub use value_binding::{
    BinaryColumnField, BinaryColumnReader, BinaryColumnShape, BinaryColumnWriter,
    DerivedBinaryColumn, DerivedBinaryDelegate,
};
pub use value_binding::{
    decode_application_binary_value, decode_application_canonical_value,
    decode_application_canonical_value_with_admission, decode_application_document,
    decode_canonical_value, decode_canonical_value_with_admission,
    decode_delegated_canonical_value, decode_delegated_canonical_value_with_admission,
    encode_application_binary_value, encode_application_document, encode_canonical_value,
    encode_delegated_canonical_value, encode_stored_canonical_value, value_decode_error,
    worth_binary_checked_wire_bytes, ApplicationCanonicalValueContract,
    ApplicationCanonicalValueReference, ApplicationCanonicalValueReferenceParts,
    ApplicationDeclaredInputMember, ApplicationEncodedScalarValue, ApplicationFieldBindingLocus,
    ApplicationFieldBindingOwnerKind, ApplicationFieldBindingRecipe, ApplicationFrameIdentity,
    ApplicationIdentityScalarValueBinding, ApplicationNativeInputAdmissionDenial,
    ApplicationNativeInputDecodeProfile, ApplicationNativeInputDecodeResources,
    ApplicationReadableScalarValueBinding, ApplicationScalarValueBinding,
    ApplicationSignedAggregateValueBinding, ApplicationStructuredValueBinding,
    ApplicationUnitIdentity, ApplicationValueDecodeAvailable, ApplicationValueDecodeDenial,
    ApplicationValueDecodePosture, ApplicationValueDecodeUnavailable, ApplicationValueEncodeDenial,
    ApplicationValueIdentityPosture, ApplicationValueIsIdentity, ApplicationValueIsNotIdentity,
    ApplicationValueSignedAggregateAvailable, ApplicationValueSignedAggregatePosture,
    ApplicationValueSignedAggregateUnavailable, ApplicationValueValidationDenial, ArrayDelegate,
    BinaryValueDelegate, BinaryValueWriter, BoolApplicationValueBinding, BoundaryProtocolIdentity,
    BoundaryProtocolVersion, BoxDelegate, CanonicalDateApplicationValueBinding,
    CanonicalDocumentCodec, CanonicalF32ApplicationValueBinding,
    CanonicalF64ApplicationValueBinding, CanonicalRecordFormat,
    CanonicalTimeApplicationValueBinding, CanonicalTimestampApplicationValueBinding,
    CanonicalTimestampTzApplicationValueBinding, CanonicalValue, CanonicalValueSeed,
    ContentRefApplicationValueBinding, DelegatedValueSeed, EntityRefApplicationValueBinding,
    ErasedApplicationSignedAggregateDecode, ErasedApplicationValueAdmittedDecode,
    ErasedApplicationValueDecode, ErasedApplicationValueEncode, ErasedApplicationValueValidation,
    I16ApplicationValueBinding, I32ApplicationValueBinding, I64ApplicationValueBinding,
    I8ApplicationValueBinding, InlineBytesApplicationValueBinding,
    InternedStringApplicationValueBinding, NamedTargetApplicationValueBinding, OptionalDelegate,
    PairDelegate, SequenceDelegate, StringApplicationValueBinding, U16ApplicationValueBinding,
    U32ApplicationValueBinding, U64ApplicationValueBinding, U8ApplicationValueBinding,
    UsizeDelegate, UuidApplicationValueBinding, ValueCodecDenial, ValueDecodeAdmission,
    ValueDecodeBounds, ValueDelegate, ValueFieldDefinition, ValuePrimitive, ValueSeedDelegate,
    ValueShape, ValueShapeBody, ValueShapeDefinition, ValueShapeEdge, ValueTaggedVariantDefinition,
    ValueVariantDefinition, WorthBinaryWireField, WorthQueryDefaultValueBinding,
    WorthQueryNameApplicationValueBinding, WorthValue,
};
pub use values::{
    DeclaredApplicationFieldValue, OptionalApplicationFieldValue, RequiredApplicationFieldValue,
};
pub use worth_foundational::facade::AspectValue as ApplicationValue;
pub use worth_foundational::facade::{AspectContractRevision, AspectIdentity};
pub use worth_foundational::facade::{
    KeyVersion, KmsScopeName, SecretDigest, SecretField, SecretFieldSummary, SecretInput,
    SecretInputDenial,
};

pub use worth_foundational::FieldRequirement as ApplicationFieldPresence;
pub mod observed;
