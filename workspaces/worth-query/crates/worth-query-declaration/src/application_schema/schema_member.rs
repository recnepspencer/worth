#[cfg(test)]
pub(super) mod decision_read_comparisons;

use worth_foundational::facade::{AspectContractRevision, AspectIdentity, ScalarAspectType};

use crate::application_aftermath::PortableApplicationAftermathContract;
use crate::application_capability::ErasedApplicationCapabilityContract;
use crate::application_query::ErasedApplicationHistoryQueryDefinition;
use crate::application_query::ErasedApplicationQueryDefinition;
use crate::portable_identity::WorthQueryPortableTypeIdentity;

use super::authorization_policy::ApplicationAuthorizationPath;
use super::ApplicationRelationIntegrityRecord;
use super::WorthQueryExternalEffectCorrelationFamily;
use super::{ApplicationFieldPresence, ApplicationMutationPreconditionTarget};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum ApplicationOperationProgramTarget {
    Create {
        entity: String,
    },
    Delete {
        entity: String,
    },
    Write {
        entity: String,
        aspect: String,
        field: String,
    },
    Link {
        relation: String,
        from: String,
        to: String,
    },
    InitializeRelationField {
        relation: String,
        from: String,
        to: String,
        aspect: String,
        field: String,
    },
    WriteRelationField {
        relation: String,
        from: String,
        to: String,
        aspect: String,
        field: String,
    },
    Unlink {
        relation: String,
        from: String,
        to: String,
    },
    Emit {
        effect: String,
    },
    RemoveAspect {
        entity: String,
        aspect: String,
    },
    InitializeField {
        entity: String,
        aspect: String,
        field: String,
    },
}

#[derive(Clone, Debug, Eq)]
#[cfg_attr(not(test), derive(PartialEq, Ord, PartialOrd))]
pub enum ApplicationOperationDecisionReadTarget {
    ManagedIndex {
        parent: crate::application_query::ApplicationQueryBindingReference,
    },
    /// The Parent read at a peer scope: any `member` that shares an `owner`
    /// with the operation scope through `relation`
    /// (`owner -relation-> operation scope` and `owner -relation-> peer`).
    /// The operation's own scope stays governed by `ManagedIndex`.
    SharedOwnerManagedIndex {
        parent: crate::application_query::ApplicationQueryBindingReference,
        relation: String,
        owner: String,
        member: String,
    },
    Entity {
        entity: String,
    },
    Field {
        entity: String,
        aspect: String,
        field: String,
    },
    Relation {
        relation: String,
        from: String,
        to: String,
    },
    RelationField {
        relation: String,
        from: String,
        to: String,
        aspect: String,
        field: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum ApplicationSchemaMember {
    OperationReadingScopePath {
        operation: String,
        path: crate::application_query::ApplicationQueryRootPathMeaning,
    },
    DecisionReadScope {
        definition: super::ApplicationDecisionReadScopeMeaning,
    },
    OperationDecisionReadScope {
        operation: String,
        scope: String,
    },
    ContentFormat {
        declaration: super::ApplicationContentFormatDeclaration,
    },
    InvariantManagedIndexSource {
        invariant: String,
        execution_point: super::ApplicationInvariantExecutionPoint,
        requirement: crate::application_query::ApplicationInvariantManagedIndexSource,
    },
    ManagedIndex {
        definition: crate::application_query::ErasedApplicationManagedIndexDefinition,
    },
    ApplicationResource {
        definition: crate::application_resource::ErasedApplicationResourceDefinition,
    },
    ApplicationMutation {
        description: crate::application_operation::ApplicationMutationDescription,
    },
    ApplicationInvariant {
        invariant: String,
        major: u16,
        minor: u16,
        execution_point: super::ApplicationInvariantExecutionPoint,
        maximum_work_units: Option<std::num::NonZeroU64>,
        enforcement: super::ApplicationInvariantEnforcement,
        required_groups: Vec<super::ApplicationInvariantGroup>,
        read_closure: Vec<super::ApplicationInvariantScopeTarget>,
        applicability: Vec<super::ApplicationInvariantScopeTarget>,
        provider: String,
        cost_posture: super::ApplicationInvariantCostPosture,
    },
    Entity {
        entity: String,
    },
    Aspect {
        absence: worth_foundational::facade::AbsenceLaw,
        entity: String,
        aspect: String,
        identity: AspectIdentity,
        revision: AspectContractRevision,
    },
    Field {
        entity: String,
        aspect: String,
        field: String,
        presence: ApplicationFieldPresence,
        scalar_family: ScalarAspectType,
        value_type: String,
        canonical: Option<super::ApplicationCanonicalValueContract>,
        content_format: Option<[u8; 32]>,
        unit: Option<String>,
        frame: Option<String>,
        writable: bool,
        equality_queryable: bool,
        /// No two live entities of the kind hold one value of this field.
        /// Requires `equality_queryable`: the equality index is the lookup.
        unique: bool,
    },
    Relation {
        relation: String,
        from: String,
        to: String,
        integrity: ApplicationRelationIntegrityRecord,
    },
    RelationAspect {
        definition: super::ErasedApplicationRelationAspectDefinition,
    },
    DerivedRelation {
        definition: super::ErasedApplicationDerivedRelationDefinition,
    },
    RuleReadableCollection {
        association: super::ApplicationRuleReadableCollectionAssociation,
    },
    OperationDerivedRead {
        operation: String,
        relation: String,
    },
    ComponentSet {
        definition: super::ApplicationComponentSetMeaning,
    },
    DerivedComponentSet {
        definition: super::ApplicationDerivedComponentSetMeaning,
    },
    OperationComponentRead {
        definition: super::ApplicationOperationComponentReadMeaning,
    },
    PrincipalBinding {
        binding: String,
        global_source: Option<String>,
        mapping_entity: String,
        identity_aspect: String,
        identity_field: String,
        status_aspect: String,
        status_field: String,
        target_relation: String,
        principal_entity: String,
        principal_identity_aspect: String,
        principal_identity_field: String,
        principal_identity_scalar_family: ScalarAspectType,
        principal_identity_value_type: String,
    },
    ApplicationQuery {
        definition: ErasedApplicationQueryDefinition,
    },
    ApplicationHistoryQuery {
        definition: ErasedApplicationHistoryQueryDefinition,
    },
    ApplicationQueryInspection {
        definition: crate::application_query::ErasedApplicationQueryInspectionDefinition,
    },
    ApplicationCapability {
        contract: ErasedApplicationCapabilityContract,
    },
    ApplicationCapabilityContext {
        context: String,
        context_type: WorthQueryPortableTypeIdentity,
    },
    ApplicationCapabilityContextEntitySlot {
        context: String,
        context_type: WorthQueryPortableTypeIdentity,
        slot: String,
        slot_type: WorthQueryPortableTypeIdentity,
        entity: String,
    },
    ApplicationCapabilityProvenance {
        provenance: String,
        provenance_type: WorthQueryPortableTypeIdentity,
    },
    Operation {
        operation: String,
        input_type: WorthQueryPortableTypeIdentity,
    },
    OperationProgram {
        operation: String,
        target: ApplicationOperationProgramTarget,
    },
    OperationBody {
        operation: String,
        body: super::ApplicationOperationBodyProgram,
    },
    OperationDecisionRead {
        operation: String,
        target: ApplicationOperationDecisionReadTarget,
    },
    OperationMutationPrecondition {
        operation: String,
        target: ApplicationMutationPreconditionTarget,
    },
    OperationProjectionWorkBudget {
        operation: String,
        maximum_work_units: usize,
    },
    /// The operation escapes the runtime into a named external correlation
    /// family. Absence of this member means the operation declares no external
    /// effect and pays nothing for one.
    OperationExternalEffect {
        operation: String,
        effect: String,
        rust_payload_type: WorthQueryPortableTypeIdentity,
        protocol: super::ApplicationExternalEffectProtocol,
        maximum_payload_bytes: u64,
        correlation_family: WorthQueryExternalEffectCorrelationFamily,
    },
    /// Optional inbound completion contract for the exact outbound effect of
    /// the same operation. The old external-effect record stays unchanged.
    OperationInboundOccurrence {
        operation: String,
        effect: String,
        protocol: super::ApplicationInboundOccurrenceProtocol,
        source_identity: String,
        limits: super::ApplicationInboundOccurrenceLimits,
        completion_operation: Option<String>,
    },
    /// Declared aftermath contract for one mutation operation.
    ///
    /// Absence means the operation carries no aftermath. Installation compiles
    /// this member into the operation's installed contracts; callers never
    /// supply an installed aftermath identity.
    OperationAftermath {
        operation: String,
        contract: PortableApplicationAftermathContract,
    },
    Policy {
        policy: String,
    },
    Ability {
        ability: String,
        scope_entity: String,
    },
    OperationPrincipalOnly {
        operation: String,
    },
    OperationAbility {
        operation: String,
        ability: String,
        scope_entity: String,
    },
    AbilityPolicy {
        ability: String,
        scope_entity: String,
        policy: String,
        paths: Vec<ApplicationAuthorizationPath>,
    },
    /// Opt-in full materialization of one hot ability's allow path: the
    /// (principal, scope) pairs it reaches are kept as a maintained index
    /// named `index`; past `max_pairs` it is over budget and the path is
    /// evaluated step by step. Validation requires a single
    /// allow path of single steps and transitive steps over relations that
    /// declare a reachability closure no deeper than the step.
    AbilityMaterialization {
        ability: String,
        index: String,
        max_pairs: u64,
    },
    Unit {
        unit: String,
    },
    Effect {
        effect: String,
        payload_type: WorthQueryPortableTypeIdentity,
    },
    ProjectedMemberDomain {
        definition: super::ErasedApplicationProjectedMemberDomainDefinition,
    },
    /// Explicit physical scalar storage for the sole Required child of an aspect.
    ScalarAspectField {
        entity: String,
        aspect: String,
        field: String,
    },
    /// Declared persistent name scheme validated and lowered at installation.
    ApplicationNameScheme {
        definition: crate::application_naming::ErasedApplicationNameScheme,
    },
    /// Declared persistent group name scheme with continuity rules validated
    /// and lowered at installation.
    ApplicationGroupNameScheme {
        definition: crate::application_naming::ErasedApplicationGroupNameScheme,
    },
}

impl ApplicationSchemaMember {
    /// One operation's declared read, program or precondition: the members an
    /// operation access projection registers.
    pub(super) fn is_operation_access(&self) -> bool {
        matches!(
            self,
            Self::OperationDecisionRead { .. }
                | Self::OperationProgram { .. }
                | Self::OperationMutationPrecondition { .. }
        )
    }
}
