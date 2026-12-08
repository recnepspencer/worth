//! Memory-only composition has no physical reopening frames.
use super::*;
#[inline(never)]
pub(super) fn open_memory<'authoring, Schema, Program>(
    request: WorthQueryApplicationHomeRequest<'authoring, Schema, Program>,
    phase: &WorthQueryBootstrapAdvancementPhase<'_>,
) -> Result<
    WorthQueryApplicationHome<Schema, Program>,
    WorthQueryApplicationHomeOpenRefused<Schema, Program>,
>
where
    Schema: ApplicationSchemaComposition,
    Program: ApplicationProgramDefinition<Schema> + 'static,
    Program::Outputs:
        ApplicationProgramOutputsShape<Schema> + WorthQueryApplicationProgramRoots<Schema>,
    Program::Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    use OpenFailure as Phase;
    use WorthQueryApplicationHomeOpenRefused as Refused;
    let secrets = request
        .kms_provider
        .map(|provider| {
            super::super::secret_custody::memory_identity().map(|home| (home, provider))
        })
        .transpose()
        .map_err(Phase::SecretCustody)?;
    let global = super::global_relational::memory::<Schema>(
        &phase.execution_request(),
        request.global_initial_state,
        request.declaration.declares_blob_fields(),
    )
    .map_err(|cause| Refused::from_phase(Phase::GlobalDefinition(cause)))?;
    let retention = super::memory_retention::MemoryFrontierRetention::new();
    let limits = request
        .limits
        .with_memory_frontier_retention(retention.port());
    let query = match request.authorization_time_source {
        Some(source) => in_memory_rostered_program_with_authorization_time_source_in_advancement(
            phase,
            request.program,
            request.roster,
            request.declaration,
            request.configuration,
            request.build,
            limits,
            request.initial_state,
            source,
        ),
        None => in_memory_rostered_program_in_advancement(
            phase,
            request.program,
            request.roster,
            request.declaration,
            request.configuration,
            request.build,
            limits,
            request.initial_state,
        ),
    };
    query
        .map(|query| {
            if let Some((home, provider)) = secrets {
                query.runtime().install_secret_custody(home, provider);
            }
            retention.bind(query.runtime().product_runtime().commit_pulse());
            query
        })
        .map(|query| {
            if let Some(authorization) = &request.fork_authorization {
                super::super::environment_fork::authorization::install_scoped_effects(
                    query.runtime(),
                    authorization,
                );
            }
            if let Some(global) = &global {
                global.bind_principal_source(query.runtime());
            }
            if let Some(transport) = request.external_effect_transport {
                query
                    .runtime()
                    .install_external_effect_transport(transport)
                    .expect("a Home this call just opened carries no transport yet");
            }
            let environments =
                crate::application_home::environment_fork::EnvironmentForks::of_memory(
                    &query,
                    retention.volatile(),
                );
            WorthQueryApplicationHome::from_inner(HomeInner {
                attachment: Default::default(),
                environments,
                query,
                global: global.map(std::sync::Arc::new),
                directory: None,
                directory_path: std::sync::OnceLock::new(),
                checkpoint_limits: request.checkpoint_limits,
                open_disposition: WorthQueryHomeOpenDisposition::Created,
                scope_access_sequence: std::sync::Mutex::default(),
                auto_key_claims: Default::default(),
                root_change: std::sync::Mutex::default(),
                owned: std::sync::Arc::default(),
                commit_watch: std::sync::Arc::default(),
                transaction_taps: std::sync::Arc::default(),
                durable_historical_bases: std::sync::OnceLock::new(),
                memory_historical_bases: std::sync::OnceLock::new(),
                blob_staging_bytes: request.storage_budget.relational_blob_staging_bytes(),
                memory_blobs: std::sync::OnceLock::new(),
                retained_branch_custody: std::sync::Mutex::default(),
                branch_authorization: request.branch_authorization,
                fork_authorization: request.fork_authorization,
            })
        })
        .map_err(|cause| Refused::from_phase(Phase::Preparation(cause)))
}
