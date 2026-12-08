use super::*;

// Each owned phase is consumed before its successor's stack frames begin.
pub(super) enum PreparedHomeProgramOpening<
    'a,
    A: ApplicationSchemaComposition,
    AP,
    B: ApplicationSchemaComposition,
    BP,
    Author,
> {
    Current {
        query: PreparedHomeApplication<B, BP>, home: worth_proof::HomeAdmitted<AdmittedApplicationHome>,
        serving: HomeServing<'a, B>, observation: ApplicationHomeOpeningObservation,
        initial_state: Box<dyn FnOnce(&WorthQueryBootstrapAdvancementPhase<'_>, &mut worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphBootstrap<B>, &worth_query_installation::facade::WorthQueryInstalledApplicationSchema<B>) -> Result<(), worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial> + 'a>,
    },
    Transition {
        before: PreparedHomeApplication<A, AP>, after: PreparedHomeApplication<B, BP>,
        home: worth_proof::HomeAdmitted<AdmittedApplicationHome>, author: TransitionAuthor<Author>,
        resources: worth_relational::facade::indexes::DerivedIndexMaintenanceBudget,
        workflow_dispositions: Option<worth_query_execution::facade::primary_graph::WorthQueryWorkflowDispositions>,
        serving: HomeServing<'a, B>, observation: ApplicationHomeOpeningObservation,
    },
}
pub(super) enum ReadyHomeProgramOpening<
    'a,
    A: ApplicationSchemaComposition,
    AP,
    B: ApplicationSchemaComposition,
    BP,
    Author,
> {
    Current(opening::preparation::DirectoryOpening<'a, B, BP>),
    Transition {
        before: ReadmittedExistingHomeNativeMeaning<A, AP>,
        after: PreparedHomeApplication<B, BP>,
        home: UnsharedReadmittedApplicationHome,
        author: TransitionAuthor<Author>,
        resources: worth_relational::facade::indexes::DerivedIndexMaintenanceBudget,
        workflow_dispositions:
            Option<worth_query_execution::facade::primary_graph::WorthQueryWorkflowDispositions>,
        serving: HomeServing<'a, B>,
        observation: ApplicationHomeOpeningObservation,
    },
}
impl<'a, A, AP, B, BP, Author> PreparedHomeProgramOpening<'a, A, AP, B, BP, Author>
where
    A: ApplicationSchemaComposition,
    AP: ApplicationProgramDefinition<A> + 'static,
    AP::Outputs: ApplicationProgramOutputsShape<A> + WorthQueryApplicationProgramRoots<A>,
    AP::Contributions: WorthQueryApplicationContributionTuple<A>,
    B: ApplicationSchemaComposition,
    BP: ApplicationProgramDefinition<B> + 'static,
    BP::Outputs: ApplicationProgramOutputsShape<B> + WorthQueryApplicationProgramRoots<B>,
    BP::Contributions: WorthQueryApplicationContributionTuple<B>,
    Author: FnOnce(
        &WorthQueryHomeProgramTransitionReadSource<'_, '_>,
        &WorthQueryHomeProgramTransitionTarget<'_>,
    ) -> Result<
        WorthQueryHomeProgramTransitionPlan,
        worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial,
    >,
{
    #[inline(never)]
    pub(super) fn readmit(
        self,
        phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    ) -> Result<
        Box<ReadyHomeProgramOpening<'a, A, AP, B, BP, Author>>,
        WorthQueryHomeProgramTransitionOpenRefused<A, AP, B, BP>,
    > {
        use WorthQueryHomeProgramTransitionOpenRefused as Refused;
        match self {
            Self::Current {
                query,
                home,
                serving,
                observation,
                initial_state,
            } => {
                let (query, home) = opening::preparation::readmit_native(phase, query, home)
                    .map_err(Refused::successor)?;
                Ok(Box::new(ReadyHomeProgramOpening::Current(
                    opening::preparation::DirectoryOpening {
                        query,
                        home,
                        serving,
                        observation,
                        initial_state,
                    },
                )))
            }
            Self::Transition {
                before,
                after,
                home,
                author,
                resources,
                workflow_dispositions,
                serving,
                observation,
            } => {
                let (query, home) = match opening::preparation::readmit_native(phase, before, home)
                {
                    Ok(parts) => parts,
                    Err(refused) => return Err(Refused::predecessor(refused, after)),
                };
                let (before, home) = match opening::existing::finalize_native(phase, home, query) {
                    Ok(parts) => parts,
                    Err(refused) => return Err(Refused::predecessor(refused, after)),
                };
                Ok(Box::new(ReadyHomeProgramOpening::Transition {
                    before,
                    after,
                    home,
                    author,
                    resources,
                    workflow_dispositions,
                    serving,
                    observation,
                }))
            }
        }
    }
}
impl<A, AP, B, BP, Author> ReadyHomeProgramOpening<'_, A, AP, B, BP, Author>
where
    A: ApplicationSchemaComposition,
    AP: ApplicationProgramDefinition<A> + 'static,
    AP::Outputs: ApplicationProgramOutputsShape<A> + WorthQueryApplicationProgramRoots<A>,
    AP::Contributions: WorthQueryApplicationContributionTuple<A>,
    B: ApplicationSchemaComposition,
    BP: ApplicationProgramDefinition<B> + 'static,
    BP::Outputs: ApplicationProgramOutputsShape<B> + WorthQueryApplicationProgramRoots<B>,
    BP::Contributions: WorthQueryApplicationContributionTuple<B>,
    Author: FnOnce(
        &WorthQueryHomeProgramTransitionReadSource<'_, '_>,
        &WorthQueryHomeProgramTransitionTarget<'_>,
    ) -> Result<
        WorthQueryHomeProgramTransitionPlan,
        worth_query_execution::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial,
    >,
{
    #[inline(never)]
    pub(super) fn finish(
        self,
        phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    ) -> Result<
        WorthQueryApplicationHome<B, BP>,
        WorthQueryHomeProgramTransitionOpenRefused<A, AP, B, BP>,
    > {
        match self {
            Self::Current(opening) => opening::initialization::initialize_directory(phase, opening)
                .map_err(WorthQueryHomeProgramTransitionOpenRefused::successor),
            Self::Transition {
                before,
                after,
                home,
                author,
                resources,
                workflow_dispositions,
                serving,
                observation,
            } => super::super::handoff::transition(
                phase,
                before,
                after,
                home,
                author,
                resources,
                workflow_dispositions,
                serving,
                observation,
            ),
        }
    }
}
