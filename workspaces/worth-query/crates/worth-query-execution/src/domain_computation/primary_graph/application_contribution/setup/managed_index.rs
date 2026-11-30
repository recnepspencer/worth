//! One installed provider with optional inverse routing and row-local refinement.
use super::*;
use crate::domain_computation::primary_graph::application_query::{
    managed_index::{
        index_fold::WorthQueryManagedIndexFold,
        refinement::{RefinementCallbacks, WorthQueryManagedIndexRowRefinement},
        ManagedIndexProviderCatalog,
    },
    WorthQueryManagedIndexPredicateProvider, WorthQueryManagedIndexProvider,
    WorthQueryManagedIndexRefinementProvider,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphInstallationDenialKind as Kind;
use worth_query_declaration::facade::application_query::{
    ApplicationManagedIndexBinding, ApplicationManagedIndexMembership,
};

type Installer<S, I, P> = fn(
    &mut ManagedIndexProviderCatalog<S>,
    &WorthQueryInstalledApplicationSchema<S>,
    &str,
    P,
    Option<RefinementCallbacks<S, I, P>>,
    bool,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>;

/// Composes optional mechanics over one provider object and one installation authority.
pub struct WorthQueryManagedIndexProviderRegistration<'registration, 'setup, S, I, P>
where
    S: ApplicationSchema + 'static,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
{
    setup: &'registration mut WorthQueryApplicationContributionSetup<'setup, S>,
    provider: P,
    refinement: Option<RefinementCallbacks<S, I, P>>,
    install: Installer<S, I, P>,
    require_verified_footprint: bool,
    /// A requested mechanic the declaration or provider does not support.
    unsupported: bool,
}
impl<S, I, P> WorthQueryManagedIndexProviderRegistration<'_, '_, S, I, P>
where
    S: ApplicationSchema + 'static,
    I: ApplicationManagedIndexBinding<S>,
    P: WorthQueryManagedIndexProvider<S, I>,
{
    pub fn with_predicate_routing(mut self) -> Self
    where
        P: WorthQueryManagedIndexPredicateProvider<S, I>,
    {
        self.install = ManagedIndexProviderCatalog::register_predicate::<I, P>;
        self
    }
    pub fn with_refinement(mut self) -> Self
    where
        P: WorthQueryManagedIndexRefinementProvider<S, I>,
    {
        self.refinement = Some(RefinementCallbacks::provided());
        self
    }
    /// Refine candidates with one row function under the index's declared
    /// `REFINEMENT`, so a stock provider needs no refining wrapper. Accepting a
    /// row the provider does not match stays impossible: only its matches are refined.
    pub fn with_row_refinement(
        mut self,
        refine: WorthQueryManagedIndexRowRefinement<S, I, P::Denial>,
    ) -> Self {
        self.refinement = RefinementCallbacks::row(refine);
        self.unsupported |= self.refinement.is_none();
        self
    }
    /// Require this provider to fold its Source into the index's declared
    /// summary. Another summary type does not compile; an unchecked tree or a
    /// provider without a fold identity is refused at installation.
    pub fn with_fold(mut self) -> Self
    where
        I: WorthQueryManagedIndexFold<S, Summary = P::Summary>,
    {
        self.unsupported |= I::MEMBERSHIP
            != ApplicationManagedIndexMembership::CheckedSummarySourceTree
            || self.provider.fold_identity().is_none();
        self
    }
    /// Require all installed Parent reads to produce a verified realized footprint.
    pub fn require_verified_footprint(mut self) -> Self {
        self.require_verified_footprint = true;
        self
    }

    pub fn install(self) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        if self.unsupported {
            return Err(WorthQueryPrimaryGraphInstallationDenial::new(
                Kind::ManagedIndexProviderMeaningMismatch,
                I::NAME,
            ));
        }
        self.setup.require_owned_query::<I::SourceBinding>()?;
        (self.install)(
            self.setup.managed_indexes,
            self.setup.installed_schema,
            self.setup.contribution.identity().as_str(),
            self.provider,
            self.refinement,
            self.require_verified_footprint,
        )
    }
}
impl<'setup, S: ApplicationSchema + 'static> WorthQueryApplicationContributionSetup<'setup, S> {
    pub fn managed_index_provider<I, P>(
        &mut self,
        provider: P,
    ) -> WorthQueryManagedIndexProviderRegistration<'_, 'setup, S, I, P>
    where
        I: ApplicationManagedIndexBinding<S>,
        P: WorthQueryManagedIndexProvider<S, I>,
    {
        WorthQueryManagedIndexProviderRegistration {
            setup: self,
            provider,
            refinement: None,
            require_verified_footprint: false,
            unsupported: false,
            install: ManagedIndexProviderCatalog::register::<I, P>,
        }
    }
    /// Installs inverse routing on the same actual provider object.
    pub fn managed_index_with_predicate_routing<I, P>(
        &mut self,
        provider: P,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
    where
        I: ApplicationManagedIndexBinding<S>,
        P: WorthQueryManagedIndexPredicateProvider<S, I>,
    {
        self.managed_index_provider::<I, P>(provider)
            .with_predicate_routing()
            .install()
    }
    /// Installs the declared candidate provider without optional mechanics.
    pub fn managed_index<I, P>(
        &mut self,
        provider: P,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
    where
        I: ApplicationManagedIndexBinding<S>,
        P: WorthQueryManagedIndexProvider<S, I>,
    {
        self.managed_index_provider::<I, P>(provider).install()
    }
}
