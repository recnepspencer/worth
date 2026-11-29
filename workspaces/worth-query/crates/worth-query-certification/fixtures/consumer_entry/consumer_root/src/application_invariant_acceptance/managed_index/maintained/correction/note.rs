//! Recorded note decisions genuinely consume a managed Parent outside their write locus.
use super::super::{
    bounds::Coordinates,
    geometry::{self, schema::*},
    refinement,
};
use super::*;
use crate::application_invariant_acceptance::catalog_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{application_operation::*, *};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum Parent {
    Prefix,
    AuthorizedSource,
    Exact,
    Boxes { probe: Coordinates },
    Contact { probe: Coordinates },
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Input {
    pub parent: Parent,
    pub directory: String,
    pub prefix: String,
    pub expect_empty: bool,
    pub replacement: String,
}
#[derive(Debug)]
pub struct Changed;
#[derive(Debug)]
pub enum Denial {
    UnexpectedMembership,
}
worth_query_structured_value_binding!(pub InputBinding for Input { identity: "maintained-catalog.recorded-note.input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Changed { identity: "maintained-catalog.recorded-note.result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "maintained-catalog.recorded-note.denial.v1" });
worth_query_operation!(pub WriteNote for Catalog, input InputBinding;
    writes [DirectoryNote]
);
worth_query_operation_reads!(WriteNote => [Directory,Starts,Ends]);

fn scope(input: &Input) -> String {
    input.directory.clone()
}
worth_query_mutation_binding!(
    pub Binding for Input, schema Catalog, identity "maintained-catalog.recorded-note.binding.v1",
    input InputBinding, operation WriteNote, result ResultBinding,
    idempotency u64, identity "maintained-catalog.recorded-note.key.v1",
    decision WorthQueryInvariantMutationTarget<Catalog, Directory>, denial DenialBinding,
    handler identity "maintained-catalog.recorded-note.handler.v1", program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(),
    outputs NoApplicationMutationOutputs,
    principal CatalogPrincipal, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope DirectoryIdentity,
    field select_field::<_, _, _, String, _, _>(CatalogRecords, Directory, DirectoryFacts, "DirectoryIdentity"), value scope,
);
impl ApplicationDeclaredOperation<Catalog> for WriteNote {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<Catalog>,
    ) -> ApplicationSchemaDeclarationBuilder<Catalog> {
        let op = Self::reference();
        catalog_authorization::require_editor(schema, op, Directory::reference())
            .operation_projection_work_budget(op, 64)
            .operation_read_entity(op, Directory::reference())
            .operation_read_field(op, select_field::<_, _, _, String, _, _>(CatalogRecords, Directory, DirectoryFacts, "DirectoryIdentity"))
            .operation_read_field(op, select_field::<_, _, _, String, _, _>(CatalogRecords, Directory, DirectoryFacts, "DirectoryNote"))
            .operation_read_field(op, select_field::<_, _, _, String, _, _>(CatalogRecords, Item, ItemFacts, "ItemIdentity"))
            .operation_read_field(op, select_field::<_, _, _, CatalogName, _, _>(CatalogRecords, Item, ItemFacts, "ItemName"))
            .operation_read_field(op, select_field::<_, _, _, bool, _, _>(CatalogRecords, Item, ItemFacts, "ItemEnabled"))
            .operation_managed_index_read::<query::PrefixBinding, _, _>(op)
            .operation_managed_index_read::<super::super::source_authorization::NativeBinding, _, _>(op)
            .operation_managed_index_read::<refinement::ExactBinding, _, _>(op)
            .operation_managed_index_read::<geometry::query::BoxBinding, _, _>(op)
            .operation_managed_index_read::<geometry::refinement::Binding, _, _>(op)
            .operation_read_field(op, select_field::<_, _, _, String, _, _>(GeometryRecords, Edge, EdgeFacts, "EdgeIdentity"))
            .operation_read_field(op, select_field::<_, _, _, <VertexRegion as RecordSelection>::Value, _, _>(GeometryRecords, Vertex, VertexFacts, "VertexRegion"))
            .operation_read_relation(op, Starts::reference())
            .operation_read_relation(op, Ends::reference())
            .operation_write(op, select_field::<_, _, _, String, _, _>(CatalogRecords, Directory, DirectoryFacts, "DirectoryNote"))
    }
}
pub struct Handler;
impl OperationHandler<Catalog, Binding> for Handler {
    fn decide(
        &self,
        input: &Input,
        reader: &mut DecisionReader<'_, '_, '_, Catalog, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Catalog, Directory>, HandlerFailure<Denial>> {
        let result = (|| {
            let empty = match input.parent {
                Parent::AuthorizedSource => reader
                    .index_query::<super::super::source_authorization::NativeBinding>(
                        super::super::source_authorization::FindNative {
                            directory: input.directory.clone(),
                            prefix: input.prefix.clone(),
                        },
                    )?
                    .is_empty(),
                Parent::Prefix => reader
                    .index_query::<query::PrefixBinding>(query::FindPrefix {
                        directory: input.directory.clone(),
                        prefix: input.prefix.clone(),
                    })?
                    .is_empty(),
                Parent::Exact => reader
                    .index_query::<refinement::ExactBinding>(refinement::FindExact {
                        directory: input.directory.clone(),
                        name: input.prefix.clone(),
                    })?
                    .is_empty(),
                Parent::Boxes { probe } => reader
                    .index_query::<geometry::query::BoxBinding>(geometry::query::FindBoxes {
                        directory: input.directory.clone(),
                        probe,
                    })?
                    .is_empty(),
                Parent::Contact { probe } => reader
                    .index_query::<geometry::refinement::Binding>(
                        geometry::refinement::FindContact {
                            directory: input.directory.clone(),
                            probe,
                        },
                    )?
                    .is_empty(),
            };
            if empty != input.expect_empty {
                return Ok(None);
            }
            let directory = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Directory,
                    DirectoryFacts,
                    "DirectoryIdentity",
                ),
                input.directory.clone(),
            )?;
            reader
                .reader()
                .require_decision_entity(&directory, Directory::reference())
                .map_err(HandlerExecutionDenial::new)?;
            if reader
                .field(
                    &directory,
                    select_field::<_, _, _, String, _, _>(
                        CatalogRecords,
                        Directory,
                        DirectoryFacts,
                        "DirectoryNote",
                    ),
                )?
                .is_none()
            {
                return Ok(None);
            }
            reader.mutation_target(&directory).map(Some)
        })();
        match result {
            Ok(Some(target)) => Ok(target),
            Ok(None) => Err(HandlerFailure::Domain(Denial::UnexpectedMembership)),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Input,
        target: WorthQueryInvariantMutationTarget<Catalog, Directory>,
        writer: &mut CandidateWriter<'_, Catalog, Binding>,
    ) -> Result<Changed, HandlerFailure<Denial>> {
        let result = writer
            .projected_entity(&target)
            .map_err(HandlerExecutionDenial::new)
            .and_then(|entity| {
                writer
                    .write_field(
                        &entity,
                        select_field::<_, _, _, String, _, _>(
                            CatalogRecords,
                            Directory,
                            DirectoryFacts,
                            "DirectoryNote",
                        ),
                        input.replacement.clone(),
                    )
                    .map_err(HandlerExecutionDenial::new)
            });
        match result {
            Ok(()) => Ok(Changed),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
