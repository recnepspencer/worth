use worth_query_declaration::facade::application_schema::{
    observed::WorthObservedChannel, ApplicationBindingContext, ApplicationSchema,
};

use worth_query_execution_lineage::facade::primary_graph::ordinary_read::ObservedRegistrationDenial;

use super::{
    WorthQueryApplicationContributionSetup, WorthQueryPrimaryGraphInstallationDenial as Denial,
    WorthQueryPrimaryGraphInstallationDenialKind as Kind,
};

impl<S: ApplicationSchema> WorthQueryApplicationContributionSetup<'_, S> {
    /// Install the declared channel with this Home's live Signal topology.
    pub fn observed_channel<C: WorthObservedChannel<S>>(&mut self) -> Result<(), Denial> {
        let refuse = |detail: &dyn std::fmt::Debug| {
            Denial::new(
                Kind::BindingNotInstalled,
                format!("observed channel {}: {detail:?}", C::WIRE_ID),
            )
        };
        self.installed_schema
            .ability(C::publish_ability())
            .map_err(|cause| refuse(&cause))?;
        self.installed_schema
            .principal_binding(C::Context::principal_binding())
            .map_err(|cause| refuse(&cause))?;
        self.readings
            .register_observed::<S, C>()
            .map_err(|cause: ObservedRegistrationDenial| refuse(&cause))
    }
}
