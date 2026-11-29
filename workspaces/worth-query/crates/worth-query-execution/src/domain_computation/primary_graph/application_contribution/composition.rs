use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaContribution, ApplicationSchemaContributionIdentity,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationSchema;

use super::super::handler::PendingMutationHandlerRegistry;
use super::super::{
    WorthQueryApplicationInvariantFactories, WorthQueryPrimaryGraphInstallationDenial,
    WorthQueryPrimaryGraphInstallationDenialKind,
};
use super::conditional::PendingConditionalRegistry;
use super::contracts::WorthQueryApplicationContractCatalog;
use super::WorthQueryApplicationContributionContracts;
use super::WorthQueryApplicationContributionSetup;

/// Entry-owned configuration for the members declared by one contribution.
pub trait WorthQueryApplicationContribution<Schema>: ApplicationSchemaContribution<Schema>
where
    Schema: ApplicationSchema,
{
    type Configuration;

    fn contracts(
        _contracts: &mut WorthQueryApplicationContributionContracts<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        Ok(())
    }

    fn configure(
        configuration: Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>;
}

mod tuple_seal {
    pub trait Sealed {}
}

/// Sealed traversal of the root's single contribution list and its matching configuration tuple.
pub trait WorthQueryApplicationContributionTuple<Schema>: tuple_seal::Sealed
where
    Schema: ApplicationSchema,
{
    type Configuration;

    #[doc(hidden)]
    fn configure(
        installed_schema: &WorthQueryInstalledApplicationSchema<Schema>,
        configuration: Self::Configuration,
        contracts: WorthQueryApplicationContractCatalog<Schema>,
    ) -> Result<
        WorthQueryConfiguredApplicationContributions<Schema>,
        WorthQueryPrimaryGraphInstallationDenial,
    >;

    #[doc(hidden)]
    fn contracts(
        declaration: &worth_query_declaration::facade::application_schema::ErasedApplicationSchemaDeclaration,
    ) -> Result<
        WorthQueryApplicationContractCatalog<Schema>,
        WorthQueryPrimaryGraphInstallationDenial,
    >;
}

/// Move-only pending handlers and factories validated against an installed root.
pub struct WorthQueryConfiguredApplicationContributions<Schema>
where
    Schema: ApplicationSchema,
{
    factories: WorthQueryApplicationInvariantFactories<Schema>,
    handlers: PendingMutationHandlerRegistry<Schema>,
    producers: super::producer::PendingProducerRegistry<Schema>,
    conditionals: PendingConditionalRegistry<Schema>,
    resources: super::super::application_resource::installation::PendingResourceRegistry<Schema>,
    readings: super::super::ordinary_read::WorthQueryReadingTable,
    managed_indexes:
        super::super::application_query::managed_index::ManagedIndexProviderCatalog<Schema>,
}

impl<Schema> WorthQueryConfiguredApplicationContributions<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn configure<Contributions>(
        installed_schema: &WorthQueryInstalledApplicationSchema<Schema>,
        configuration: <Contributions as WorthQueryApplicationContributionTuple<Schema>>::Configuration,
        contracts: WorthQueryApplicationContractCatalog<Schema>,
    ) -> Result<Self, WorthQueryPrimaryGraphInstallationDenial>
    where
        Contributions: WorthQueryApplicationContributionTuple<Schema>,
    {
        Contributions::configure(installed_schema, configuration, contracts)
    }
}

impl<Schema> WorthQueryConfiguredApplicationContributions<Schema>
where
    Schema: ApplicationSchema,
{
    fn prepare(
        installed_schema: &WorthQueryInstalledApplicationSchema<Schema>,
        contracts: WorthQueryApplicationContractCatalog<Schema>,
    ) -> Result<Self, WorthQueryPrimaryGraphInstallationDenial> {
        contracts.seal_readiness(installed_schema)?;
        let (producers, conditionals) = contracts.into_pending();
        Ok(Self {
            factories: WorthQueryApplicationInvariantFactories::for_installed_schema(
                installed_schema,
            ),
            handlers: PendingMutationHandlerRegistry::default(),
            producers,
            conditionals,
            resources: Default::default(),
            managed_indexes: Default::default(),
            readings: super::super::ordinary_read::WorthQueryReadingTable::new(installed_schema),
        })
    }

    fn finish(
        mut self,
        installed_schema: &WorthQueryInstalledApplicationSchema<Schema>,
    ) -> Result<Self, WorthQueryPrimaryGraphInstallationDenial> {
        self.handlers
            .seal(installed_schema, &installed_schema.binding_identity())?;
        self.producers.validate_complete()?;
        self.conditionals.validate_complete()?;
        self.resources.validate_complete(installed_schema)?;
        self.managed_indexes.validate_complete(installed_schema)?;
        Ok(self)
    }

    pub(crate) fn into_parts(
        self,
    ) -> Result<
        (
            WorthQueryApplicationInvariantFactories<Schema>,
            PreparedApplicationRuntimeContributions<Schema>,
        ),
        WorthQueryPrimaryGraphInstallationDenial,
    > {
        Ok((
            self.factories
                .with_managed_index_catalog(self.managed_indexes.clone()),
            PreparedApplicationRuntimeContributions {
                handlers: self.handlers,
                producers: self.producers,
                conditionals: self.conditionals,
                resources: self.resources,
                managed_indexes: self.managed_indexes,
                readings: Some(self.readings),
            },
        ))
    }
}

pub struct PreparedApplicationRuntimeContributions<Schema: ApplicationSchema> {
    pub handlers: PendingMutationHandlerRegistry<Schema>,
    pub producers: super::producer::PendingProducerRegistry<Schema>,
    pub conditionals: PendingConditionalRegistry<Schema>,
    pub resources:
        super::super::application_resource::installation::PendingResourceRegistry<Schema>,
    pub readings: Option<super::super::ordinary_read::WorthQueryReadingTable>,
    pub managed_indexes:
        super::super::application_query::managed_index::ManagedIndexProviderCatalog<Schema>,
}

fn validate_inventory<Schema: ApplicationSchema>(
    installed_schema: &WorthQueryInstalledApplicationSchema<Schema>,
    mut expected: Vec<ApplicationSchemaContributionIdentity>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    expected.sort();
    let installed = installed_schema
        .contributions()
        .iter()
        .map(|row| row.identity().clone())
        .collect::<Vec<_>>();
    if expected.windows(2).any(|pair| pair[0] == pair[1]) || expected != installed {
        return Err(WorthQueryPrimaryGraphInstallationDenial::new(
            WorthQueryPrimaryGraphInstallationDenialKind::ContributionInventoryMismatch,
            "root contribution tuple differs from the installed contribution catalog",
        ));
    }
    Ok(())
}

// Schema-only programs have no runtime contributions to configure.
impl tuple_seal::Sealed for () {}

impl<Schema: ApplicationSchema> WorthQueryApplicationContributionTuple<Schema> for () {
    type Configuration = ();

    fn configure(
        installed_schema: &WorthQueryInstalledApplicationSchema<Schema>,
        (): Self::Configuration,
        contracts: WorthQueryApplicationContractCatalog<Schema>,
    ) -> Result<
        WorthQueryConfiguredApplicationContributions<Schema>,
        WorthQueryPrimaryGraphInstallationDenial,
    > {
        validate_inventory(installed_schema, Vec::new())?;
        WorthQueryConfiguredApplicationContributions::prepare(installed_schema, contracts)?
            .finish(installed_schema)
    }

    fn contracts(
        _: &worth_query_declaration::facade::application_schema::ErasedApplicationSchemaDeclaration,
    ) -> Result<
        WorthQueryApplicationContractCatalog<Schema>,
        WorthQueryPrimaryGraphInstallationDenial,
    > {
        let catalog = WorthQueryApplicationContractCatalog::default();
        catalog.validate()?;
        Ok(catalog)
    }
}

macro_rules! contribution_tuple {
    ($($Contribution:ident: $configuration:ident),+) => {
        impl<$($Contribution),+> tuple_seal::Sealed for ($($Contribution,)+) {}

        impl<Schema, $($Contribution),+> WorthQueryApplicationContributionTuple<Schema>
            for ($($Contribution,)+)
        where
            Schema: ApplicationSchema,
            $($Contribution: WorthQueryApplicationContribution<Schema>,)+
        {
            type Configuration = ($($Contribution::Configuration,)+);

            fn configure(
                installed_schema: &WorthQueryInstalledApplicationSchema<Schema>,
                configuration: Self::Configuration,
                contracts: WorthQueryApplicationContractCatalog<Schema>,
            ) -> Result<WorthQueryConfiguredApplicationContributions<Schema>, WorthQueryPrimaryGraphInstallationDenial> {
                validate_inventory(installed_schema, vec![$($Contribution::IDENTITY,)+])?;
                let mut configured = WorthQueryConfiguredApplicationContributions::prepare(
                    installed_schema,
                    contracts,
                )?;
                let ($($configuration,)+) = configuration;
                $(
                    let contribution = installed_schema.contributions().get($Contribution::IDENTITY.as_str())
                        .expect("exact contribution inventory validated before callbacks");
                    let mut setup = WorthQueryApplicationContributionSetup::new(
                        installed_schema, contribution, &mut configured.handlers, &mut configured.factories,
                        &mut configured.producers,
                        &mut configured.conditionals,
                        &mut configured.resources,
                        &mut configured.managed_indexes,
                        &mut configured.readings,
                    );
                    $Contribution::configure($configuration, &mut setup)?;
                )+
                configured.finish(installed_schema)
            }

            fn contracts(declaration: &worth_query_declaration::facade::application_schema::ErasedApplicationSchemaDeclaration) -> Result<WorthQueryApplicationContractCatalog<Schema>, WorthQueryPrimaryGraphInstallationDenial> {
                let mut catalog = WorthQueryApplicationContractCatalog::default();
                $(
                    let mut contribution = WorthQueryApplicationContributionContracts::for_contribution(
                        $Contribution::IDENTITY.as_str(), declaration,
                    );
                    $Contribution::contracts(&mut contribution)?;
                    contribution.append_to(&mut catalog)?;
                )+
                catalog.validate()?;
                Ok(catalog)
            }
        }
    };
}

contribution_tuple!(A: a);
contribution_tuple!(A: a, B: b);
contribution_tuple!(A: a, B: b, C: c);
contribution_tuple!(A: a, B: b, C: c, D: d);
contribution_tuple!(A: a, B: b, C: c, D: d, E: e);
contribution_tuple!(A: a, B: b, C: c, D: d, E: e, F: f);
contribution_tuple!(A: a, B: b, C: c, D: d, E: e, F: f, G: g);
contribution_tuple!(A: a, B: b, C: c, D: d, E: e, F: f, G: g, H: h);
contribution_tuple!(A: a, B: b, C: c, D: d, E: e, F: f, G: g, H: h, I: i);
contribution_tuple!(A: a, B: b, C: c, D: d, E: e, F: f, G: g, H: h, I: i, J: j);
contribution_tuple!(A: a, B: b, C: c, D: d, E: e, F: f, G: g, H: h, I: i, J: j, K: k);
contribution_tuple!(A: a, B: b, C: c, D: d, E: e, F: f, G: g, H: h, I: i, J: j, K: k, L: l);
