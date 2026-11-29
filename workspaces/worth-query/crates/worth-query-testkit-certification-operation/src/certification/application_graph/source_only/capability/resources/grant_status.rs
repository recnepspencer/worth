//! Actual grant-status transitions drive independent action and facet decisions.
pub use super::super::grants::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_decl::facade::{
    application_operation::*, worth_query_mutation_binding, worth_query_operation,
    worth_query_operation_reads, worth_query_operation_writes,
    worth_query_structured_value_binding,
};
pub use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, serde::Serialize)]
pub struct SetStatus {
    pub identity: String,
    pub active: bool,
}
#[derive(Debug)]
pub struct StatusChanged;
#[derive(Debug)]
pub enum Denial {
    Unchanged,
}
worth_query_structured_value_binding!(pub SetStatusInputBinding for SetStatus { identity: "resource-grant.status-input.v1" });
worth_query_structured_value_binding!(pub StatusChangedBinding for StatusChanged { identity: "resource-grant.status-result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "resource-grant.status-denial.v1" });
worth_query_operation!(pub SetGrantStatus for CapabilitySchema, input SetStatusInputBinding;
    writes [GrantStatus]
);

pub fn identity(input: &SetStatus) -> String {
    input.identity.clone()
}
worth_query_mutation_binding!(
    pub Binding for SetStatus, schema CapabilitySchema, identity "resource-grant.status-binding.v1",
    input SetStatusInputBinding, operation SetGrantStatus, result StatusChangedBinding,
    idempotency u64, identity "resource-grant.status-key.v1",
    decision WorthQueryInvariantMutationTarget<CapabilitySchema, Grant>, denial DenialBinding,
    handler identity "resource-grant.status-handler.v1", program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(),
    outputs NoApplicationMutationOutputs,
    principal DocumentPrincipalBinding, mapping ExternalMapping, principal_entity Principal,
        principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope GrantIdentity,
    field select_field::<_, _, _, String, _, _>(CapabilityModel, Grant, GrantFacts, "GrantIdentity"), value identity,
);
pub struct Handler;
impl OperationHandler<CapabilitySchema, Binding> for Handler {
    fn decide(
        &self,
        input: &SetStatus,
        reader: &mut DecisionReader<'_, '_, '_, CapabilitySchema, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<CapabilitySchema, Grant>, HandlerFailure<Denial>>
    {
        let mut observe = || -> Result<_, HandlerExecutionDenial> {
            let grant = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    CapabilityModel,
                    Grant,
                    GrantFacts,
                    "GrantIdentity",
                ),
                input.identity.clone(),
            )?;
            if reader.field(
                &grant,
                select_field::<_, _, _, u64, _, _>(
                    CapabilityModel,
                    Grant,
                    GrantFacts,
                    "GrantStatus",
                ),
            )? == Some(u64::from(input.active))
            {
                return Ok(None);
            }
            reader.mutation_target(&grant).map(Some)
        };
        match observe() {
            Ok(Some(target)) => Ok(target),
            Ok(None) => Err(HandlerFailure::Domain(Denial::Unchanged)),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &SetStatus,
        target: WorthQueryInvariantMutationTarget<CapabilitySchema, Grant>,
        writer: &mut CandidateWriter<'_, CapabilitySchema, Binding>,
    ) -> Result<StatusChanged, HandlerFailure<Denial>> {
        let mut apply = || -> Result<(), HandlerExecutionDenial> {
            let grant = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(
                    &grant,
                    select_field::<_, _, _, u64, _, _>(
                        CapabilityModel,
                        Grant,
                        GrantFacts,
                        "GrantStatus",
                    ),
                    u64::from(input.active),
                )
                .map_err(HandlerExecutionDenial::new)
        };
        match apply() {
            Ok(()) => Ok(StatusChanged),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<CapabilitySchema>,
) -> ApplicationSchemaDeclarationBuilder<CapabilitySchema> {
    let op = SetGrantStatus::reference();
    schema
        .operation(op.definition().no_external_effect().no_aftermath().finish())
        .operation_projection_work_budget(op, 16)
        .operation_read_field(
            op,
            select_field::<_, _, _, String, _, _>(
                CapabilityModel,
                Grant,
                GrantFacts,
                "GrantIdentity",
            ),
        )
        .operation_read_field(
            op,
            select_field::<_, _, _, u64, _, _>(CapabilityModel, Grant, GrantFacts, "GrantStatus"),
        )
        .operation_write(
            op,
            select_field::<_, _, _, u64, _, _>(CapabilityModel, Grant, GrantFacts, "GrantStatus"),
        )
        .application_mutation_binding::<Binding>()
}
