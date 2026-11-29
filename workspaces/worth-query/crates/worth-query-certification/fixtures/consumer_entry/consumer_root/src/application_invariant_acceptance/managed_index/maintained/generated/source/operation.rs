//! This actual source action owns the generated feature's fixed output discharge.
use super::super::super::{
    ordered_decision::{Entries, Previous},
    schema::*,
};
use crate::application_invariant_acceptance::catalog_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{application_operation::*, application_schema::*, *};
use worth_query_host::facade::primary_graph::*;
#[derive(Clone, Debug, serde::Serialize)]
pub struct RequestItem {
    pub directory: String,
    pub name: String,
}
#[derive(Debug)]
pub struct Changed;
#[derive(Debug)]
pub enum Denial {}
worth_query_structured_value_binding!(pub InputBinding for RequestItem { identity: "maintained-generated.request-input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Changed { identity: "maintained-generated.request-result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "maintained-generated.request-denial.v1" });
worth_query_operation!(pub RequestGeneratedItem for Catalog, input InputBinding;
    writes [DirectoryNote]
);
worth_query_operation_reads!(RequestGeneratedItem => [Directory, Item]);
worth_query_operation_creates!(RequestGeneratedItem => [Item, Directory]);
worth_query_operation_links!(RequestGeneratedItem => [Contains, Entries, Previous, catalog_authorization::DirectoryParent<Directory>]);

fn scope(input: &RequestItem) -> String {
    input.directory.clone()
}
worth_query_mutation_binding!(pub Binding for RequestItem, schema Catalog, identity "maintained-generated.request-binding.v1",
    input InputBinding, operation RequestGeneratedItem, result ResultBinding,
    idempotency u64, identity "maintained-generated.request-key.v1",
    decision WorthQueryInvariantMutationTarget<Catalog, Directory>, denial DenialBinding,
    handler identity "maintained-generated.request-handler.v1", program required,
    workflow_requirements ApplicationWorkflowExecutionRequirements::not_applicable(),
    outputs NoApplicationMutationOutputs,
    principal CatalogPrincipal, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope DirectoryIdentity,
    field select_field::<_, _, _, String, _, _>(CatalogRecords, Directory, DirectoryFacts, "DirectoryIdentity"), value scope,
);
pub struct Handler;
impl<B> OperationHandler<Catalog, B> for Handler
where
    B: ApplicationMutationBinding<
        Catalog,
        Input = RequestItem,
        Operation = RequestGeneratedItem,
        Decision = WorthQueryInvariantMutationTarget<Catalog, Directory>,
        Result = Changed,
        Denial = Denial,
    >,
{
    fn decide(
        &self,
        input: &RequestItem,
        reader: &mut DecisionReader<'_, '_, '_, Catalog, B>,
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
        input: &RequestItem,
        target: WorthQueryInvariantMutationTarget<Catalog, Directory>,
        writer: &mut CandidateWriter<'_, Catalog, B>,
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
                    input.name.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            if let Some(identity) = super::super::super::peer_scope::SOURCE_CREATES.get() {
                create_item(writer, &directory, &directory, identity)?;
            }
            if let Some(identity) = super::super::super::peer_scope::SOURCE_SIBLING.get() {
                create_sibling(writer, &directory, identity)?;
            }
            if let Some((successor, item)) =
                super::super::super::peer_scope::ORDERED_SUCCESSOR.get()
            {
                let sibling = create_sibling(writer, &directory, successor)?;
                writer
                    .link(
                        Previous::reference(),
                        "ordered-successor",
                        &sibling,
                        &directory,
                    )
                    .map_err(HandlerExecutionDenial::new)?;
                let created = create_item(writer, &directory, &sibling, item)?;
                writer
                    .link(
                        Entries::reference(),
                        "ordered-child-row",
                        &sibling,
                        &created,
                    )
                    .map_err(HandlerExecutionDenial::new)?;
            }
            Ok(Changed)
        })()
    }
}
pub(in super::super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Catalog>,
) -> ApplicationSchemaDeclarationBuilder<Catalog> {
    let operation = RequestGeneratedItem::reference();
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
        .operation_create(operation, Item::reference())
        .operation_create(operation, Directory::reference())
        .operation_link(operation, Directory::parent())
        .operation_write(
            operation,
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryIdentity",
            ),
        )
        .operation_link(operation, Contains::reference())
        .operation_link(operation, Previous::reference())
        .operation_link(operation, Entries::reference())
        .operation_write(
            operation,
            select_field::<_, _, _, String, _, _>(CatalogRecords, Item, ItemFacts, "ItemIdentity"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, CatalogName, _, _>(CatalogRecords, Item, ItemFacts, "ItemName"),
        )
        .operation_write(
            operation,
            select_field::<_, _, _, bool, _, _>(CatalogRecords, Item, ItemFacts, "ItemEnabled"),
        )
        .operation_write(
            operation,
            select_field::<
                _,
                _,
                _,
                <super::super::super::bounds::ItemBounds as RecordSelection>::Value,
                _,
                _,
            >(CatalogRecords, Item, ItemFacts, "ItemBounds"),
        )
        .application_mutation_binding::<Binding>()
}

/// An authored Item the source action adds beside its note, when armed.
fn create_item<B: ApplicationMutationBinding<Catalog, Operation = RequestGeneratedItem>>(
    writer: &mut CandidateWriter<'_, Catalog, B>,
    context: &WorthQueryApplicationEffectEntity<Catalog, Directory>,
    directory: &WorthQueryApplicationEffectEntity<Catalog, Directory>,
    identity: &str,
) -> Result<WorthQueryApplicationEffectEntity<Catalog, Item>, HandlerExecutionDenial> {
    let item = writer
        .create_entity_in_context(
            context,
            Item::reference(),
            WorthQueryApplicationEntityKey::new(identity).unwrap(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &item,
            select_field::<_, _, _, String, _, _>(CatalogRecords, Item, ItemFacts, "ItemIdentity"),
            identity.to_owned(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &item,
            select_field::<_, _, _, CatalogName, _, _>(CatalogRecords, Item, ItemFacts, "ItemName"),
            identity.to_owned().into(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &item,
            select_field::<_, _, _, bool, _, _>(CatalogRecords, Item, ItemFacts, "ItemEnabled"),
            true,
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &item,
            select_field::<
                _,
                _,
                _,
                <super::super::super::bounds::ItemBounds as RecordSelection>::Value,
                _,
                _,
            >(CatalogRecords, Item, ItemFacts, "ItemBounds"),
            super::super::super::bounds::Coordinates::new(0, 0, 0, 0),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .link(
            Contains::reference(),
            &format!("{identity}-source"),
            directory,
            &item,
        )
        .map_err(HandlerExecutionDenial::new)?;
    Ok(item)
}

/// A sibling Directory the source action adds beside its note, when armed: a
/// new scope entity with no Items, in the same coupled envelope.
fn create_sibling<B: ApplicationMutationBinding<Catalog, Operation = RequestGeneratedItem>>(
    writer: &mut CandidateWriter<'_, Catalog, B>,
    directory: &WorthQueryApplicationEffectEntity<Catalog, Directory>,
    identity: &str,
) -> Result<WorthQueryApplicationEffectEntity<Catalog, Directory>, HandlerExecutionDenial> {
    let sibling = writer
        .create_entity_in_context(
            directory,
            Directory::reference(),
            WorthQueryApplicationEntityKey::new(identity).unwrap(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .link(
            Directory::parent(),
            format!("{identity}-catalog-parent"),
            &sibling,
            directory,
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &sibling,
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryIdentity",
            ),
            identity.to_owned(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &sibling,
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryNote",
            ),
            String::new(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    Ok(sibling)
}
