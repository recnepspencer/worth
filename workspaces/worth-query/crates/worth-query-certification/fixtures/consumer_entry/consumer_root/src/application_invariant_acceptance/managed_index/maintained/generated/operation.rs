//! A declared generated Item and both memberships come from one genuine producer.
use super::super::{bounds, protected::access::grants::GrantResource, query, schema::*};
use super::source;
use crate::application_invariant_acceptance::catalog_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{application_operation::*, application_schema::*, *};
use worth_query_host::facade::primary_graph::*;
pub mod computation;
mod computing_handler;
mod handler;
pub use computing_handler::ComputingHandler;
pub use handler::Handler;

#[derive(Clone, Debug, serde::Serialize)]
pub struct Generate {
    pub identity: String,
    pub directory: String,
    pub name: String,
}
#[derive(Debug)]
pub struct Generated;
#[derive(Debug)]
pub enum Denial {}
pub struct Decision {
    pub a: WorthQueryInvariantMutationTarget<Catalog, Directory>,
    pub b: WorthQueryInvariantMutationTarget<Catalog, Directory>,
}
worth_query_structured_value_binding!(pub InputBinding for Generate { identity: "maintained-generated.operation-input.v2" });
worth_query_structured_value_binding!(pub ResultBinding for Generated { identity: "maintained-generated.operation-result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "maintained-generated.operation-denial.v1" });
worth_query_operation!(pub GenerateItem for Catalog, input InputBinding);
worth_query_operation_reads!(GenerateItem => [Directory, Item, GrantResource]);
worth_query_operation_creates!(GenerateItem => [Item]);
worth_query_operation_links!(GenerateItem => [Contains]);

pub struct Outputs;
pub struct ItemOutput;
impl WorthQueryApplicationOutputRole for ItemOutput {
    type Schema = Catalog;
    type Contract = Outputs;
    type Entity = Item;
    type Action = WorthQueryCreateOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "item";
}
impl ApplicationMutationOutputContract<Catalog> for Outputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<ItemOutput as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}
pub struct Binding;
impl ApplicationMutationAdmissionBinding<Catalog> for Binding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationBinding<Catalog> for Binding {
    type Input = Generate;
    type InputBinding = InputBinding;
    type Result = Generated;
    type ResultBinding = ResultBinding;
    type IdempotencyKey = u64;
    type Operation = GenerateItem;
    type Decision = Decision;
    type Denial = Denial;
    type DenialBinding = DenialBinding;
    type Output = Outputs;
    type ScopeBinding = ApplicationMutationFieldScope<DirectoryIdentity>;
    type PrincipalBinding = CatalogPrincipal;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<source::Query>;
    const IDENTITY: &'static str = "maintained-generated.operation-binding.v1";
    const HANDLER_IDENTITY: &'static str = "maintained-generated.handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "maintained-generated.idempotency.v1";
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
}
impl ApplicationMutationIntent<Catalog> for Generate {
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
pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Catalog>,
) -> ApplicationSchemaDeclarationBuilder<Catalog> {
    let op = GenerateItem::reference();
    let schema = catalog_authorization::require_publisher(
        schema,
        op,
        Principal::reference(),
        select_field::<_, _, _, u64, _, _>(
            CatalogRecords,
            super::super::schema::Principal,
            PrincipalFacts,
            "PrincipalIdentityField",
        ),
    );
    schema
        .operation(op.definition().no_external_effect().no_aftermath().finish())
        .operation_projection_work_budget(op, 64)
        .operation_read_entity(op, Directory::reference())
        .operation_read_entity(op, Item::reference())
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
            select_field::<_, _, _, String, _, _>(
                CatalogRecords,
                Directory,
                DirectoryFacts,
                "DirectoryNote",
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
        .operation_read_field(
            op,
            select_field::<_, _, _, bool, _, _>(CatalogRecords, Item, ItemFacts, "ItemEnabled"),
        )
        // compiled-example: begin
        .operation_managed_index_read::<query::PrefixBinding, _, _>(op)
        .operation_shared_owner_managed_index_read::<query::PrefixBinding, _, _, _, _, _>(
            op,
            GrantResource::reference(),
        )
        // compiled-example: end
        .operation_managed_index_read::<super::super::ordered_decision::ParentBinding, _, _>(op)
        .operation_create(op, Item::reference())
        .operation_link(op, Contains::reference())
        .operation_write(
            op,
            select_field::<_, _, _, String, _, _>(CatalogRecords, Item, ItemFacts, "ItemIdentity"),
        )
        .operation_write(
            op,
            select_field::<_, _, _, CatalogName, _, _>(CatalogRecords, Item, ItemFacts, "ItemName"),
        )
        .operation_write(
            op,
            select_field::<_, _, _, bool, _, _>(CatalogRecords, Item, ItemFacts, "ItemEnabled"),
        )
        .operation_write(
            op,
            select_field::<_, _, _, <bounds::ItemBounds as RecordSelection>::Value, _, _>(
                CatalogRecords,
                Item,
                ItemFacts,
                "ItemBounds",
            ),
        )
        .application_mutation_binding::<Binding>()
}
