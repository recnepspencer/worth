//! This actual source action owns the generated feature's fixed output discharge.
use super::super::super::schema::*;
use crate::application_invariant_acceptance::catalog_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{application_operation::*, application_schema::*, *};
use worth_query_host::facade::primary_graph::*;
#[derive(Clone, Debug, serde::Serialize)]
pub struct RequestEdge {
    pub directory: String,
}
#[derive(Debug)]
pub struct Changed;
#[derive(Debug)]
pub enum Denial {}
worth_query_structured_value_binding!(pub InputBinding for RequestEdge { identity: "maintained-generated-geometry.request-input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Changed { identity: "maintained-generated-geometry.request-result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "maintained-generated-geometry.request-denial.v1" });
worth_query_operation!(pub RequestGeneratedEdge for Catalog, input InputBinding;
    writes [DirectoryNote]
);
worth_query_operation_reads!(RequestGeneratedEdge => [Directory]);

fn scope(input: &RequestEdge) -> String {
    input.directory.clone()
}
worth_query_mutation_binding!(pub Binding for RequestEdge, schema Catalog, identity "maintained-generated-geometry.request-binding.v1",
    input InputBinding, operation RequestGeneratedEdge, result ResultBinding,
    idempotency u64, identity "maintained-generated-geometry.request-key.v1",
    decision WorthQueryInvariantMutationTarget<Catalog, Directory>, denial DenialBinding,
    handler identity "maintained-generated-geometry.request-handler.v1", program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(),
    outputs NoApplicationMutationOutputs,
    principal CatalogPrincipal, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope DirectoryIdentity,
    field select_field::<_, _, _, String, _, _>(CatalogRecords, Directory, DirectoryFacts, "DirectoryIdentity"), value scope,
);
pub struct Handler;
impl OperationHandler<Catalog, Binding> for Handler {
    fn decide(
        &self,
        input: &RequestEdge,
        reader: &mut DecisionReader<'_, '_, '_, Catalog, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Catalog, Directory>, HandlerFailure<Denial>> {
        (|| {
            let directory = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Directory,
                    DirectoryFacts,
                    "DirectoryIdentity",
                ),
                input.directory.clone(),
            )?;
            reader.field(
                &directory,
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Directory,
                    DirectoryFacts,
                    "DirectoryNote",
                ),
            )?;
            Ok(reader.mutation_target(&directory)?)
        })()
    }
    fn build_candidate(
        &self,
        _input: &RequestEdge,
        target: WorthQueryInvariantMutationTarget<Catalog, Directory>,
        writer: &mut CandidateWriter<'_, Catalog, Binding>,
    ) -> Result<Changed, HandlerFailure<Denial>> {
        (|| {
            let directory = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(
                    &directory,
                    select_field::<_, _, _, String, _, _>(
                        CatalogRecords,
                        Directory,
                        DirectoryFacts,
                        "DirectoryNote",
                    ),
                    "generated-geometry".to_owned(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            Ok(Changed)
        })()
    }
}
pub(in super::super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Catalog>,
) -> ApplicationSchemaDeclarationBuilder<Catalog> {
    let operation = RequestGeneratedEdge::reference();
    catalog_authorization::require_editor(schema, operation, Directory::reference())
        .operation(
            operation
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(operation, 64)
        .operation_read_entity(operation, Directory::reference())
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryIdentity",
            ),
        )
        .operation_read_field(
            operation,
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryNote",
            ),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryNote",
            ),
        )
        .application_mutation_binding::<Binding>()
}
