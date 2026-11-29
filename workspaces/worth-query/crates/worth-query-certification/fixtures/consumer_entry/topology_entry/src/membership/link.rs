use std::marker::PhantomData;
use worth_query_decl::facade::application_schema::fragment::select_field;

use worth_query_consumer_values::{PlanarAdjustmentResult, PlanarMutationDenial};
use worth_query_decl::facade::{
    application_operation::*, application_schema::*, worth_query_operation,
    worth_query_operation_links, worth_query_operation_reads, worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget,
};

use super::super::*;
use super::MembershipSchemaBinding;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct PlanarDiscoveryLink {
    pub scope_key: String,
    pub target_key: String,
}

worth_query_structured_value_binding!(pub PlanarDiscoveryLinkInputBinding for PlanarDiscoveryLink {
    identity: "worth.query.certification.planar-discovery-link-input.v1"
});
worth_query_structured_value_binding!(pub PlanarDiscoveryLinkResultBinding for PlanarAdjustmentResult {
    identity: "worth.query.certification.planar-discovery-link-result.v1"
});
worth_query_structured_value_binding!(pub PlanarDiscoveryLinkDenialBinding for PlanarMutationDenial {
    identity: "worth.query.certification.planar-discovery-link-denial.v1"
});
worth_query_operation!(pub LinkPlanarDiscovery for Schema: MembershipSchemaBinding, input PlanarDiscoveryLinkInputBinding);
worth_query_operation_reads!(LinkPlanarDiscovery => [Body, PlanarDiscoverySource]);
worth_query_operation_links!(LinkPlanarDiscovery => [PlanarDiscoverySource]);

pub struct PlanarDiscoveryLinkBinding<Schema>(PhantomData<fn() -> Schema>);

impl<Schema: MembershipSchemaBinding> ApplicationMutationBinding<Schema>
    for PlanarDiscoveryLinkBinding<Schema>
{
    type Input = PlanarDiscoveryLink;
    type InputBinding = PlanarDiscoveryLinkInputBinding;
    type Result = PlanarAdjustmentResult;
    type ResultBinding = PlanarDiscoveryLinkResultBinding;
    type IdempotencyKey = u64;
    type Operation = LinkPlanarDiscovery;
    type Decision = [WorthQueryInvariantMutationTarget<Schema, Body>; 2];
    type Denial = PlanarMutationDenial;
    type DenialBinding = PlanarDiscoveryLinkDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = PlanarMutationScope;
    type PrincipalBinding = ConsumerPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;

    const IDENTITY: &'static str = "worth.query.certification.planar-discovery-link.v1";
    const HANDLER_IDENTITY: &'static str =
        "worth.query.certification.planar-discovery-link-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str =
        "worth.query.certification.planar-discovery-link-command.v1";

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

impl<Schema: MembershipSchemaBinding> ApplicationMutationIntent<Schema> for PlanarDiscoveryLink {
    type Binding = PlanarDiscoveryLinkBinding<Schema>;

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

pub struct PlanarDiscoveryLinkHandler;

impl<Schema: MembershipSchemaBinding> OperationHandler<Schema, PlanarDiscoveryLinkBinding<Schema>>
    for PlanarDiscoveryLinkHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &PlanarDiscoveryLink,
        reader: &mut DecisionReader<'_, '_, '_, Schema, PlanarDiscoveryLinkBinding<Schema>>,
    ) -> Result<
        [WorthQueryInvariantMutationTarget<Schema, Body>; 2],
        HandlerFailure<PlanarMutationDenial>,
    > {
        let result = (|| {
            let from = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                ),
                input.scope_key.clone(),
            )?;
            let to = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    TopologyRecords,
                    Body,
                    PlanarPosition,
                    "BodyKey",
                ),
                input.target_key.clone(),
            )?;
            reader
                .relations_from(PlanarDiscoverySource::reference(), &from)
                .map_err(HandlerExecutionDenial::new)?;
            Ok([reader.mutation_target(&from)?, reader.mutation_target(&to)?])
        })();
        match result {
            Ok(targets) => Ok(targets),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }

    fn build_candidate(
        &self,
        input: &PlanarDiscoveryLink,
        targets: [WorthQueryInvariantMutationTarget<Schema, Body>; 2],
        writer: &mut CandidateWriter<'_, Schema, PlanarDiscoveryLinkBinding<Schema>>,
    ) -> Result<PlanarAdjustmentResult, HandlerFailure<PlanarMutationDenial>> {
        let result = (|| {
            let from = writer
                .projected_entity(&targets[0])
                .map_err(HandlerExecutionDenial::new)?;
            let to = writer
                .projected_entity(&targets[1])
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .link(
                    PlanarDiscoverySource::reference(),
                    format!("membership:{}:{}", input.scope_key, input.target_key),
                    &from,
                    &to,
                )
                .map_err(HandlerExecutionDenial::new)?;
            Ok(PlanarAdjustmentResult {
                changed_vertices: 0,
            })
        })();
        match result {
            Ok(value) => Ok(value),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}

pub(crate) fn declare_planar_discovery_link<Schema: MembershipSchemaBinding>(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let operation = LinkPlanarDiscovery::reference::<Schema>();
    crate::operation_authorization::require_body_editor(schema, operation)
        .operation(
            operation
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(operation, 128)
        .operation_read_entity(operation, Body::reference())
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
        )
        .operation_read_relation(operation, PlanarDiscoverySource::reference())
        .operation_link(operation, PlanarDiscoverySource::reference())
        .application_mutation_binding::<PlanarDiscoveryLinkBinding<Schema>>()
}

impl<Schema: MembershipSchemaBinding>
    worth_query_decl::facade::application_operation::ApplicationMutationAdmissionBinding<Schema>
    for PlanarDiscoveryLinkBinding<Schema>
{
    type Admission =
        worth_query_decl::facade::application_operation::ApplicationConventionalAdmission;
}
