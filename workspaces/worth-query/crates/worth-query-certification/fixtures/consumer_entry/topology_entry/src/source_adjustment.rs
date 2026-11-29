use std::marker::PhantomData;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;

use worth_query_consumer_values::{PlanarAdjustmentResult, PlanarMutationDenial, PositiveLength};
use worth_query_decl::facade::{
    application_operation::*, application_schema::*, worth_query_operation,
    worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget, WorthQueryOperationDurableCapability,
};

use super::*;

pub(super) mod contacts;
pub use contacts::{planar_source_adjustment_contacts, reset_planar_source_adjustment_contacts};

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct PlanarSourceAdjustment {
    pub scope_key: String,
    pub replacement_y: PositiveLength,
}

worth_query_structured_value_binding!(pub PlanarSourceAdjustmentInputBinding for PlanarSourceAdjustment {
    identity: "worth.query.certification.planar-source-adjustment-input.v1"
});
worth_query_structured_value_binding!(pub PlanarSourceAdjustmentResultBinding for PlanarAdjustmentResult {
    identity: "worth.query.certification.planar-source-adjustment-result.v1"
});
worth_query_structured_value_binding!(pub PlanarSourceAdjustmentDenialBinding for PlanarMutationDenial {
    identity: "worth.query.certification.planar-source-adjustment-denial.v1"
});
worth_query_operation!(pub AdjustPlanarSource for Schema: TopologySchemaBinding, input PlanarSourceAdjustmentInputBinding;
    access { read_entities: [Body]; read_fields: [select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"), select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(TopologyRecords, Body, PlanarPosition, "PositionY")]; writes: [select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(TopologyRecords, Body, PlanarPosition, "PositionY")]; expects_fact: [select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey")]; }
);
mod feature;
pub use feature::{PlanarSourceFeatureDefinition, PlanarSourceFeatureRoot, PlanarSourceRuntime};

pub struct PlanarSourceAdjustmentBinding<Schema>(PhantomData<fn() -> Schema>);

impl<Schema: TopologySchemaBinding> ApplicationMutationBinding<Schema>
    for PlanarSourceAdjustmentBinding<Schema>
{
    const WORKFLOW_POSTURE: worth_query_decl::facade::application_operation::WorkflowPosture<
        Schema,
    > = worth_query_decl::facade::application_operation::WorkflowPosture::Program;

    type Input = PlanarSourceAdjustment;
    type InputBinding = PlanarSourceAdjustmentInputBinding;
    type Result = PlanarAdjustmentResult;
    type ResultBinding = PlanarSourceAdjustmentResultBinding;
    type IdempotencyKey = u64;
    type Operation = AdjustPlanarSource;
    type Decision = WorthQueryInvariantMutationTarget<Schema, Body>;
    type Denial = PlanarMutationDenial;
    type DenialBinding = PlanarSourceAdjustmentDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = PlanarMutationScope;
    type PrincipalBinding = ConsumerPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<PlanarQuery>;

    const IDENTITY: &'static str = "worth.query.certification.planar-source-adjustment.v1";
    const HANDLER_IDENTITY: &'static str =
        "worth.query.certification.planar-source-adjustment-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str =
        "worth.query.certification.planar-source-adjustment-command.v1";

    fn scope_field() -> BodyKey {
        select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey")
    }

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        ConsumerPrincipalBinding,
        ExternalPrincipalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        ConsumerPrincipalBinding::reference()
    }
}

impl<Schema: TopologySchemaBinding> ApplicationMutationIntent<Schema> for PlanarSourceAdjustment {
    type Binding = PlanarSourceAdjustmentBinding<Schema>;

    fn input(&self) -> &Self {
        self
    }

    fn scope_binding(&self) -> PlanarMutationScope {
        PlanarMutationScope::new(
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            self.scope_key.clone(),
        )
    }
}

pub struct PlanarSourceAdjustmentHandler;

impl<Schema: TopologySchemaBinding> OperationHandler<Schema, PlanarSourceAdjustmentBinding<Schema>>
    for PlanarSourceAdjustmentHandler
{
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &PlanarSourceAdjustment,
        reader: &mut DecisionReader<'_, '_, '_, Schema, PlanarSourceAdjustmentBinding<Schema>>,
    ) -> Result<WorthQueryInvariantMutationTarget<Schema, Body>, HandlerFailure<PlanarMutationDenial>>
    {
        contacts::decision(input);
        let entity = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            input.scope_key.clone(),
        ) {
            Ok(entity) => entity,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        match reader.field(
            &entity,
            select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                PlanarPosition,
                "PositionY",
            ),
        ) {
            Ok(Some(_)) => {}
            Ok(None) => {
                return Err(HandlerFailure::Domain(
                    PlanarMutationDenial::MissingCoordinate,
                ))
            }
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        match reader.mutation_target(&entity) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }

    fn build_candidate(
        &self,
        input: &PlanarSourceAdjustment,
        target: WorthQueryInvariantMutationTarget<Schema, Body>,
        writer: &mut CandidateWriter<'_, Schema, PlanarSourceAdjustmentBinding<Schema>>,
    ) -> Result<PlanarAdjustmentResult, HandlerFailure<PlanarMutationDenial>> {
        contacts::candidate(input);
        let entity = match writer.projected_entity(&target) {
            Ok(entity) => entity,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        match writer.write_field(
            &entity,
            select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                TopologyRecords,
                Body,
                PlanarPosition,
                "PositionY",
            ),
            input.replacement_y,
        ) {
            Ok(()) => Ok(PlanarAdjustmentResult {
                changed_vertices: 1,
            }),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}

impl<Schema: TopologySchemaBinding>
    worth_query_decl::facade::application_operation::ApplicationMutationAdmissionBinding<Schema>
    for PlanarSourceAdjustmentBinding<Schema>
{
    type Admission =
        worth_query_decl::facade::application_operation::ApplicationConventionalAdmission;
}

impl worth_query_decl::facade::application_schema::OperationWrites<AdjustPlanarSource>
    for PositionY
{
}
