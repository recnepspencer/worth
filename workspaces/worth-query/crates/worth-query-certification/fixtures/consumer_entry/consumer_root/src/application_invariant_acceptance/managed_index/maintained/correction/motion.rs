//! Actual observed VertexRegion writes retain their genuine coordinate preimage.
use super::super::{bounds::Coordinates, geometry::schema::*};
use super::*;
use crate::application_invariant_acceptance::catalog_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{application_operation::*, *};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Input {
    pub directory: String,
    pub vertex: String,
    pub replacement: Coordinates,
}
#[derive(Debug)]
pub struct Changed;
#[derive(Debug)]
pub enum Denial {
    MissingRegion,
}
worth_query_structured_value_binding!(pub InputBinding for Input { identity: "maintained-catalog.recorded-motion.input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Changed { identity: "maintained-catalog.recorded-motion.result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "maintained-catalog.recorded-motion.denial.v1" });
worth_query_operation!(pub MoveVertex for Catalog, input InputBinding;
    writes [VertexRegion]
);
worth_query_operation_reads!(MoveVertex => [Vertex]);

fn scope(input: &Input) -> String {
    input.directory.clone()
}
worth_query_mutation_binding!(
    pub Binding for Input, schema Catalog, identity "maintained-catalog.recorded-motion.binding.v1",
    input InputBinding, operation MoveVertex, result ResultBinding,
    idempotency u64, identity "maintained-catalog.recorded-motion.key.v1",
    decision WorthQueryInvariantMutationTarget<Catalog, Vertex>, denial DenialBinding,
    handler identity "maintained-catalog.recorded-motion.handler.v1", program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(),
    outputs NoApplicationMutationOutputs,
    principal CatalogPrincipal, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope DirectoryIdentity,
    field select_field::<_, _, _, String, _, _>(CatalogRecords, Directory, DirectoryFacts, "DirectoryIdentity"), value scope,
);
impl ApplicationDeclaredOperation<Catalog> for MoveVertex {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<Catalog>,
    ) -> ApplicationSchemaDeclarationBuilder<Catalog> {
        let op = Self::reference();
        catalog_authorization::require_editor(schema, op, Directory::reference())
            .operation_projection_work_budget(op, 32)
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Directory,
                    DirectoryFacts,
                    "DirectoryIdentity",
                ),
            )
            .operation_read_entity(op, Vertex::reference())
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(
                    GeometryRecords,
                    Vertex,
                    VertexFacts,
                    "VertexIdentity",
                ),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, <VertexRegion as RecordSelection>::Value, _, _>(
                    GeometryRecords,
                    Vertex,
                    VertexFacts,
                    "VertexRegion",
                ),
            )
            .operation_write(
                op,
                select_field::<_, _, _, <VertexRegion as RecordSelection>::Value, _, _>(
                    GeometryRecords,
                    Vertex,
                    VertexFacts,
                    "VertexRegion",
                ),
            )
    }
}
pub struct Handler;
impl OperationHandler<Catalog, Binding> for Handler {
    fn decide(
        &self,
        input: &Input,
        reader: &mut DecisionReader<'_, '_, '_, Catalog, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Catalog, Vertex>, HandlerFailure<Denial>> {
        let result = (|| {
            let vertex = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    GeometryRecords,
                    Vertex,
                    VertexFacts,
                    "VertexIdentity",
                ),
                input.vertex.clone(),
            )?;
            if reader
                .field(
                    &vertex,
                    select_field::<_, _, _, <VertexRegion as RecordSelection>::Value, _, _>(
                        GeometryRecords,
                        Vertex,
                        VertexFacts,
                        "VertexRegion",
                    ),
                )?
                .is_none()
            {
                return Ok(None);
            }
            reader.mutation_target(&vertex).map(Some)
        })();
        match result {
            Ok(Some(target)) => Ok(target),
            Ok(None) => Err(HandlerFailure::Domain(Denial::MissingRegion)),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Input,
        target: WorthQueryInvariantMutationTarget<Catalog, Vertex>,
        writer: &mut CandidateWriter<'_, Catalog, Binding>,
    ) -> Result<Changed, HandlerFailure<Denial>> {
        let result = writer
            .projected_entity(&target)
            .map_err(HandlerExecutionDenial::new)
            .and_then(|entity| {
                writer
                    .write_field(
                        &entity,
                        select_field::<_, _, _, <VertexRegion as RecordSelection>::Value, _, _>(
                            GeometryRecords,
                            Vertex,
                            VertexFacts,
                            "VertexRegion",
                        ),
                        input.replacement,
                    )
                    .map_err(HandlerExecutionDenial::new)
            });
        match result {
            Ok(()) => Ok(Changed),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
