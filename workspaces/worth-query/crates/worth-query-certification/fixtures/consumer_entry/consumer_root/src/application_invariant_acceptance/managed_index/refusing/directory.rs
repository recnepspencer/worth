//! Schema-bound fixture for managed_index::refusing.
//! Lawful directory retirement/recreation and an ordinary identity observation.
use super::{query::ParametersBinding, schema::*};
use crate::application_invariant_acceptance::catalog_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_operation::*, application_query::*, application_schema::*, *,
};
use worth_query_host::facade::primary_graph::*;

use crate::application_invariant_acceptance::managed_index::directory_edit::{Edit, Replace};
#[derive(Debug)]
pub struct Changed;
#[derive(Debug)]
pub enum Denial {}
worth_query_structured_value_binding!(pub InputBinding for Replace { identity: "managed-catalog.directory-edit.input.v1" });
worth_query_structured_value_binding!(pub ChangedBinding for Changed { identity: "managed-catalog.directory-edit.result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "managed-catalog.directory-edit.denial.v1" });
worth_query_operation!(pub EditDirectory for Catalog, input InputBinding);
worth_query_decl::facade::worth_query_operation_links!(EditDirectory => [catalog_authorization::DirectoryParent<Directory>]);
worth_query_operation_reads!(EditDirectory => [Directory, DirectoryIdentity]);
worth_query_operation_writes!(EditDirectory => [DirectoryIdentity]);

worth_query_operation_creates!(EditDirectory => [Directory]);
worth_query_operation_deletes!(EditDirectory => [Directory]);
fn scope(_: &Replace) -> String {
    "catalog".into()
}
worth_query_mutation_binding!(
    pub Binding for Replace, schema Catalog, identity "managed-catalog.directory-edit.binding.v1",
    input InputBinding, operation EditDirectory, result ChangedBinding,
    idempotency u64, identity "managed-catalog.directory-edit.key.v1",
    decision WorthQueryInvariantMutationTarget<Catalog, Directory>, denial DenialBinding,
    handler identity "managed-catalog.directory-edit.handler.v1", program required,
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
        input: &Replace,
        reader: &mut DecisionReader<'_, '_, '_, Catalog, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Catalog, Directory>, HandlerFailure<Denial>> {
        let mut observe = || -> Result<_, HandlerExecutionDenial> {
            let identity = match input.edit {
                Edit::Retire => "empty",
                Edit::Create => "catalog",
            };
            let directory = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Directory,
                    DirectoryFacts,
                    "DirectoryIdentity",
                ),
                identity.to_owned(),
            )?;
            reader
                .reader()
                .require_decision_entity(&directory, Directory::reference())
                .map_err(HandlerExecutionDenial::new)?;
            reader.field(
                &directory,
                select_field::<_, _, _, String, _, _>(
                    CatalogRecords,
                    Directory,
                    DirectoryFacts,
                    "DirectoryIdentity",
                ),
            )?;
            reader.mutation_target(&directory)
        };
        match observe() {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Replace,
        target: WorthQueryInvariantMutationTarget<Catalog, Directory>,
        writer: &mut CandidateWriter<'_, Catalog, Binding>,
    ) -> Result<Changed, HandlerFailure<Denial>> {
        let mut apply = || -> Result<(), HandlerExecutionDenial> {
            let directory = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            match input.edit {
                Edit::Retire => writer
                    .delete_entity(Directory::reference(), &directory)
                    .map_err(HandlerExecutionDenial::new),
                Edit::Create => {
                    let key = WorthQueryApplicationEntityKey::new("replacement-empty-directory")
                        .map_err(HandlerExecutionDenial::new)?;
                    let replacement = writer
                        .create_entity_in_context(&directory, Directory::reference(), key)
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .link(
                            Directory::parent(),
                            "replacement-empty-directory-parent",
                            &replacement,
                            &directory,
                        )
                        .map_err(HandlerExecutionDenial::new)?;
                    writer
                        .initialize_field(
                            &replacement,
                            select_field::<_, _, _, String, _, _>(
                                CatalogRecords,
                                Directory,
                                DirectoryFacts,
                                "DirectoryIdentity",
                            ),
                            "empty".to_owned(),
                        )
                        .map_err(HandlerExecutionDenial::new)
                }
            }
        };
        match apply() {
            Ok(()) => Ok(Changed),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row {
    pub coordinate: (u32, u64, u32),
    pub identity: String,
}
worth_query_structured_value_binding!(pub ResultBinding for Row { identity: "managed-catalog.directory-row.v1" });
worth_query_application_query!(pub DirectoryQuery for Catalog,
    identity "managed-catalog.directory-observation.v1", parameters ParametersBinding,
    result ResultBinding, scope Directory => "Directory", name "directory_observation");
pub struct IdentitySlot;
worth_query_portable_type!(IdentitySlot => "managed-catalog.directory-identity-slot.v1");
fn identity(
) -> ApplicationQueryResultFieldRef<DirectoryQuery, IdentitySlot, Catalog, DirectoryIdentity> {
    ApplicationQueryResultFieldRef::new(
        "identity",
        select_field::<_, _, _, String, _, _>(
            CatalogRecords,
            Directory,
            DirectoryFacts,
            "DirectoryIdentity",
        ),
    )
}
impl WorthQueryApplicationProjection<Catalog, DirectoryQuery> for Row {
    fn project(
        row: &WorthQueryApplicationProjectionRow<'_, Catalog, DirectoryQuery>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        let id = row.entity_id();
        Ok(Self {
            coordinate: (
                id.partition_value(),
                id.local_slot_value(),
                id.generation_value(),
            ),
            identity: row.field(identity())?,
        })
    }
}
#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct Read {
    pub directory: String,
}
worth_query_structured_value_binding!(pub ReadBinding for Read { identity: "managed-catalog.directory-read.v1" });
fn read_scope(input: Read) -> String {
    input.directory
}
worth_query_query_binding!(pub QueryBinding for Read, schema Catalog,
    identity "managed-catalog.directory-binding.v1", input ReadBinding,
    query DirectoryQuery, parameters ParametersBinding => |_| ApplicationQueryParameterSet::new(),
    result ResultBinding, principal CatalogPrincipal, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope DirectoryIdentity,
    field select_field::<_, _, _, String, _, _>(CatalogRecords, Directory, DirectoryFacts, "DirectoryIdentity"), value read_scope, limits results 1
);
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Catalog>,
) -> ApplicationSchemaDeclarationBuilder<Catalog> {
    let query = ApplicationQueryDefinitionBuilder::declare(DirectoryQuery::reference())
        .root(Directory::reference())
        .scope(Directory::reference())
        .result_shape(
            ApplicationQueryResultShapeBuilder::<
                Catalog,
                DirectoryQuery,
                Directory,
                Row,
                ResultBinding,
            >::new(Directory::reference())
            .field(identity())
            .build(),
        )
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public();
    let op = EditDirectory::reference();
    catalog_authorization::require_editor(schema, op, Directory::reference())
        .operation(op.definition().no_external_effect().no_aftermath().finish())
        .operation_projection_work_budget(op, 16)
        .operation_read_entity(op, Directory::reference())
        .operation_read_field(
            op,
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryIdentity",
            ),
        )
        .operation_create(op, Directory::reference())
        .operation_link(op, Directory::parent())
        .operation_delete(op, Directory::reference())
        .operation_write(
            op,
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryIdentity",
            ),
        )
        .application_mutation_binding::<Binding>()
        .application_query(query)
        .application_query_binding::<QueryBinding>()
}
