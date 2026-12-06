//! The Home-wide directory and its separate administrator grants.
use super::program::{identity, key, OPERATORS, OTHER_SITE, SITE};
use super::schema::{Codecs, QmsSchema};
use worth_query_decl::facade::authentication::WorthQueryPrincipalMappingStatus;
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    worth_query_ability, worth_query_policy, WorthQueryRecord, WorthQueryRelation,
    WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationEntitySeed, WorthQueryApplicationRelationSeed,
    WorthQueryPrimaryGraphInstallationDenial,
};
use worth_query_host::GlobalInitialState;

#[derive(WorthQuerySchema)]
#[worth_query(fragment, truth = Global, bindings = Codecs, members(GlobalOperator, Directory))]
pub struct GlobalRecords;

#[derive(WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(GlobalOperatorFacts),
    relations(DirectoryAdmin),
    reference(QmsSchema, GlobalRecords)
)]
pub struct GlobalOperator;

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(DirectoryFacts), reference(QmsSchema, GlobalRecords))]
pub struct Directory;

#[derive(WorthQueryRelation)]
#[worth_query(to = Directory, from = GlobalOperator, reference(QmsSchema, GlobalRecords))]
pub struct DirectoryAdmin;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = GlobalOperatorFacts, fragment = GlobalRecords, entity = GlobalOperator)]
pub struct GlobalOperatorRow {
    #[worth_query(equality, unique, read_only)]
    pub operator_id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = DirectoryFacts, fragment = GlobalRecords, entity = Directory)]
pub struct DirectoryRow {
    #[worth_query(equality, unique, read_only)]
    pub site_id: String,
}

worth_query_ability!(pub AdministerDirectory scoped_to Directory, in QmsSchema);
worth_query_policy!(pub DirectoryPolicy in QmsSchema);

#[derive(WorthQuerySchema)]
#[worth_query(fragment, truth = Global, members(DirectoryAccess))]
pub struct GlobalAccess;

pub struct DirectoryAccess;
impl Registration<QmsSchema> for DirectoryAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<QmsSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<QmsSchema>, ApplicationSchemaDeclarationDenial>
    {
        let ability = AdministerDirectory::reference();
        let policy = DirectoryPolicy::reference();
        Ok(builder.ability(ability).policy(policy).ability_policy(
            ability,
            policy,
            [
                ApplicationAuthorizationPathBuilder::from_principal(GlobalOperator::reference())
                    .forward(DirectoryAdmin::reference())
                    .allow(Directory::reference()),
            ],
        ))
    }
}

pub(super) fn seed_global(
    state: &mut GlobalInitialState<'_, QmsSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for site in [SITE, OTHER_SITE] {
        state.bind_entity(
            WorthQueryApplicationEntitySeed::new(Directory::reference(), key(site))
                .field(DirectoryRow::COL.site_id, site.to_owned()),
        )?;
    }
    for (subject, id, enabled, site) in OPERATORS {
        let status = if enabled {
            WorthQueryPrincipalMappingStatus::Enabled
        } else {
            WorthQueryPrincipalMappingStatus::Disabled
        };
        super::schema::accounts::seed_principal(
            state,
            site,
            subject,
            id,
            identity(subject),
            status,
        )?;
    }
    for (admin, site) in [("admin", SITE), ("admin2", OTHER_SITE)] {
        state.bind_relation(WorthQueryApplicationRelationSeed::new(
            DirectoryAdmin::reference(),
            format!("directory-admin-{site}"),
            key(admin),
            key(site),
        ))?;
    }
    Ok(())
}
