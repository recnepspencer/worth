//! Schema-bound fixture for managed_index::maintained::protected.
//! Actual grant-status transitions drive independent action and facet decisions.
use super::super::schema::*;
use super::access::grants::*;
use crate::application_invariant_acceptance::catalog_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_operation::*, application_schema::*, worth_query_mutation_binding,
    worth_query_operation, worth_query_operation_reads, worth_query_operation_writes,
    worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, serde::Serialize)]
pub struct SetStatus {
    pub identity: String,
    pub active: bool,
    pub readable: bool,
}
#[derive(Debug)]
pub struct StatusChanged;
#[derive(Debug)]
pub enum Denial {
    Unchanged,
}
worth_query_structured_value_binding!(pub SetStatusInputBinding for SetStatus { identity: "managed-catalog.box-grant.status-input.v1" });
worth_query_structured_value_binding!(pub StatusChangedBinding for StatusChanged { identity: "managed-catalog.box-grant.status-result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "managed-catalog.box-grant.status-denial.v1" });
worth_query_operation!(pub SetGrantStatus for Catalog, input SetStatusInputBinding);
// Both status loci use the same u64 RecordSelection type. Its descriptive
// marker is implemented once; declare() below retains both exact field names.
worth_query_operation_reads!(SetGrantStatus => [GrantIdentity, GrantStatus]);
worth_query_operation_writes!(SetGrantStatus => [GrantStatus]);

fn identity(input: &SetStatus) -> String {
    input.identity.clone()
}
worth_query_mutation_binding!(
    pub Binding for SetStatus, schema Catalog, identity "managed-catalog.box-grant.status-binding.v1",
    input SetStatusInputBinding, operation SetGrantStatus, result StatusChangedBinding,
    idempotency u64, identity "managed-catalog.box-grant.status-key.v1",
    decision WorthQueryInvariantMutationTarget<Catalog, BoxGrant>, denial DenialBinding,
    handler identity "managed-catalog.box-grant.status-handler.v1", program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(),
    outputs NoApplicationMutationOutputs,
    principal CatalogPrincipal, mapping ExternalMapping, principal_entity Principal,
        principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope GrantIdentity,
    field select_field::<_, _, _, String, _, _>(BoxGrantRecords, BoxGrant, BoxGrantFacts, "GrantIdentity"), value identity,
);
pub struct Handler;
impl OperationHandler<Catalog, Binding> for Handler {
    fn decide(
        &self,
        input: &SetStatus,
        reader: &mut DecisionReader<'_, '_, '_, Catalog, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Catalog, BoxGrant>, HandlerFailure<Denial>> {
        let mut observe = || -> Result<_, HandlerExecutionDenial> {
            let grant = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    BoxGrantRecords,
                    BoxGrant,
                    BoxGrantFacts,
                    "GrantIdentity",
                ),
                input.identity.clone(),
            )?;
            let active = reader.field(
                &grant,
                select_field::<_, _, _, u64, _, _>(
                    BoxGrantRecords,
                    BoxGrant,
                    BoxGrantFacts,
                    "GrantStatus",
                ),
            )?;
            let readable = reader.field(
                &grant,
                select_field::<_, _, _, u64, _, _>(
                    BoxGrantRecords,
                    BoxGrant,
                    BoxGrantFacts,
                    "GrantReadStatus",
                ),
            )?;
            if active == Some(u64::from(input.active))
                && readable == Some(u64::from(input.readable))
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
        target: WorthQueryInvariantMutationTarget<Catalog, BoxGrant>,
        writer: &mut CandidateWriter<'_, Catalog, Binding>,
    ) -> Result<StatusChanged, HandlerFailure<Denial>> {
        let mut apply = || -> Result<(), HandlerExecutionDenial> {
            let grant = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(
                    &grant,
                    select_field::<_, _, _, u64, _, _>(
                        BoxGrantRecords,
                        BoxGrant,
                        BoxGrantFacts,
                        "GrantStatus",
                    ),
                    u64::from(input.active),
                )
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(
                    &grant,
                    select_field::<_, _, _, u64, _, _>(
                        BoxGrantRecords,
                        BoxGrant,
                        BoxGrantFacts,
                        "GrantReadStatus",
                    ),
                    u64::from(input.readable),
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
    schema: ApplicationSchemaDeclarationBuilder<Catalog>,
) -> ApplicationSchemaDeclarationBuilder<Catalog> {
    let op = SetGrantStatus::reference();
    catalog_authorization::require_grantor(
        schema,
        op,
        Principal::reference(),
        BoxGrant::reference(),
        GrantGrantor::reference(),
    )
    .operation(op.definition().no_external_effect().no_aftermath().finish())
    .operation_projection_work_budget(op, 16)
    .operation_read_field(
        op,
        select_field::<_, _, _, String, _, _>(
            BoxGrantRecords,
            BoxGrant,
            BoxGrantFacts,
            "GrantIdentity",
        ),
    )
    .operation_read_field(
        op,
        select_field::<_, _, _, u64, _, _>(BoxGrantRecords, BoxGrant, BoxGrantFacts, "GrantStatus"),
    )
    .operation_read_field(
        op,
        select_field::<_, _, _, u64, _, _>(
            BoxGrantRecords,
            BoxGrant,
            BoxGrantFacts,
            "GrantReadStatus",
        ),
    )
    .operation_write(
        op,
        select_field::<_, _, _, u64, _, _>(BoxGrantRecords, BoxGrant, BoxGrantFacts, "GrantStatus"),
    )
    .operation_write(
        op,
        select_field::<_, _, _, u64, _, _>(
            BoxGrantRecords,
            BoxGrant,
            BoxGrantFacts,
            "GrantReadStatus",
        ),
    )
    .application_mutation_binding::<Binding>()
}
