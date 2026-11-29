//! A plain recorded ItemName writer supplies authentic source/reverse occurrences.
use super::*;
use crate::application_invariant_acceptance::catalog_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{application_operation::*, *};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Input {
    pub directory: String,
    pub item: String,
    pub replacement: String,
}
#[derive(Debug)]
pub struct Changed;
#[derive(Debug)]
pub enum Denial {
    MissingName,
}
worth_query_structured_value_binding!(pub InputBinding for Input { identity: "maintained-catalog.recorded-mover.input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Changed { identity: "maintained-catalog.recorded-mover.result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "maintained-catalog.recorded-mover.denial.v1" });
worth_query_operation!(pub MoveName for Catalog, input InputBinding;
    writes [ItemName]
);
worth_query_operation_reads!(MoveName => [Item]);

fn scope(input: &Input) -> String {
    input.directory.clone()
}
worth_query_mutation_binding!(
    pub Binding for Input, schema Catalog, identity "maintained-catalog.recorded-mover.binding.v1",
    input InputBinding, operation MoveName, result ResultBinding,
    idempotency u64, identity "maintained-catalog.recorded-mover.key.v1",
    decision WorthQueryInvariantMutationTarget<Catalog, Item>, denial DenialBinding,
    handler identity "maintained-catalog.recorded-mover.handler.v1", program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(),
    outputs NoApplicationMutationOutputs,
    principal CatalogPrincipal, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope DirectoryIdentity,
    field select_field::<_, _, _, String, _, _>(CatalogRecords, Directory, DirectoryFacts, "DirectoryIdentity"), value scope,
);
impl ApplicationDeclaredOperation<Catalog> for MoveName {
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
            .operation_read_entity(op, Item::reference())
            .operation_read_field(
                op,
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Item,
                    ItemFacts,
                    "ItemIdentity",
                ),
            )
            .operation_read_field(
                op,
                select_field::<_, _, _, CatalogName, _, _>(
                    CatalogRecords,
                    Item,
                    ItemFacts,
                    "ItemName",
                ),
            )
            .operation_write(
                op,
                select_field::<_, _, _, CatalogName, _, _>(
                    CatalogRecords,
                    Item,
                    ItemFacts,
                    "ItemName",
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
    ) -> Result<WorthQueryInvariantMutationTarget<Catalog, Item>, HandlerFailure<Denial>> {
        let result = (|| {
            let item = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Item,
                    ItemFacts,
                    "ItemIdentity",
                ),
                input.item.clone(),
            )?;
            if reader
                .field(
                    &item,
                    select_field::<_, _, _, CatalogName, _, _>(
                        CatalogRecords,
                        Item,
                        ItemFacts,
                        "ItemName",
                    ),
                )?
                .is_none()
            {
                return Ok(None);
            }
            reader.mutation_target(&item).map(Some)
        })();
        match result {
            Ok(Some(target)) => Ok(target),
            Ok(None) => Err(HandlerFailure::Domain(Denial::MissingName)),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Input,
        target: WorthQueryInvariantMutationTarget<Catalog, Item>,
        writer: &mut CandidateWriter<'_, Catalog, Binding>,
    ) -> Result<Changed, HandlerFailure<Denial>> {
        let result = writer
            .projected_entity(&target)
            .map_err(HandlerExecutionDenial::new)
            .and_then(|entity| {
                writer
                    .write_field(
                        &entity,
                        select_field::<_, _, _, CatalogName, _, _>(
                            CatalogRecords,
                            Item,
                            ItemFacts,
                            "ItemName",
                        ),
                        input.replacement.clone().into(),
                    )
                    .map_err(HandlerExecutionDenial::new)
            });
        match result {
            Ok(()) => Ok(Changed),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
