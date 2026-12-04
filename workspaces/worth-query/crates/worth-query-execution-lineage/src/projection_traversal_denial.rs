/// Why a relation traversal or mutation-target request in an invariant
/// projection was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInvariantProjectionTraversalDenialKind {
    /// The actual pinned logical source refused without returning partial data.
    DerivedSource(worth_relational::facade::runtime::StructuralWalkDenialKind),
    /// The caller's read request stopped.
    ReadExecution(
        Result<
            crate::domain_computation::WorthQueryProviderSessionDenialKind,
            crate::domain_computation::WorthQueryProviderSessionControlStopKind,
        >,
    ),
    ExecutionRequest(worth_query_execution_contracts::facade::WorthQueryAdvancementDenial),
    /// The relation is not installed.
    RelationNotInstalled,
    /// The actual installed relation does not declare the orbit law.
    NotOrbitRelation,
    /// The selected component set is not installed in this schema.
    ComponentSetNotInstalled,
    /// Native component membership and physical coupling topology disagree.
    InvalidComponent,
    /// A complete Native cohort has a member outside the admitted root selection.
    ComponentOutsideScope,
    /// Stored aggregate membership and complete successor topology disagree.
    InvalidOrbit,
    /// The selected snapshot does not contain this aggregate definition.
    AggregateDefinitionUnavailable,
    /// The selected snapshot does not contain this aggregate identity.
    AggregateIdentityUnavailable,
    /// The named aggregate is available only after the candidate is published.
    AggregatePublicationRequired,
    /// The stored identity or lineage is inconsistent, ambiguous or cyclic.
    InvalidAggregateLineage,
    /// The operation does not declare this target as a decision read.
    UndeclaredDecisionTarget,
    /// The entity identity came from a different projection authority.
    ForeignIdentity,
    /// The reader is not for an admitted operation, so it cannot mint mutation
    /// targets.
    MutationTargetUnavailable,
    /// A relation endpoint could not be read.
    EndpointUnavailable,
    /// The relation does not declare exactly one related entity on the requested
    /// side.
    CardinalityContractMismatch,
    /// The source has no target, although the relation declares exactly one.
    MissingTarget,
    /// The source has more than one target, although the relation declares exactly
    /// one.
    MultipleTargets,
    /// The target has no source, although the relation declares exactly one.
    MissingSource,
    /// The target has more than one source, although the relation declares exactly
    /// one.
    MultipleSources,
    /// The relation declares no `owned(key = ..)` child key.
    OwnedKeyNotDeclared,
    /// The supplied key is not a value of the declared key column.
    OwnedKeyRejected,
    /// The composite owned-key index cannot answer at this exact snapshot.
    OwnedKeyIndexUnavailable,
    /// The traversal exceeded the projection's work budget.
    WorkBudgetExceeded,
    /// The caller's depth or distinct-node bound prevented a complete walk.
    WalkBoundExhausted(crate::domain_computation::primary_graph::WorthQueryRelationWalkLimit),
}

/// Refusal of a relation traversal or mutation-target request in an invariant
/// projection.
///
/// [`Self::kind`] says why and [`Self::relation`] names the relation or
/// entity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryInvariantProjectionTraversalDenial {
    kind: WorthQueryInvariantProjectionTraversalDenialKind,
    relation: String,
}

impl WorthQueryInvariantProjectionTraversalDenial {
    pub const fn kind(&self) -> WorthQueryInvariantProjectionTraversalDenialKind {
        self.kind
    }

    pub fn relation(&self) -> &str {
        &self.relation
    }

    pub fn new(
        kind: WorthQueryInvariantProjectionTraversalDenialKind,
        relation: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            relation: relation.into(),
        }
    }

    pub fn cardinality_contract_mismatch(relation: impl Into<String>) -> Self {
        Self::new(
            WorthQueryInvariantProjectionTraversalDenialKind::CardinalityContractMismatch,
            relation,
        )
    }

    pub fn missing_target(relation: impl Into<String>) -> Self {
        Self::new(
            WorthQueryInvariantProjectionTraversalDenialKind::MissingTarget,
            relation,
        )
    }

    pub fn multiple_targets(relation: impl Into<String>) -> Self {
        Self::new(
            WorthQueryInvariantProjectionTraversalDenialKind::MultipleTargets,
            relation,
        )
    }

    pub fn missing_source(relation: impl Into<String>) -> Self {
        Self::new(
            WorthQueryInvariantProjectionTraversalDenialKind::MissingSource,
            relation,
        )
    }

    pub fn multiple_sources(relation: impl Into<String>) -> Self {
        Self::new(
            WorthQueryInvariantProjectionTraversalDenialKind::MultipleSources,
            relation,
        )
    }

    pub fn foreign_identity(entity: impl Into<String>) -> Self {
        Self::new(
            WorthQueryInvariantProjectionTraversalDenialKind::ForeignIdentity,
            entity,
        )
    }

    pub fn mutation_target_unavailable(entity: impl Into<String>) -> Self {
        Self::new(
            WorthQueryInvariantProjectionTraversalDenialKind::MutationTargetUnavailable,
            entity,
        )
    }
}

impl worth_execution::ChargedBytes for WorthQueryInvariantProjectionTraversalDenial {
    fn additional_charged_bytes(&self) -> u64 {
        let Self { kind: _, relation } = self;
        relation.capacity() as u64
    }
}

worth_query_admission::query_denial_report!(WorthQueryInvariantProjectionTraversalDenialKind, denial => {
    use worth_query_admission::query_denial_description as describe;
    use worth_execution::report::Disposition;
    let (class, disposition) = match denial {
        Self::DerivedSource(cause) => return describe!("query.invariant_traversal", from cause, "Invariant projection traversal was refused."),
        Self::ReadExecution(Ok(cause)) => return describe!("query.invariant_traversal", from cause, "Invariant projection traversal was refused."),
        Self::ReadExecution(Err(cause)) => return describe!("query.invariant_traversal", from cause, "Invariant projection traversal was refused."),
        Self::ExecutionRequest(cause) => return describe!("query.invariant_traversal", from cause, "Invariant projection traversal was refused."),
        Self::WorkBudgetExceeded | Self::WalkBoundExhausted(_) => (worth_execution::report::DenialClass::Exhausted, Disposition::Final),
        Self::RelationNotInstalled | Self::ComponentSetNotInstalled | Self::AggregateDefinitionUnavailable | Self::AggregateIdentityUnavailable => (worth_execution::report::DenialClass::NotFound, Disposition::Final),
        Self::AggregatePublicationRequired | Self::MutationTargetUnavailable | Self::EndpointUnavailable | Self::OwnedKeyIndexUnavailable => (worth_execution::report::DenialClass::Unavailable, Disposition::Final),
        Self::ComponentOutsideScope | Self::UndeclaredDecisionTarget | Self::ForeignIdentity => (worth_execution::report::DenialClass::Authorization, Disposition::Reauthorize),
        Self::OwnedKeyRejected => (worth_execution::report::DenialClass::InvalidInput, Disposition::CorrectInput),
        Self::OwnedKeyNotDeclared | Self::NotOrbitRelation | Self::CardinalityContractMismatch | Self::MissingTarget | Self::MultipleTargets | Self::MissingSource | Self::MultipleSources => (worth_execution::report::DenialClass::RelationLaw, Disposition::Final),
        Self::InvalidComponent | Self::InvalidOrbit | Self::InvalidAggregateLineage => (worth_execution::report::DenialClass::Defect, Disposition::Escalate),
    };
    worth_query_admission::integration::denial_report::DenialDescription::new(
        describe!(@code "query.invariant_traversal"), class, "Invariant projection traversal was refused.",
    ).with_disposition(disposition)
}; denial => match denial {
    Self::ReadExecution(Ok(cause)) => Some(cause),
    Self::ReadExecution(Err(cause)) => Some(cause),
    Self::ExecutionRequest(cause) => Some(cause),
    Self::DerivedSource(cause) => Some(cause),
    _ => None,
});

worth_query_admission::query_denial_report!(WorthQueryInvariantProjectionTraversalDenial, forwarding kind);
