use super::ApplicationOperationDependencyLocus;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplicationSchemaDeclarationDenial {
    ConflictingDecisionReadScope {
        scope: String,
    },
    UndeclaredDecisionReadScope {
        scope: String,
    },
    MissingDecisionReadScope {
        operation: String,
        scope: String,
    },
    /// A shared decision-read scope names a peer-scope Parent read; only the
    /// reading operation's own declaration can grant one.
    SharedScopePeerRead,
    InvalidCorrectionMechanism {
        correction: String,
        cause: crate::application_aftermath::DeclaredCorrectionMechanismDenial,
    },

    InvalidOperationBody {
        operation: String,
        cause: super::ApplicationOperationBodyAuthoringDenial,
    },
    InvalidQueryDefinition {
        owner: String,
        query: String,
        cause: crate::application_query::ApplicationQueryDefinitionDenial,
    },
    InvalidCorrectionDemand {
        correction: String,
        cause: crate::application_aftermath::DeclaredPreImageDemandDenial,
    },
    /// A recorded inverse would leave a field its source operation writes
    /// unreversed (a half-undo). Retain and restore the field, or grant the
    /// omission explicitly with `allow_omitted_reversal(Field)`.
    IncompleteCorrectionCoverage {
        operation: String,
        entity: String,
        aspect: String,
        field: String,
        gap: super::ApplicationCorrectionCoverageGap,
    },

    MissingReferencedMutation {
        operation: String,
        binding: String,
    },
    InvalidPrincipalBindingField {
        binding: String,
        field: super::ApplicationFieldBindingLocus,
    },
    InvalidCorrectionField {
        correction: String,
        field: super::ApplicationFieldBindingLocus,
    },
    /// A query scoped on a field of its own root selects that root by the
    /// field, so the field must be a key: declare it
    /// `#[worth_query(equality, unique)]` (or make it an immutable
    /// `read_only` identity). A mutable, non-unique field such as a status
    /// cannot select one root; to list the roots sharing a value, scope the
    /// query on another entity or filter by a parameter.
    RootScopedQueryRequiresKeyField {
        binding: String,
        query: String,
        field: Box<super::ApplicationFieldBindingLocus>,
    },
    ExtensionRelationMinimum {
        path: String,
    },
    UndeclaredExtensionEntity {
        path: String,
    },
    DuplicateExtensionMember {
        first: String,
        path: String,
    },
    DuplicateFragmentMember {
        path: String,
    },
    FragmentIdentityCollision {
        identity: u64,
        first: String,
        second: String,
    },
    InvalidRecord {
        path: String,
    },
    InvalidRecordRevision,
    DuplicateOneOfRow {
        entity: String,
        group: &'static str,
        row: &'static str,
    },
    InvalidRecordMember {
        path: String,
    },
    InvalidRecordField {
        field: super::ApplicationFieldBindingLocus,
    },
    InvalidIdentifier {
        identifier: String,
    },
    InvalidInvariantContract {
        invariant: String,
    },
    InvalidDecisionReadIdentity,
    InvalidCanonicalOrdering,
    DuplicateMember,
    ConflictingFieldBinding,
    InvalidContentFormat,
    DuplicateContentFormat,
    MissingContentFormat,
    InvalidContentField,
    InvalidContributionIdentity,
    DuplicateContributionIdentity,
    EmptyContributionClosure,
    InvalidContributionOrdering,
    InvalidContributionMemberOrdinal,
    OverlappingContributionClosure,
    IncompleteContributionClosure,
    InvalidApplicationMutationDescription,
    MissingApplicationMutationDependency,
    MissingEntity,
    MissingAspect,
    MissingUnit,
    UniqueFieldWithoutEqualityIndex,
    InvalidRelationIntegrity,
    /// An `owned(..)` relation declares no coherent single-owner key.
    InvalidRelationOwnership {
        relation: String,
        cause: super::ApplicationRelationOwnershipDenial,
    },
    InvalidComponentSet,
    InvalidManagedIndex {
        index: String,
        cause: crate::application_query::ApplicationManagedIndexDefinitionDenial,
    },
    UnsupportedInvariantSource {
        invariant: String,
        index: String,
    },
    InvalidProjectedMemberDomain {
        domain: String,
        cause: super::ApplicationProjectedMemberDomainDefinitionDenial,
    },
    InvalidOperationComponentRead,
    MissingPrincipalBindingDependency,
    DuplicateApplicationQuery,
    MissingApplicationQueryDependency,
    InvalidApplicationQuery,
    InvalidApplicationHistoryQuery,
    InvalidApplicationResource,
    MissingApplicationResourceDependency,
    DuplicateApplicationResource,
    MissingApplicationHistoryDependency,
    DuplicateApplicationHistoryQuery,
    InvalidApplicationQueryInspection,
    MissingApplicationQueryInspectionDependency,
    DuplicateApplicationQueryInspection,
    InvalidApplicationRelationAspect,
    InvalidApplicationDerivedRelation {
        relation: String,
        cause: super::ApplicationDerivedRelationDefinitionDenial,
    },
    MissingApplicationRelationAspectDependency,
    DuplicateApplicationCapability,
    MissingApplicationCapabilityDependency,
    InvalidApplicationCapability,
    /// Standing currentness without a standing holder (or the reverse), a
    /// standing grant that may be delegated or activated, or a self-grant
    /// rule on a delegable workflow-tenure grant.
    InvalidApplicationCapabilityTenure {
        capability: String,
    },
    /// A `require_active` binding names the grant kind, repeats a kind,
    /// exceeds the installed ceiling, or names a kind the resource path
    /// never crosses.
    InvalidApplicationCapabilityExtentStatus {
        capability: String,
    },
    /// An open grant validity bound is a standing grant's: a workflow-tenure
    /// grant may be delegated, and a child's window is proven inside its
    /// parent's only when both are closed.
    OpenApplicationCapabilityValidity {
        capability: String,
    },
    /// Governed elevation adds durations to its bounds, so it needs a
    /// Unix-epoch timeline; UTC-timestamp and local-date grants cannot elevate.
    UnsupportedApplicationCapabilityElevationTimeline {
        capability: String,
    },
    /// A declarative body links its own admitted principal as the grantee of
    /// a grant kind declared `forbid_self_grant`.
    SelfGrantingOperationBody {
        operation: String,
    },
    InvalidApplicationCapabilityDelegationActivationProgram,
    DelegationActivationIdentityNotUnique,
    DuplicateApplicationCapabilityContext,
    DuplicateApplicationCapabilityContextSlot,
    DuplicateApplicationCapabilityProvenance,
    MissingApplicationCapabilityContextDependency,
    MissingApplicationCapabilityProvenanceDependency,
    MissingOperationProgramDependency {
        operation: String,
        dependency: ApplicationOperationDependencyLocus,
    },
    MissingOperationDecisionReadDependency {
        operation: String,
        dependency: ApplicationOperationDependencyLocus,
    },
    MissingOperationMutationPreconditionDependency {
        operation: String,
        dependency: ApplicationOperationDependencyLocus,
    },
    InvalidOperationProjectionWorkBudget,
    DuplicateOperationExternalEffect,
    InvalidInboundCompletionOperation,
    DuplicateOperationAftermath,
    MissingAbilityDependency,
    MissingAbilityPolicyDependency,
    InvalidAbilityPolicy,
    /// An authorization rule (an ability path, a capability graph clause or
    /// a capability resource path) recurses deeper than a live walk is
    /// planned for over a relation that declares no maintained closure.
    /// `rule` names it (``ability `X` ``, ``capability `Y` ``). The fix is to
    /// declare a closure on the relation:
    /// `#[worth_query(relation, recursive(index = "<name>", max_depth = <n>, max_pairs = <m>))]`.
    RecursiveAuthorizationRelationRequiresIndex {
        relation: String,
        rule: String,
        max_depth: u32,
    },
    /// An ability opted in to full materialization cannot be materialized:
    /// `reason` says which requirement its declaration or allow path misses.
    InvalidAbilityMaterialization {
        ability: String,
        reason: &'static str,
    },
    /// A ReBAC rule could not lower; the cause names the authored path or condition.
    InvalidAuthorizationRule(super::ApplicationAuthorizationRuleDenial),
    PortableCanonicalSourceBytesBudgetExceeded {
        observed: u64,
        maximum: u64,
    },
    PortableCanonicalEntryBudgetExceeded {
        observed: u64,
        maximum: u64,
    },
}

impl std::fmt::Display for ApplicationSchemaDeclarationDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Self::RecursiveAuthorizationRelationRequiresIndex {
            relation,
            rule,
            max_depth,
        } = self
        {
            return write!(
                formatter,
                concat!(
                    "application schema declaration denied: {rule} recurses up to ",
                    "{max_depth} hops over relation `{relation}`, deeper than the {ceiling} hops a ",
                    "live walk is planned for, and `{relation}` declares no reachability closure; ",
                    "declare one: #[worth_query(relation, recursive(index = \"{relation}_closure\", ",
                    "max_depth = {max_depth}, max_pairs = <ceiling>))]",
                ),
                rule = rule,
                max_depth = max_depth,
                relation = relation,
                ceiling = super::UNINDEXED_TRANSITIVE_DEPTH_CEILING,
            );
        }
        if let Self::InvalidAbilityMaterialization { ability, reason } = self {
            return write!(
                formatter,
                concat!(
                    "application schema declaration denied: ability `{ability}` cannot be ",
                    "fully materialized: {reason}; a materialized ability has one allow path of ",
                    "single steps and transitive steps over relations that declare ",
                    "recursive(index = .., max_depth = .., max_pairs = ..) no deeper than the step",
                ),
                ability = ability,
                reason = reason,
            );
        }
        write!(formatter, "application schema declaration denied: {self:?}")
    }
}

impl std::error::Error for ApplicationSchemaDeclarationDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidApplicationDerivedRelation { cause, .. } => Some(cause),
            Self::InvalidAuthorizationRule(cause) => Some(cause),
            Self::InvalidOperationBody { cause, .. } => Some(cause),
            _ => None,
        }
    }
}

impl ApplicationSchemaDeclarationDenial {
    pub(crate) fn invalid_identifier(identifier: &str) -> Self {
        Self::InvalidIdentifier {
            identifier: identifier.to_owned(),
        }
    }

    pub(crate) fn program_body_dependency(operation: &str) -> Self {
        Self::MissingOperationProgramDependency {
            operation: operation.to_owned(),
            dependency: ApplicationOperationDependencyLocus::Body,
        }
    }

    pub(crate) fn decision_read_body_dependency(operation: &str) -> Self {
        Self::MissingOperationDecisionReadDependency {
            operation: operation.to_owned(),
            dependency: ApplicationOperationDependencyLocus::Body,
        }
    }
}
