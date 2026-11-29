//! Native contribution construction within already admitted bootstrap custody.
use super::super::application_contribution::WorthQueryApplicationContributionTuple;
use super::super::{
    WorthQueryPrimaryGraphApplicationRuntime, WorthQueryPrimaryGraphBootstrap,
    WorthQueryPrimaryGraphInstallationDenial,
};
use super::{
    WorthQueryApplicationLimits, WorthQueryApplicationPreparationDenial,
    WorthQueryProgramAdmissionStep,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationSchemaComposition, ApplicationSchemaDeclaration,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationSchema;
mod native_preparation;
mod publication;

pub(super) fn construct_with_contributions_in_advancement<Schema, Contributions>(
    phase: &super::super::WorthQueryBootstrapAdvancementPhase<'_>,
    declaration: ApplicationSchemaDeclaration<Schema>,
    configuration: <Contributions as WorthQueryApplicationContributionTuple<Schema>>::Configuration,
    build_identity: worth_foundational::facade::ApplicationBuildIdentity,
    limits: WorthQueryApplicationLimits,
    initial_state: impl FnOnce(
        &super::super::WorthQueryBootstrapAdvancementPhase<'_>,
        &mut WorthQueryPrimaryGraphBootstrap<Schema>,
        &WorthQueryInstalledApplicationSchema<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>,
    authorization_time_source: Option<
        crate::domain_computation::runtime_time::WorthQueryRuntimeClock,
    >,
    program_admission: Option<WorthQueryProgramAdmissionStep<'_, Schema>>,
) -> Result<WorthQueryPrimaryGraphApplicationRuntime<Schema>, WorthQueryApplicationPreparationDenial>
where
    Schema: ApplicationSchemaComposition,
    Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    let limits = limits.bind_runtime_clock(authorization_time_source.as_ref());
    let authorization_time_source = Some(authorization_time_source.unwrap_or_else(|| {
        crate::domain_computation::runtime_time::WorthQueryRuntimeClock::from_admission_clock(
            limits.admission_clock().clone(),
        )
    }));
    let prepared = native_preparation::prepare_native::<Schema, Contributions>(
        phase,
        declaration,
        configuration,
        build_identity,
        limits,
        initial_state,
        authorization_time_source,
        program_admission,
    )?;
    publication::publish(phase, prepared)
}
