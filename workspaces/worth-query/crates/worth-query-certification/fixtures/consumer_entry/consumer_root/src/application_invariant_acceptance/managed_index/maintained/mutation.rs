//! Schema-bound fixture for managed_index::maintained.
//! A real authored rename consumes the managed Parent's complete observation.
use super::{query, schema::*};
use crate::application_invariant_acceptance::catalog_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{
    application_operation::*, application_query::*, application_schema::*, *,
};
use worth_query_host::facade::primary_graph::*;
mod handler;
pub use handler::Handler;

#[derive(Clone, Debug, serde::Serialize)]
pub struct Rename {
    pub directory: String,
    pub prefix: String,
    pub item: String,
    pub replacement: String,
}
#[derive(Debug)]
pub struct Renamed;
#[derive(Debug)]
pub enum Denial {
    MissingName,
}
worth_query_structured_value_binding!(pub InputBinding for Rename { identity: "managed-catalog.rename.input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Renamed { identity: "managed-catalog.rename.result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "managed-catalog.rename.denial.v1" });
worth_query_operation!(pub RenameItem for Catalog, input InputBinding);
worth_query_operation_reads!(RenameItem => [DirectoryIdentity, ItemIdentity, ItemName, super::protected::access::grants::GrantResource, Shelves]);
worth_query_operation_writes!(RenameItem => [ItemName]);

pub struct Binding;
impl ApplicationMutationAdmissionBinding<Catalog> for Binding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationBinding<Catalog> for Binding {
    type Input = Rename;
    type InputBinding = InputBinding;
    type Result = Renamed;
    type ResultBinding = ResultBinding;
    type IdempotencyKey = u64;
    type Operation = RenameItem;
    type Decision = WorthQueryInvariantMutationTarget<Catalog, Item>;
    type Denial = Denial;
    type DenialBinding = DenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = ApplicationMutationFieldScope<DirectoryIdentity>;
    type PrincipalBinding = CatalogPrincipal;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<query::PrefixQuery>;
    const IDENTITY: &'static str = "managed-catalog.rename.binding.v1";
    const HANDLER_IDENTITY: &'static str = "managed-catalog.rename.handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "managed-catalog.rename.key.v1";
    const WORKFLOW_POSTURE: worth_query_decl::facade::application_operation::WorkflowPosture<
        Catalog,
    > = worth_query_decl::facade::application_operation::WorkflowPosture::Program;
    fn scope_field() -> DirectoryIdentity {
        select_field::<_, _, _, String, _, _>(
            CatalogRecords,
            Directory,
            DirectoryFacts,
            "DirectoryIdentity",
        )
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Catalog,
        CatalogPrincipal,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        CatalogPrincipal::reference()
    }
    fn expected_source_parameters(
        input: &Rename,
    ) -> Result<
        Option<ApplicationQueryParameterSet<query::PrefixQuery>>,
        ApplicationValueEncodeDenial,
    > {
        Ok(Some(<query::FindPrefix as ApplicationQueryIntent<
            Catalog,
        >>::parameters(&query::FindPrefix {
            directory: input.directory.clone(),
            prefix: input.prefix.clone(),
        })))
    }
}
impl ApplicationMutationIntent<Catalog> for Rename {
    type Binding = Binding;
    fn input(&self) -> &Self {
        self
    }
    fn scope_binding(&self) -> <Binding as ApplicationMutationBinding<Catalog>>::ScopeBinding {
        ApplicationMutationFieldScope::new(
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryIdentity",
            ),
            self.directory.clone(),
        )
    }
}
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Catalog>,
) -> ApplicationSchemaDeclarationBuilder<Catalog> {
    let op = RenameItem::reference();
    catalog_authorization::require_editor(schema, op, Directory::reference())
        .operation(op.definition().no_external_effect().no_aftermath().finish())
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
        .operation_read_field(
            op,
            select_field::<_, _, _, String, _, _>(CatalogRecords, Item, ItemFacts, "ItemIdentity"),
        )
        .operation_read_field(
            op,
            select_field::<_, _, _, CatalogName, _, _>(CatalogRecords, Item, ItemFacts, "ItemName"),
        )
        .operation_write(
            op,
            select_field::<_, _, _, CatalogName, _, _>(CatalogRecords, Item, ItemFacts, "ItemName"),
        )
        .application_mutation_binding::<Binding>()
}
