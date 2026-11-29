pub use domain::{
    AbsenceLaw, AspectBinding, AspectContract, AspectContractRevision, AspectEvolutionPolicy,
    AspectIdentity, AspectKey, AspectMask, AuthoritativeAspectChangeKind, FieldDeclaration,
    FieldKey, FieldRequirement, ProjectionMask, ScalarAspectType, StructAspectShape,
};
use worth_query_host::facade::declaration::application_schema::fragment::select_field;
pub use worth_query_host::facade::declaration::domain_computation::{
    WorthQueryCancellationSafePointFamily, WorthQueryExecutionMode,
};
pub use worth_query_host::facade::declaration::{
    authoring::{
        AspectFieldSelector, AuthoredQueryBundleRequest, AuthoredResultShapeField,
        DetailQueryBuilder, DetailResultShapeBuilder, RootEntityKey,
    },
    binding::QueryBindingDescriptor,
    canonicalization::canonicalize_request,
};
pub use worth_query_host::facade::{domain, worth_query_conditional_node};

pub use super::schema::{ExecuteTemporal, TemporalHostSchema, TemporalInput};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TemporalDomain;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TemporalDomainOperation;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TemporalDomainFamily;

worth_query_conditional_node!(
    pub TemporalReadyNode in TemporalDomain, TemporalDomainOperation, TemporalDomainFamily
    => operation "temporal-ready"
);

pub fn conditional_binding() -> domain::WorthQueryApplicationConditionalOperationBinding<
    TemporalHostSchema,
    ExecuteTemporal,
    TemporalInput,
    TemporalDomain,
    TemporalDomainOperation,
    TemporalDomainFamily,
> {
    domain::WorthQueryApplicationConditionalOperationBinding::declare(
        ExecuteTemporal::reference(),
        operation_definition().reference(),
    )
}

pub fn operation_definition() -> domain::WorthQueryDomainOperationDefinition<
    TemporalDomain,
    TemporalDomainOperation,
    TemporalDomainFamily,
> {
    operation_with_node(temporal_node())
}

pub(super) fn installed_gate_operation() -> domain::WorthQueryDomainOperationDefinition<
    TemporalDomain,
    TemporalDomainOperation,
    TemporalDomainFamily,
> {
    operation_with_node(node_with_dependencies([
        source_gate(),
        gate_dependency(
            domain::WorthQuerySemanticLocality::WholeLogicalGraph,
            field_mask("IntentSharedGateField"),
        ),
    ]))
}

fn operation_with_node(
    node: domain::WorthQueryPortableConditionalNodeDeclaration,
) -> domain::WorthQueryDomainOperationDefinition<
    TemporalDomain,
    TemporalDomainOperation,
    TemporalDomainFamily,
> {
    let semantic_reads = node
        .dependencies()
        .iter()
        .map(|dependency| {
            domain::WorthQueryOperationNativeProjectionContract::new(
                dependency.contract().clone(),
                dependency.projection_mask().clone(),
            )
            .unwrap()
        })
        .collect();
    domain::WorthQueryDomainOperationDefinition::new(
        domain::WorthQueryDomainOperationIdentity::new("temporal-operation", 1),
        domain::WorthQueryDomainOperationSemanticClosure {
            parameters: domain::WorthQueryOperationParameterContract::NotRequired,
            native_projection: native_projection(),
            canonical_query: canonical_query(),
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
                    semantic_reads,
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
                projection_role: domain::WorthQueryOperationProjectionRole::new("intent").unwrap(),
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
            resources: resource_contract(),
            support: support_contract(),
            lowering: domain::WorthQueryOperationLoweringContract {
                family: "temporal-host-courtroom-v1".into(),
                deterministic: true,
            },
        },
    )
}

pub fn temporal_node() -> domain::WorthQueryPortableConditionalNodeDeclaration {
    node_with_dependencies([source_gate()])
}

fn source_gate() -> domain::WorthQuerySemanticTruthDependency {
    gate_dependency(
        domain::WorthQuerySemanticLocality::SourceRecord,
        gate_mask(),
    )
}

fn gate_dependency(
    locality: domain::WorthQuerySemanticLocality,
    mask: AspectMask<ProjectionMask>,
) -> domain::WorthQuerySemanticTruthDependency {
    domain::WorthQuerySemanticTruthDependency::new(
        domain::WorthQueryConditionalGraphReadRole::new("primary").unwrap(),
        gate_contract(),
        mask,
        AspectBinding::EntityField {
            field: FieldKey::new(
                select_field::<_, _, _, String, _, _>(
                    super::schema::TemporalModel,
                    super::schema::TemporalIntent,
                    super::schema::IntentFacts,
                    "IntentGateField",
                )
                .aspect(),
            )
            .unwrap(),
        },
        locality,
        [AuthoritativeAspectChangeKind::FieldSet],
    )
    .unwrap()
}

fn node_with_dependencies(
    dependencies: impl IntoIterator<Item = domain::WorthQuerySemanticTruthDependency>,
) -> domain::WorthQueryPortableConditionalNodeDeclaration {
    domain::WorthQueryPortableConditionalNodeDeclaration::declare(
        "temporal-ready",
        domain::WorthQueryConditionalNodeRole::OperationGate,
    )
    .dependencies(dependencies)
    .outputs([domain::WorthQueryConditionalNodeOutput::OperationOutput {
        projection_role: domain::WorthQueryOperationProjectionRole::new("intent").unwrap(),
    }])
    .required_context([
        domain::WorthQueryConditionalNodeContext::Snapshot,
        domain::WorthQueryConditionalNodeContext::OperationInput,
    ])
    .evaluation(
        domain::WorthQueryConditionalEvaluationCondition::temporal(
            domain::WorthQueryTemporalCondition::AfterNanoseconds(1),
        ),
        domain::WorthQueryConditionalTrigger::Temporal(
            domain::WorthQueryTemporalWake::MonotonicClock,
        ),
    )
    .comparison(
        domain::WorthQueryComparatorRequirement::FoundationalContractEquivalence,
        domain::WorthQueryOutputEquivalenceRequirement::ExactCanonicalValue,
    )
    .artifact_policy(
        domain::WorthQueryArtifactReuseEquivalence::NotReusable,
        domain::WorthQueryMaintenancePosture::Temporal,
        domain::WorthQueryArtifactPosture::Ephemeral,
    )
    .output_relationship(domain::WorthQueryOutputRelationship::IsOperationOutput)
    .finish()
    .unwrap()
}

pub fn gate_contract() -> AspectContract {
    let field = select_field::<_, _, _, String, _, _>(
        super::schema::TemporalModel,
        super::schema::TemporalIntent,
        super::schema::IntentFacts,
        "IntentGateField",
    );
    let declaration = TemporalHostSchema::declaration().unwrap();
    domain::declared_application_aspect(declaration.erased(), field.entity(), field.aspect())
        .unwrap()
        .contract()
        .clone()
}

pub fn gate_mask() -> AspectMask<ProjectionMask> {
    field_mask("IntentGateField")
}

fn field_mask(field: &str) -> AspectMask<ProjectionMask> {
    AspectMask::new([domain::CanonicalFieldPath::single(
        FieldKey::new(field).unwrap(),
    )])
}

pub fn native_projection() -> domain::WorthQueryOperationNativeProjectionContract {
    domain::WorthQueryOperationNativeProjectionContract::new(
        gate_contract(),
        AspectMask::new([domain::CanonicalFieldPath::single(
            FieldKey::new("IntentIdentityField").unwrap(),
        )]),
    )
    .unwrap()
}

pub fn canonical_query(
) -> worth_query_host::facade::declaration::canonicalization::CanonicalQueryBundle {
    let query = DetailQueryBuilder::new(RootEntityKey::new("TemporalIntent").unwrap())
        .project(
            AspectFieldSelector::new(
                select_field::<_, _, _, String, _, _>(
                    super::schema::TemporalModel,
                    super::schema::TemporalIntent,
                    super::schema::IntentFacts,
                    "IntentIdentityField",
                )
                .aspect(),
                "IntentIdentityField",
            )
            .unwrap(),
        )
        .build()
        .unwrap()
        .into_raw();
    let shape = DetailResultShapeBuilder::new()
        .field(
            AuthoredResultShapeField::new(
                select_field::<_, _, _, String, _, _>(
                    super::schema::TemporalModel,
                    super::schema::TemporalIntent,
                    super::schema::IntentFacts,
                    "IntentIdentityField",
                )
                .aspect(),
                "IntentIdentityField",
                "identity",
            )
            .unwrap(),
        )
        .build()
        .unwrap()
        .into_raw();
    canonicalize_request(
        AuthoredQueryBundleRequest::for_ordinary_read(query, shape, QueryBindingDescriptor::new())
            .unwrap(),
    )
    .unwrap()
}

pub fn resource_contract() -> domain::WorthQueryExecutionResourceContract {
    let envelope = domain::WorthQueryExecutionResourceEnvelope::bounded(
        1_000,
        1_000,
        WorthQueryExecutionMode::Synchronous,
        WorthQueryCancellationSafePointFamily::new(domain::APPLICATION_EXECUTION_SAFE_POINT_FAMILY)
            .unwrap(),
    );
    domain::WorthQueryExecutionResourceContract::declared([
        domain::WorthQueryExecutionStrategyContract::new(
            domain::WorthQueryExecutionStrategyName::new("application-temporal").unwrap(),
            envelope,
            domain::WorthQueryExecutionProviderRequirements::new(
                domain::WorthQueryExecutionProviderFamily::new(
                    domain::APPLICATION_EXECUTION_PROVIDER_FAMILY,
                )
                .unwrap(),
                domain::WorthQueryExecutionAccessProductFamily::new(
                    domain::APPLICATION_EXECUTION_ACCESS_PRODUCT_FAMILY,
                )
                .unwrap(),
                domain::WorthQueryExecutionAllocatorFamily::new(
                    domain::APPLICATION_EXECUTION_ALLOCATOR_FAMILY,
                )
                .unwrap(),
            ),
        ),
    ])
    .unwrap()
}

pub fn support_contract() -> domain::WorthQueryOperationSupportRequirements {
    let no = domain::WorthQuerySupportRequirement::NotRequired;
    let required = domain::WorthQuerySupportRequirement::Required;
    domain::WorthQueryOperationSupportRequirements {
        live: required,
        continuation: no,
        async_result_state: no,
        recovery: no,
        inspection: no,
        projection_consumption: domain::WorthQuerySupportRequirement::Required,
        dependency_impact: required,
        sharing: required,
        invalidation: required,
        collection_delivery: no,
        conditional_evaluation: required,
        conditional_comparator: required,
        conditional_trigger: required,
        conditional_temporal_or_on_demand: required,
    }
}
