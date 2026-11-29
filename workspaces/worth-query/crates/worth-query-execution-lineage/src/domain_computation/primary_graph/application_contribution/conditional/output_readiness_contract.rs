use worth_query_declaration::facade::{
    canonicalization::CanonicalQueryBundle,
    domain_computation::WorthQueryCancellationSafePointFamily,
};
use worth_query_installation::facade as domain;
pub mod typed;
use super::super::native_field_contract::FieldExpectation;
pub use typed::{WorthQueryOutputReadinessContract, WorthQueryReadinessFieldUse};

/// Domain facts needed to declare Query's standard derived-output readiness operation.
pub struct WorthQueryOutputReadinessContractBuilder {
    identity: domain::WorthQueryDomainOperationIdentity,
    node_identity: String,
    native_projection: domain::WorthQueryOperationNativeProjectionContract,
    canonical_query: CanonicalQueryBundle,
    semantic_reads: Vec<domain::WorthQueryOperationNativeProjectionContract>,
    dependencies: Vec<domain::WorthQuerySemanticTruthDependency>,
    readiness_dependencies: Vec<domain::WorthQuerySemanticTruthDependency>,
    output_equivalence: domain::WorthQueryOutputEquivalenceRequirement,
    projection_role: domain::WorthQueryOperationProjectionRole,
    strategy: domain::WorthQueryExecutionStrategyName,

    lowering_family: String,
    fields: Vec<FieldExpectation>,
    delivery_fields: std::collections::BTreeSet<
        worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus,
    >,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryOutputReadinessContractDenial {
    detail: String,
    locus:
        Option<worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus>,
}

impl From<super::super::native_field_contract::NativeFieldContractDenial>
    for WorthQueryOutputReadinessContractDenial
{
    fn from(denial: super::super::native_field_contract::NativeFieldContractDenial) -> Self {
        Self {
            locus: Some(denial.locus),
            detail: denial.detail,
        }
    }
}

impl WorthQueryOutputReadinessContractDenial {
    pub fn from_detail(detail: impl Into<String>) -> Self {
        Self {
            locus: None,
            detail: detail.into(),
        }
    }

    pub fn field_locus(
        &self,
    ) -> Option<&worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus>
    {
        self.locus.as_ref()
    }
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryOutputReadinessContractDenial, "query.output.readiness_contract", "The output readiness contract was refused.",
    match { Self { .. } => (InvalidInput) }
);

impl WorthQueryOutputReadinessContractBuilder {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        identity: domain::WorthQueryDomainOperationIdentity,
        node_identity: impl Into<String>,
        native_projection: domain::WorthQueryOperationNativeProjectionContract,
        canonical_query: CanonicalQueryBundle,
        projection_role: domain::WorthQueryOperationProjectionRole,
        strategy: domain::WorthQueryExecutionStrategyName,

        lowering_family: impl Into<String>,
    ) -> Self {
        Self {
            identity,
            node_identity: node_identity.into(),
            native_projection,
            canonical_query,
            semantic_reads: Vec::new(),
            dependencies: Vec::new(),
            readiness_dependencies: Vec::new(),
            output_equivalence: domain::WorthQueryOutputEquivalenceRequirement::ExactCanonicalValue,
            projection_role,
            strategy,

            lowering_family: lowering_family.into(),
            fields: Vec::new(),
            delivery_fields: std::collections::BTreeSet::new(),
        }
    }

    pub fn semantic_reads(
        mut self,
        reads: impl IntoIterator<Item = domain::WorthQueryOperationNativeProjectionContract>,
    ) -> Self {
        self.semantic_reads.extend(reads);
        self
    }

    pub fn dependencies(
        mut self,
        dependencies: impl IntoIterator<Item = domain::WorthQuerySemanticTruthDependency>,
    ) -> Self {
        self.dependencies.extend(dependencies);
        self
    }

    pub fn readiness_dependencies(
        mut self,
        dependencies: impl IntoIterator<Item = domain::WorthQuerySemanticTruthDependency>,
    ) -> Self {
        self.readiness_dependencies.extend(dependencies);
        self
    }

    /// Declare the output equivalence used by Signal when the derived value
    /// settles. A registered family requires a matching installed comparator.
    pub fn with_output_equivalence(
        mut self,
        requirement: domain::WorthQueryOutputEquivalenceRequirement,
    ) -> Self {
        self.output_equivalence = requirement;
        self
    }

    pub fn build<D, O, F>(
        self,
    ) -> Result<
        domain::WorthQueryDomainOperationDefinition<D, O, F>,
        WorthQueryOutputReadinessContractDenial,
    > {
        if !self.fields.is_empty() {
            return Err(denial(
                "typed readiness fields must remain in build_typed's package contract",
            ));
        }
        if self.dependencies.is_empty() || self.readiness_dependencies.is_empty() {
            return Err(denial(
                "output readiness requires delivery and readiness dependencies",
            ));
        }
        let node = readiness_node(
            &self.node_identity,
            self.dependencies,
            self.readiness_dependencies,
            self.output_equivalence,
            self.projection_role.clone(),
        )?;
        let resources = resource_contract(self.strategy)?;
        Ok(domain::WorthQueryDomainOperationDefinition::new(
            self.identity,
            domain::WorthQueryDomainOperationSemanticClosure {
                parameters: domain::WorthQueryOperationParameterContract::NotRequired,
                native_projection: self.native_projection,
                canonical_query: self.canonical_query,
                collection: domain::WorthQueryOperationCollectionContract::NotCollection,
                required_capabilities: Vec::new(),
                required_domains: Vec::new(),
                workflow: domain::WorthQueryOperationWorkflowContract::NotRequired,
                evidence: domain::WorthQueryDomainEvidenceContract::not_required(),
                conditional_nodes: vec![node],
                graph_reads: domain::WorthQueryOperationGraphReadContract::DeclaredDomain {
                    roles: vec![domain::WorthQueryDomainOperationGraphReadRole {
                        role: "primary".into(),
                        participation:
                            domain::WorthQueryOperationGraphParticipation::PrimaryLogicalGraph,
                        access: domain::WorthQueryOperationGraphAccess::Project,
                        semantic_reads: self.semantic_reads,
                    }],
                },
                decision_facts: domain::WorthQueryOperationDecisionFactContract::NotRequired,
                touches: domain::WorthQueryOperationTouchContract::NotRequired,
                effects: domain::WorthQueryOperationEffectContract::NotRequired,
                invariants: domain::WorthQueryOperationInvariantContract::NotRequired,
                invariant_execution: domain::WorthQueryInvariantExecutionContract::NotRequired,
                replay: domain::WorthQueryOperationReplayContract::ReExecutable,
                aftermath: None,
                lineage: domain::WorthQueryOperationLineageContract::NotRequired,
                promotion: domain::WorthQueryOperationPromotionContract::NotRequired,
                publication: domain::WorthQueryOperationPublicationContract::DerivedProjection {
                    projection_role: self.projection_role,
                },
                projection_consumption:
                    domain::WorthQueryOperationProjectionConsumptionContract::QueryReadAuthority,
                terminal: domain::WorthQueryOperationTerminalContract {
                    result_states: vec![domain::WorthQueryOperationResultState::Ready],
                    failure_classes: vec![domain::WorthQueryOperationFailureClass::Dependency],
                },
                cost: domain::WorthQueryOperationCostContract {
                    lookup: domain::WorthQueryOperationCostClass::Constant,
                    execution: domain::WorthQueryOperationCostClass::Constant,
                    result_width: domain::WorthQueryOperationCostClass::Constant,
                },
                resources,
                support: support_contract(),
                lowering: domain::WorthQueryOperationLoweringContract {
                    family: self.lowering_family,
                    deterministic: true,
                },
            },
        ))
    }
}

fn readiness_node(
    node_identity: &str,
    dependencies: Vec<domain::WorthQuerySemanticTruthDependency>,
    readiness_dependencies: Vec<domain::WorthQuerySemanticTruthDependency>,
    output_equivalence: domain::WorthQueryOutputEquivalenceRequirement,
    projection_role: domain::WorthQueryOperationProjectionRole,
) -> Result<
    domain::WorthQueryPortableConditionalNodeDeclaration,
    WorthQueryOutputReadinessContractDenial,
> {
    domain::WorthQueryPortableConditionalNodeDeclaration::declare(
        node_identity,
        domain::WorthQueryConditionalNodeRole::Computed,
    )
    .dependencies(dependencies)
    .outputs([domain::WorthQueryConditionalNodeOutput::OperationOutput { projection_role }])
    .required_context([domain::WorthQueryConditionalNodeContext::Snapshot])
    .evaluation(
        domain::WorthQueryConditionalEvaluationCondition::aspect_filtered(readiness_dependencies)
            .map_err(|error| denial(error.to_string()))?,
        domain::WorthQueryConditionalTrigger::DependencyChange,
    )
    .comparison(
        domain::WorthQueryComparatorRequirement::FoundationalContractEquivalence,
        output_equivalence,
    )
    .artifact_policy(
        domain::WorthQueryArtifactReuseEquivalence::DependencyAndOutputEquivalent,
        domain::WorthQueryMaintenancePosture::EagerOnEligibleInvalidation,
        domain::WorthQueryArtifactPosture::ReusableWhenEquivalent,
    )
    .output_relationship(domain::WorthQueryOutputRelationship::IsOperationOutput)
    .finish()
    .map_err(|error| denial(error.to_string()))
}

fn resource_contract(
    strategy: domain::WorthQueryExecutionStrategyName,
) -> Result<domain::WorthQueryExecutionResourceContract, WorthQueryOutputReadinessContractDenial> {
    let envelope = domain::WorthQueryExecutionResourceEnvelope::atomic(
        worth_query_declaration::facade::domain_computation::WorthQuerySemanticScaleRequest::selective(),
        worth_query_declaration::facade::domain_computation::WorthQueryResourceLimitRequest::selective(),
        WorthQueryCancellationSafePointFamily::new(domain::APPLICATION_EXECUTION_SAFE_POINT_FAMILY)
            .map_err(|error| denial(error.to_string()))?,
    );
    domain::WorthQueryExecutionResourceContract::declared([
        domain::WorthQueryExecutionStrategyContract::new(
            strategy,
            envelope,
            domain::WorthQueryExecutionProviderRequirements::new(
                domain::WorthQueryExecutionProviderFamily::new(
                    domain::APPLICATION_EXECUTION_PROVIDER_FAMILY,
                )
                .map_err(|error| denial(error.to_string()))?,
                domain::WorthQueryExecutionAccessProductFamily::new(
                    domain::APPLICATION_EXECUTION_ACCESS_PRODUCT_FAMILY,
                )
                .map_err(|error| denial(error.to_string()))?,
                domain::WorthQueryExecutionAllocatorFamily::new(
                    domain::APPLICATION_EXECUTION_ALLOCATOR_FAMILY,
                )
                .map_err(|error| denial(error.to_string()))?,
            ),
        ),
    ])
    .map_err(|error| denial(error.to_string()))
}

fn support_contract() -> domain::WorthQueryOperationSupportRequirements {
    let no = domain::WorthQuerySupportRequirement::NotRequired;
    let required = domain::WorthQuerySupportRequirement::Required;
    domain::WorthQueryOperationSupportRequirements {
        live: required,
        continuation: no,
        async_result_state: no,
        recovery: required,
        inspection: required,
        projection_consumption: required,
        dependency_impact: required,
        sharing: required,
        invalidation: required,
        collection_delivery: no,
        conditional_evaluation: required,
        conditional_comparator: required,
        conditional_trigger: required,
        conditional_temporal_or_on_demand: no,
    }
}

pub fn denial(detail: impl Into<String>) -> WorthQueryOutputReadinessContractDenial {
    WorthQueryOutputReadinessContractDenial {
        detail: detail.into(),
        locus: None,
    }
}
