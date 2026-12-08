//! Compose the Query owner's actual custody admission with the same Home.
use super::*;
mod navigation_audit;
impl<Schema, Program> super::super::runtime::WorthQueryApplicationHome<Schema, Program> {
    /// Receiver-owned stop of an actual prepared Home frame before effects.
    #[doc(hidden)]
    pub fn stop_next_prepared_dispatch_publication_for_test(&self) {
        self.directory
            .as_ref()
            .expect("this physical control requires a Directory Home")
            .query_journal(worth_store_application::QueryJournalStreamId::Dispatch)
            .stop_next_prepared_publication_for_test();
    }
}
pub(super) struct AdmittedHomeCustody<Schema: ApplicationSchemaComposition, Program> {
    pub(super) query: ReadmittedHomeQueryService<Schema, Program>,
    pub(super) home: DirectoryHome,
}
impl<Schema: ApplicationSchemaComposition, Program: 'static> AuthorityMarker
    for AdmittedHomeCustody<Schema, Program>
{
}
pub(super) fn readmit<Schema: ApplicationSchemaComposition, Program: 'static>(
    phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    query: ReadmittedHomeQueryService<Schema, Program>,
    home: DirectoryHome,
    journals: &super::super::HomeQueryJournalOwners,
    environments: &std::sync::Arc<crate::application_home::environment_fork::EnvironmentForks>,
) -> Result<
    CustodyReadmitted<AdmittedHomeCustody<Schema, Program>>,
    WorthQueryApplicationHomeOpenRefused<Schema, Program>,
> {
    let request = phase.execution_request();
    let obligations = journals.query_obligations_medium();
    let material = journals.query_corrections_medium();
    let dispatch = super::super::dispatch_journal::HomeQueryDispatchMedium::over(
        journals.query_dispatch_journal_operation(),
    );
    // Before any recovered effect is read, every branch a fork owns is governed.
    let governance = environments
        .readmit(&request)
        .map_err(HomeCustodyReadmissionDenial::Forks)
        .and_then(|()| {
            environments
                .branch_custody()
                .readmit(&request)
                .map_err(HomeCustodyReadmissionDenial::BranchCustody)
        })
        .and_then(|()| {
            environments
                .branch_custody()
                .readmit_review_frontiers(&request)
                .map_err(HomeCustodyReadmissionDenial::BranchCustody)
        })
        .and_then(|()| {
            super::redo_custody::reconcile(&home, environments.branch_custody(), &request)
        })
        .and_then(|()| navigation_audit::reconcile(&home, environments.branch_custody(), &request))
        .and_then(|()| {
            query
                .install_environments(std::sync::Arc::clone(environments) as _)
                .then_some(())
                .ok_or(HomeCustodyReadmissionDenial::ForkGovernanceAlreadyInstalled)
        });
    if let Err(cause) = governance {
        return Err(WorthQueryApplicationHomeOpenRefused::from_phase(
            OpenFailure::CustodyReadmission {
                query: super::super::UnadmittedHomeQueryService::retain(
                    query,
                    obligations,
                    material,
                    dispatch,
                ),
                home,
                cause,
            },
        ));
    }
    let query = match query.readmit_custody(
        &request,
        std::sync::Arc::clone(&obligations),
        std::sync::Arc::clone(&material),
        std::sync::Arc::clone(&dispatch),
    ) {
        Ok(admitted) => admitted.consume(|query| query),
        Err(refused) => {
            let (query, cause) = refused.into_parts();
            return Err(WorthQueryApplicationHomeOpenRefused::from_phase(
                OpenFailure::CustodyReadmission {
                    query: super::super::UnadmittedHomeQueryService::retain(
                        query,
                        obligations,
                        material,
                        dispatch,
                    ),
                    home,
                    cause: HomeCustodyReadmissionDenial::Query(cause),
                },
            ));
        }
    };
    match admit_to_home(&query, journals, &request) {
        Ok(()) => Ok(CustodyReadmitted::from_owner(AdmittedHomeCustody {
            query,
            home,
        })),
        Err(cause) => Err(WorthQueryApplicationHomeOpenRefused::from_phase(
            OpenFailure::CustodyReadmission {
                query: super::super::UnadmittedHomeQueryService::retain(
                    query,
                    obligations,
                    material,
                    dispatch,
                ),
                home,
                cause,
            },
        )),
    }
}

/// The Home accepts each Query owner's decoded prefix only as its actual journal head.
fn admit_to_home<Schema: ApplicationSchemaComposition, Program: 'static>(
    query: &ReadmittedHomeQueryService<Schema, Program>,
    journals: &super::super::HomeQueryJournalOwners,
    request: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<(), HomeCustodyReadmissionDenial> {
    let material = query
        .correction_material_admission()
        .expect("successful Query material admission retains its exact proof");
    journals
        .admit_query_corrections(material, request)
        .map_err(|cause| {
            HomeCustodyReadmissionDenial::Query(
                QueryHomeCustodyReadmissionDenial::CorrectionMaterial(cause),
            )
        })?;
    let obligations = query
        .program_support_admission()
        .expect("successful Query admission retains its proof");
    journals
        .admit_query_obligations(obligations, request)
        .map_err(|cause| {
            HomeCustodyReadmissionDenial::Query(QueryHomeCustodyReadmissionDenial::ProgramSupport(
                cause,
            ))
        })?;
    let dispatch = query
        .dispatch_custody_admission()
        .expect("successful Query admission retains its dispatch proof");
    journals
        .admit_query_dispatch(dispatch, request)
        .map_err(HomeCustodyReadmissionDenial::DispatchJournal)
}
