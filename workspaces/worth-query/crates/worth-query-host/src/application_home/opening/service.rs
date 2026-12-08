//! Both Home origins consume actual custody and no-pending owner admission.
use super::*;
/// Private payloads are never returned before both actual admission phases.
struct HomeServiceCustody<Schema: ApplicationSchemaComposition, Program> {
    query: ReadmittedHomeQueryService<Schema, Program>,
    home: DirectoryHome,
}
impl<Schema: ApplicationSchemaComposition, Program: 'static> AuthorityMarker
    for HomeServiceCustody<Schema, Program>
{
}

struct SettledHomeService<Schema: ApplicationSchemaComposition, Program> {
    query: ReadmittedHomeQueryService<Schema, Program>,
    home: NoPendingApplicationHomeTransition,
}
impl<Schema: ApplicationSchemaComposition, Program: 'static> AuthorityMarker
    for SettledHomeService<Schema, Program>
{
}

pub(in crate::application_home) fn finish_service<
    Schema: ApplicationSchemaComposition,
    Program: 'static,
>(
    phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    query: ReadmittedHomeQueryService<Schema, Program>,
    home: DirectoryHome,
    HomeServing {
        kms_provider,
        checkpoint_limits,
        branch_authorization,
        fork_authorization,
        external_effect_transport,
        global_initial_state,
    }: HomeServing<'_, Schema>,
    open_disposition: WorthQueryHomeOpenDisposition,
    observation: ApplicationHomeOpeningObservation,
    migrated_global: Option<
        std::sync::Arc<
            worth_query_execution::facade::application_installation::GlobalQueryApplication<Schema>,
        >,
    >,
) -> Result<
    WorthQueryApplicationHome<Schema, Program>,
    WorthQueryApplicationHomeOpenRefused<Schema, Program>,
> {
    observation.arrive_for_test(
        ApplicationHomeOpeningStage::Custody,
        ApplicationHomeOpeningEdge::Before,
    );
    let branch_journals = super::super::HomeBranchJournals::attach(&home)
        .expect("opening owns the Home's first branch checkpoint mount");
    let environments = crate::application_home::environment_fork::EnvironmentForks::new(
        branch_journals.forks(),
        branch_journals.branch_custody(),
    );
    if let Some(authorization) = &fork_authorization {
        query.install_scoped_effect_authority(authorization.scoped_effects().clone());
    }
    if let Some(transport) = external_effect_transport {
        query
            .install_external_effect_transport(transport)
            .expect("a Home this call just opened carries no transport yet");
    }
    let journals = super::super::HomeQueryJournalOwners::attach(&home)
        .expect("opening owns the Home's first Query journal mount");
    let custody = super::custody::readmit(phase, query, home, &journals, &environments)?.consume(
        |super::custody::AdmittedHomeCustody { query, home }| {
            CustodyReadmitted::from_owner(HomeServiceCustody { query, home })
        },
    );
    observation.arrive_for_test(
        ApplicationHomeOpeningStage::Custody,
        ApplicationHomeOpeningEdge::After,
    );
    observation.arrive_for_test(
        ApplicationHomeOpeningStage::ServiceHandoff,
        ApplicationHomeOpeningEdge::Before,
    );
    let settled = custody.consume(|HomeServiceCustody { query, home }| {
        let obligations = journals.query_obligations_medium();
        let material = journals.query_corrections_medium();
        let dispatch = super::super::dispatch_journal::HomeQueryDispatchMedium::over(
            journals.query_dispatch_journal_operation(),
        );
        match home.readmit_no_pending_owners(&phase.execution_request()) {
            Ok(home) => Ok(TransitionSettled::from_owner(SettledHomeService {
                query,
                home,
            })),
            Err(home) => Err(WorthQueryApplicationHomeOpenRefused::from_phase(
                OpenFailure::OwnerAdmission {
                    query: super::super::UnadmittedHomeQueryService::retain(
                        query,
                        obligations,
                        material,
                        dispatch,
                    ),
                    home,
                },
            )),
        }
    })?;
    let (query, mut dir_home) = settled.consume(|SettledHomeService { query, home }| {
        (
            query.into_home_program_runtime(),
            home.into_no_pending_home(),
        )
    });
    if let Some(provider) = kms_provider {
        query
            .runtime()
            .install_secret_custody(dir_home.home_identity(), provider);
    }
    let global = match migrated_global {
        Some(global) => Some(global),
        None => match super::global_relational::directory::<Schema>(
            &mut dir_home,
            &phase.execution_request(),
            global_initial_state,
            query.runtime().has_blob_fields(),
        ) {
            Ok(global) => global.map(std::sync::Arc::new),
            Err(cause) => {
                return Err(WorthQueryApplicationHomeOpenRefused::from_phase(
                    OpenFailure::GlobalReadmission {
                        query,
                        home: dir_home,
                        cause: Box::new(cause),
                    },
                ))
            }
        },
    };
    if let Some(global) = &global {
        global.bind_principal_source(query.runtime());
    }
    let retained_branch_custody = match super::super::historical_cursor::branch_custody::reconcile_persisted_historical_branches_on_open(
        phase,
        query.runtime(),
        &dir_home,
    ) {
        Ok(custody) => custody,
        Err(cause) => {
            return Err(WorthQueryApplicationHomeOpenRefused::from_phase(
                OpenFailure::HistoricalBranchReconciliation {
                    query,
                    home: dir_home,
                    cause,
                },
            ));
        }
    };
    if matches!(open_disposition, WorthQueryHomeOpenDisposition::Opened)
        && let Err(cause) = super::gesture_recovery::retire_abandoned_branches(
            phase,
            query.runtime(),
            environments.branch_custody(),
        )
    {
        return Err(WorthQueryApplicationHomeOpenRefused::from_phase(
            OpenFailure::GestureRecovery {
                query,
                home: dir_home,
                cause: Box::new(cause),
            },
        ));
    }
    let home = WorthQueryApplicationHome::from_inner(super::super::runtime::HomeInner {
        attachment: Default::default(),
        query,
        global,
        blob_staging_bytes: dir_home.storage().storage_budget().relational_blob_staging_bytes(),
        directory: Some(super::super::runtime::ErasedDirectoryHome::new(dir_home)),
        directory_path: std::sync::OnceLock::new(),
        checkpoint_limits,
        open_disposition,
        scope_access_sequence: std::sync::Mutex::default(),
        auto_key_claims: Default::default(),
        root_change: std::sync::Mutex::default(),
        owned: std::sync::Arc::default(),
        commit_watch: std::sync::Arc::default(),
        transaction_taps: std::sync::Arc::default(),
        environments,
        durable_historical_bases: std::sync::OnceLock::new(),
        memory_historical_bases: std::sync::OnceLock::new(),
        memory_blobs: std::sync::OnceLock::new(),
        retained_branch_custody: std::sync::Mutex::new(retained_branch_custody),
        branch_authorization,
        fork_authorization,
    });
    observation.arrive_for_test(
        ApplicationHomeOpeningStage::ServiceHandoff,
        ApplicationHomeOpeningEdge::After,
    );
    Ok(home)
}
