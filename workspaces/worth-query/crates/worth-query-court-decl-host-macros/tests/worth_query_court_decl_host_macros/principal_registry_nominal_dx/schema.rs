//! A stock catalog whose clerks join at runtime. A clerk manages the clerks of
//! the catalog it joined.
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    worth_query_ability, worth_query_identity, worth_query_identity_namespace,
    worth_query_native_scalar_bindings, worth_query_policy, worth_query_structured_value_binding,
    WorthQueryRecord, WorthQuerySchema,
};
use worth_query_host::facade::{
    primary_graph::WorthQueryOperationBodyDenial, worth_query_principal_registry,
};

pub const STOCK: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("principal-registry.nominal.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.principal-registry.nominal.dx",
    name = "principal_registry_nominal_dx",
    members(super::program::StockContribution),
    global_fragments(Records, accounts::RegistryMembers, Access)
)]
pub struct StockSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment,
    truth = Global,
    name = "principal_registry_nominal_dx",
    bindings = Codecs,
    members(Clerk, Catalog)
)]
pub struct Records;

worth_query_native_scalar_bindings!(pub Codecs);

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, bindings = Codecs, members(Shelf))]
pub struct Shelves;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(ShelfFacts))]
pub struct Shelf;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ShelfFacts, fragment = Shelves, entity = Shelf)]
pub struct ShelfRow {
    pub label: String,
}


#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(ClerkFacts), reference(StockSchema, Records))]
pub struct Clerk;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(CatalogFacts), reference(StockSchema, Records))]
pub struct Catalog;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ClerkFacts, fragment = Records, entity = Clerk)]
pub struct ClerkRow {
    #[worth_query(equality, unique, read_only)]
    pub clerk_id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = CatalogFacts, fragment = Records, entity = Catalog)]
pub struct CatalogRow {
    #[worth_query(equality, unique, read_only)]
    pub catalog_id: String,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(STOCK, denial)
});

worth_query_principal_registry! {
    pub mod accounts for StockSchema {
        context: Stock {
            idempotency: u64 = worth_query_identity!(STOCK, idempotency),
            denial: BodyDenial,
        },
        principal: Clerk => ClerkRow::COL.clerk_id,
        directory: Catalog => CatalogRow::COL.catalog_id,
        onboarding: ManageClerks,
    }
}

worth_query_ability!(pub ManageClerks scoped_to Catalog, in StockSchema);
worth_query_policy!(pub ClerkPolicy in StockSchema);

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, truth = Global, members(StockAccess))]
pub struct Access;

/// A clerk manages the catalog its account joined.
pub struct StockAccess;
impl Registration<StockSchema> for StockAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<StockSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<StockSchema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(builder
            .ability(ManageClerks::reference())
            .policy(ClerkPolicy::reference())
            .ability_policy(
                ManageClerks::reference(),
                ClerkPolicy::reference(),
                [
                    ApplicationAuthorizationPathBuilder::from_principal(Clerk::reference())
                        .forward(accounts::PrincipalDirectory::reference())
                        .allow(Catalog::reference()),
                ],
            ))
    }
}
