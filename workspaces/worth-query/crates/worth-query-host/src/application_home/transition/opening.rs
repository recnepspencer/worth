//! One physical admission chooses A transition or the ordinary fresh/current B path.
use super::super::{opening, refusal::*, request::*, runtime::*};
use super::{plan::*, refusal::*, request::*};
use worth_query_declaration::facade::{application_program::*, application_schema::*};
use worth_query_execution::facade::{
    application_contribution::*, application_home_integration::*, application_installation::*,
};
use worth_store_application::*;

mod phases;
use phases::PreparedHomeProgramOpening;

impl<'a, A, AP, B, BP, Author>
    WorthQueryApplicationHomeRequest<'a, B, BP, WorthQueryHomeProgramTransition<'a, A, AP, Author>>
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
    pub fn open_in_advancement(
        self,
        phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    ) -> Result<
        WorthQueryApplicationHome<B, BP>,
        WorthQueryHomeProgramTransitionOpenRefused<A, AP, B, BP>,
    > {
        let before = super::super::close_policy::HomeCloseFunding::from_limits(
            &self.transition.predecessor.limits,
        );
        let after = super::super::close_policy::HomeCloseFunding::from_limits(&self.limits);
        worth_execution::run_with_execution_stack(move || {
            self.open_in_advancement_on_execution_stack(phase)
        })
        .map_err(|refusal| refusal.with_close_funding(before, after))
    }

    #[inline(never)]
    fn open_in_advancement_on_execution_stack(
        self,
        phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    ) -> Result<
        WorthQueryApplicationHome<B, BP>,
        WorthQueryHomeProgramTransitionOpenRefused<A, AP, B, BP>,
    > {
        let path = match &self.location {
            WorthQueryApplicationHomeLocation::Directory(path) => Some(path.clone()),
            WorthQueryApplicationHomeLocation::MemoryOnly => None,
        };
        let ready = {
            let prepared = self.prepare_transition_opening(phase)?;
            prepared.readmit(phase)?
        };
        let home = ready.finish(phase)?;
        if let Some(path) = path {
            home.record_directory_path(path);
        }
        Ok(home)
    }

    #[inline(never)]
    fn prepare_transition_opening(
        self,
        phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    ) -> Result<
        Box<PreparedHomeProgramOpening<'a, A, AP, B, BP, Author>>,
        WorthQueryHomeProgramTransitionOpenRefused<A, AP, B, BP>,
    > {
        use WorthQueryHomeProgramTransitionDenial as Denial;
        use WorthQueryHomeProgramTransitionOpenRefused as Refused;
        super::super::secret_custody::require_provider(
            self.declaration.declares_secret_fields()
                || self
                    .transition
                    .predecessor
                    .declaration
                    .declares_secret_fields(),
            self.kms_provider.as_ref(),
        )
        .map_err(|cause| Refused::successor(OpenFailure::SecretCustody(cause).into()))?;
        let WorthQueryHomeProgramTransition {
            predecessor,
            author,
            resources,
            workflow_dispositions,
            principal_registry,
        } = self.transition;
        let author = TransitionAuthor {
            plan: author,
            principal_registry,
        };
        let WorthQueryApplicationHomeLocation::Directory(location) = self.location else {
            return Err(Refused::configuration(Denial::DirectoryRequired));
        };
        super::opening_resources::require_finite_resources(resources)
            .map_err(Refused::configuration)?;
        let after = prepare_home_program(
            self.program,
            self.roster,
            self.declaration,
            self.configuration,
            self.build,
            self.limits,
            self.authorization_time_source,
        )
        .map_err(|cause| {
            Refused::successor(WorthQueryApplicationHomeOpenRefused::from_phase(
                OpenFailure::Preparation(cause),
            ))
        })?;
        let before = prepare_home_program(
            predecessor.program,
            predecessor.roster,
            predecessor.declaration,
            predecessor.configuration,
            predecessor.build,
            predecessor.limits,
            predecessor.authorization_time_source,
        );
        let before = match before {
            Ok(before) => before,
            Err(cause) => {
                return Err(Refused::predecessor(
                    WorthQueryApplicationHomeOpenRefused::from_phase(OpenFailure::Preparation(
                        cause,
                    )),
                    after,
                ))
            }
        };
        let binding = match after.admitted_home_binding() {
            Ok(binding) => binding,
            Err(cause) => {
                return Err(Refused::successor(
                    WorthQueryApplicationHomeOpenRefused::from_phase(OpenFailure::Binding {
                        query: after,
                        cause,
                    }),
                ))
            }
        };
        let predecessor = match before.admitted_home_binding() {
            Ok(binding) => binding,
            Err(cause) => {
                return Err(Refused::predecessor(
                    WorthQueryApplicationHomeOpenRefused::from_phase(OpenFailure::Binding {
                        query: before,
                        cause,
                    }),
                    after,
                ))
            }
        };
        let mut physical = ApplicationHomeRequest::new(
            location,
            after.home_relational_definition(),
            binding,
            self.build,
        )
        .with_program_transition_predecessor(before.home_relational_definition(), predecessor)
        .with_commit_durability(self.commit_durability)
        .with_storage_budget(self.storage_budget)
        .with_wal_group_commit_policy(self.wal_group_commit_policy);
        let observation = self
            .opening_control
            .as_ref()
            .map(|control| control.observation())
            .unwrap_or_default();
        if let Some(control) = self.opening_control {
            physical = physical.with_opening_control_for_test(control);
        }
        let request = phase.execution_request();
        let admitted =
            match recover_home(physical, &request).and_then(|home| admit_home(home, &request)) {
                Ok(home) => home,
                Err(cause) => {
                    return Err(Refused::successor(
                        WorthQueryApplicationHomeOpenRefused::from_phase(OpenFailure::Physical {
                            query: after,
                            cause,
                        }),
                    ))
                }
            };
        let serving = HomeServing {
            kms_provider: self.kms_provider,
            checkpoint_limits: self.checkpoint_limits,
            branch_authorization: self.branch_authorization,
            fork_authorization: self.fork_authorization,
            external_effect_transport: self.external_effect_transport,
            global_initial_state: self.global_initial_state,
        };
        Ok(Box::new(match select_home_program_opening(admitted) {
            ApplicationHomeProgramOpening::Current(home) => {
                drop((before, author, workflow_dispositions));
                PreparedHomeProgramOpening::Current {
                    query: after,
                    home,
                    serving,
                    observation,
                    initial_state: self.initial_state,
                }
            }
            ApplicationHomeProgramOpening::TransitionRequired(home) => {
                PreparedHomeProgramOpening::Transition {
                    before,
                    after,
                    home,
                    author,
                    resources,
                    workflow_dispositions,
                    serving,
                    observation,
                }
            }
        }))
    }
}
