//! Scoped editor grants for the catalog fixtures and their created directories.
use std::marker::PhantomData;
use worth_query_decl::facade::application_schema::{fragment, *};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationEntityKey, WorthQueryApplicationRelationSeed,
    WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial,
};

pub struct DirectoryEditor<Principal>(PhantomData<fn() -> Principal>);
impl<Principal: fragment::Entity> fragment::Relation for DirectoryEditor<Principal> {
    const NAME: &'static str = "CatalogDirectoryEditor";
    type To = Principal;
}
impl<Principal> DirectoryEditor<Principal> {
    pub const fn marker() -> Self {
        Self(PhantomData)
    }
}

pub struct DirectoryParent<Directory>(PhantomData<fn() -> Directory>);
impl<Directory: fragment::Entity> fragment::Relation for DirectoryParent<Directory> {
    const NAME: &'static str = "CatalogDirectoryParent";
    type To = Directory;
}
impl<Directory> DirectoryParent<Directory> {
    pub const fn marker() -> Self {
        Self(PhantomData)
    }
}

struct EditDirectory;
struct DirectoryOwnership;
impl<Operation> OperationRequiresAbility<Operation> for EditDirectory {}

fn editor<Schema, Directory>(
    directory: ApplicationEntityRef<Schema, Directory>,
) -> ApplicationAbilityRef<Schema, EditDirectory, Directory> {
    ApplicationAbilityRef::from_schema_identifiers("EditCatalogDirectory", directory.name())
}

pub(super) fn declare_editor<Schema, Principal, Directory>(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
    principal: ApplicationEntityRef<Schema, Principal>,
    directory: ApplicationEntityRef<Schema, Directory>,
    editor_link: ApplicationRelationRef<Schema, DirectoryEditor<Principal>, Directory, Principal>,
    parent_link: ApplicationRelationRef<Schema, DirectoryParent<Directory>, Directory, Directory>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let ability = editor(directory);
    let policy = ApplicationPolicyRef::<Schema, DirectoryOwnership>::from_schema_identifier(
        "CatalogDirectoryOwnership",
    );
    let owned_directory =
        || ApplicationAuthorizationPathBuilder::from_principal(principal).reverse(editor_link);
    schema.policy(policy).ability(ability).ability_policy(
        ability,
        policy,
        [
            owned_directory().allow(directory),
            owned_directory().reverse(parent_link).allow(directory),
        ],
    )
}

pub(super) fn require_editor<Schema, Directory, Operation, Input>(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
    operation: ApplicationOperationRef<Schema, Operation, Input>,
    directory: ApplicationEntityRef<Schema, Directory>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    schema.operation_requires_ability(operation, editor(directory))
}

pub(super) fn seed_editor<Schema, Principal, Directory>(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    relation: ApplicationRelationRef<Schema, DirectoryEditor<Principal>, Directory, Principal>,
    directory: &str,
    principal: &str,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
where
    Schema: ApplicationSchema,
{
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        relation,
        format!("{directory}-catalog-editor"),
        WorthQueryApplicationEntityKey::new(directory).unwrap(),
        WorthQueryApplicationEntityKey::new(principal).unwrap(),
    ))
}

struct ChangeCatalogGrant;
struct CatalogGrantManagement;
impl<Operation> OperationRequiresAbility<Operation> for ChangeCatalogGrant {}

struct PublishCatalogItem;
struct CatalogPublication;
impl<Operation> OperationRequiresAbility<Operation> for PublishCatalogItem {}

/// A producer reads the exact source directory, which may be created in the
/// candidate. Its publication ability is checked on the committed catalog owner.
pub(super) fn require_publisher<Schema, Principal, Operation, Input>(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
    operation: ApplicationOperationRef<Schema, Operation, Input>,
    principal: ApplicationEntityRef<Schema, Principal>,
    identity: impl fragment::RecordSelection<
        Entity = Principal,
        Value = u64,
        Binding = U64ApplicationValueBinding,
    >,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let ability =
        ApplicationAbilityRef::<Schema, PublishCatalogItem, Principal>::from_schema_identifiers(
            "PublishCatalogItem",
            principal.name(),
        );
    let policy = ApplicationPolicyRef::<Schema, CatalogPublication>::from_schema_identifier(
        "CatalogPublication",
    );
    let owner = ApplicationAuthorizationPathBuilder::from_principal(principal)
        .where_equal(
            identity,
            ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(1).unwrap(),
        )
        .expect("the fixture declares its native catalog owner")
        .allow(principal);
    schema
        .policy(policy)
        .ability(ability)
        .ability_policy(ability, policy, [owner])
        .operation_requires_ability(operation, ability)
}

pub(super) fn require_grantor<Schema, Scope, Principal, Grantor, Operation, Input>(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
    operation: ApplicationOperationRef<Schema, Operation, Input>,
    principal: ApplicationEntityRef<Schema, Principal>,
    scope: ApplicationEntityRef<Schema, Scope>,
    grantor: ApplicationRelationRef<Schema, Grantor, Principal, Scope>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let ability =
        ApplicationAbilityRef::<Schema, ChangeCatalogGrant, Scope>::from_schema_identifiers(
            "ChangeCatalogGrant",
            scope.name(),
        );
    let policy = ApplicationPolicyRef::<Schema, CatalogGrantManagement>::from_schema_identifier(
        "CatalogGrantManagement",
    );
    schema
        .policy(policy)
        .ability(ability)
        .ability_policy(
            ability,
            policy,
            [
                ApplicationAuthorizationPathBuilder::from_principal(principal)
                    .forward(grantor)
                    .allow(scope),
            ],
        )
        .operation_requires_ability(operation, ability)
}
