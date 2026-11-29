//! Read the actual earlier Item output before moving a disjoint Source endpoint.
use crate::application_invariant_acceptance::catalog_authorization;
use crate::application_invariant_acceptance::managed_index::maintained as catalog;
use catalog::{bounds::Coordinates, geometry::schema::*, schema::*};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{
    application_operation::*, application_program::*, application_schema::*, *,
};
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, serde::Serialize)]
pub struct Input {
    pub directory: String,
    pub vertex: String,
    pub replacement: Coordinates,
    pub output: String,
    pub expected_name: String,
}
#[derive(Debug)]
pub struct Changed;
#[derive(Debug)]
pub enum Denial {
    MissingOutputOrRegion,
}
worth_query_structured_value_binding!(pub InputBinding for Input { identity: "applied-nested-source.motion-input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Changed { identity: "applied-nested-source.motion-result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "applied-nested-source.motion-denial.v1" });
worth_query_operation!(pub MoveAfterOutput for Catalog, input InputBinding;
    writes [VertexRegion]
);
worth_query_operation_reads!(MoveAfterOutput => [Vertex, Item]);
fn scope(input: &Input) -> String {
    input.directory.clone()
}
worth_query_mutation_binding!(pub Binding for Input, schema Catalog, identity "applied-nested-source.motion-binding.v1",
    input InputBinding, operation MoveAfterOutput, result ResultBinding,
    idempotency u64, identity "applied-nested-source.motion-key.v1",
    decision WorthQueryInvariantMutationTarget<Catalog, Vertex>, denial DenialBinding,
    handler identity "applied-nested-source.motion-handler.v1", program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(), outputs NoApplicationMutationOutputs,
    principal CatalogPrincipal, mapping ExternalMapping, principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope DirectoryIdentity, field select_field::<_, _, _, String, _, _>(crate::application_invariant_acceptance::managed_index::maintained::schema::CatalogRecords, crate::application_invariant_acceptance::managed_index::maintained::schema::Directory, crate::application_invariant_acceptance::managed_index::maintained::schema::DirectoryFacts, "DirectoryIdentity"), value scope,);

pub struct Handler;
impl OperationHandler<Catalog, Binding> for Handler {
    fn decide(
        &self,
        input: &Input,
        reader: &mut DecisionReader<'_, '_, '_, Catalog, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Catalog, Vertex>, HandlerFailure<Denial>> {
        let result = (|| {
            let output =
                reader.resolve_entity(select_field::<_, _, _, String, _, _>(crate::application_invariant_acceptance::managed_index::maintained::schema::CatalogRecords, crate::application_invariant_acceptance::managed_index::maintained::schema::Item, crate::application_invariant_acceptance::managed_index::maintained::schema::ItemFacts, "ItemIdentity"), input.output.clone())?;
            let name = reader.field(&output, select_field::<_, _, _, <ItemName as RecordSelection>::Value, _, _>(crate::application_invariant_acceptance::managed_index::maintained::schema::CatalogRecords, crate::application_invariant_acceptance::managed_index::maintained::schema::Item, crate::application_invariant_acceptance::managed_index::maintained::schema::ItemFacts, "ItemName"))?;
            let vertex = reader
                .resolve_entity(select_field::<_, _, _, String, _, _>(crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::GeometryRecords, crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::Vertex, crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::VertexFacts, "VertexIdentity"), input.vertex.clone())?;
            let region = reader.field(&vertex, select_field::<_, _, _, <VertexRegion as RecordSelection>::Value, _, _>(crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::GeometryRecords, crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::Vertex, crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::VertexFacts, "VertexRegion"))?;
            if name != Some(input.expected_name.clone().into()) || region.is_none() {
                return Ok(None);
            }
            reader.mutation_target(&vertex).map(Some)
        })();
        match result {
            Ok(Some(target)) => Ok(target),
            Ok(None) => Err(HandlerFailure::Domain(Denial::MissingOutputOrRegion)),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Input,
        target: WorthQueryInvariantMutationTarget<Catalog, Vertex>,
        writer: &mut CandidateWriter<'_, Catalog, Binding>,
    ) -> Result<Changed, HandlerFailure<Denial>> {
        (|| {
            let vertex = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            writer
                .write_field(&vertex, select_field::<_, _, _, <VertexRegion as RecordSelection>::Value, _, _>(crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::GeometryRecords, crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::Vertex, crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::VertexFacts, "VertexRegion"), input.replacement)
                .map_err(HandlerExecutionDenial::new)?;
            Ok(Changed)
        })()
    }
}
pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Catalog>,
) -> ApplicationSchemaDeclarationBuilder<Catalog> {
    let op = MoveAfterOutput::reference();
    catalog_authorization::require_editor(schema, op, Directory::reference())
        .operation(op.definition().no_external_effect().no_aftermath().finish())
        .operation_projection_work_budget(op, 64)
        .operation_read_field(op, select_field::<_, _, _, String, _, _>(crate::application_invariant_acceptance::managed_index::maintained::schema::CatalogRecords, crate::application_invariant_acceptance::managed_index::maintained::schema::Directory, crate::application_invariant_acceptance::managed_index::maintained::schema::DirectoryFacts, "DirectoryIdentity"))
        .operation_read_entity(op, Vertex::reference())
        .operation_read_field(op, select_field::<_, _, _, String, _, _>(crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::GeometryRecords, crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::Vertex, crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::VertexFacts, "VertexIdentity"))
        .operation_read_field(op, select_field::<_, _, _, <VertexRegion as RecordSelection>::Value, _, _>(crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::GeometryRecords, crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::Vertex, crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::VertexFacts, "VertexRegion"))
        .operation_read_entity(op, Item::reference())
        .operation_read_field(op, select_field::<_, _, _, String, _, _>(crate::application_invariant_acceptance::managed_index::maintained::schema::CatalogRecords, crate::application_invariant_acceptance::managed_index::maintained::schema::Item, crate::application_invariant_acceptance::managed_index::maintained::schema::ItemFacts, "ItemIdentity"))
        .operation_read_field(op, select_field::<_, _, _, <ItemName as RecordSelection>::Value, _, _>(crate::application_invariant_acceptance::managed_index::maintained::schema::CatalogRecords, crate::application_invariant_acceptance::managed_index::maintained::schema::Item, crate::application_invariant_acceptance::managed_index::maintained::schema::ItemFacts, "ItemName"))
        .operation_write(op, select_field::<_, _, _, <VertexRegion as RecordSelection>::Value, _, _>(crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::GeometryRecords, crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::Vertex, crate::application_invariant_acceptance::managed_index::maintained::geometry::schema::VertexFacts, "VertexRegion"))
        .application_mutation_binding::<Binding>()
}
impl WorthQueryApplicationRequiredOutputSource<Catalog, catalog::generated::program::Connection>
    for Binding
{
    fn demand_from_source(
        input: &Input,
    ) -> Result<catalog::generated::producer::Demand, WorthQueryRequiredOutputConnectionDenial>
    {
        Ok(catalog::generated::producer::Demand {
            directory: input.directory.clone(),
        })
    }
}
pub(in crate::application_invariant_acceptance::managed_index::maintained) struct Delivery;
impl ApplicationActionDelivery<Catalog, Binding> for Delivery {
    type Mode =
        ApplicationFixedDeliveryMode<catalog::generated::program::Root, ApplicationNoProjection>;
    const IDENTITY: &'static str = "applied-nested-source.motion-delivery.v1";
}
impl ApplicationFixedActionDelivery<Catalog, Binding> for Delivery {
    type Root = catalog::generated::program::Root;
    type Projection = ApplicationNoProjection;
}
