//! Attach B to the original Source and World after its real binding.
use super::super::{
    opening,
    refusal::{OpenFailure as OldPhase, WorthQueryApplicationHomeOpenRefused as OldRefused},
    runtime::*,
};
use worth_query_declaration::facade::{application_program::*, application_schema::*};
use worth_query_execution::facade::{
    application_contribution::WorthQueryBootstrapAdvancementPhase,
    application_home_integration::PreparedExistingHomeSignalProgram,
    application_installation::WorthQueryApplicationProgramRoots,
};
use worth_store_application::ApplicationHomeOpeningObservation;
pub(super) struct BoundHomeProgramTransition<B: ApplicationSchemaComposition, BP> {
    pub(super) after: PreparedExistingHomeSignalProgram<B, BP>,
    pub(super) home: DirectoryHome,
    pub(super) signal_handoff: worth_runtime_bridge::facade::BridgePreparedAuthoredProgrammeHandoff,
    pub(super) global: Option<
        std::sync::Arc<
            worth_query_execution::facade::application_installation::GlobalQueryApplication<B>,
        >,
    >,
}
impl<B, BP> BoundHomeProgramTransition<B, BP>
where
    B: ApplicationSchemaComposition,
    BP: ApplicationProgramDefinition<B> + 'static,
    BP::Outputs: ApplicationProgramOutputsShape<B> + WorthQueryApplicationProgramRoots<B>,
{
    #[inline(never)]
    pub(super) fn attach(
        self,
        phase: &WorthQueryBootstrapAdvancementPhase<'_>,
        serving: HomeServing<'_, B>,
        observation: ApplicationHomeOpeningObservation,
    ) -> Result<WorthQueryApplicationHome<B, BP>, OldRefused<B, BP>> {
        let Self {
            after,
            mut home,
            signal_handoff,
            global,
        } = self;
        let conditional =
            match home.handoff_query_programme(signal_handoff, &phase.execution_request()) {
                Ok(conditional) => conditional,
                Err(handoff) => {
                    return Err(OldRefused::from_phase(
                        OldPhase::TransitionProgrammeHandoff {
                            query: after,
                            home,
                            handoff,
                        },
                    ))
                }
            };
        let after = match after.attach_existing_home_authored_signal(conditional) {
            Ok(after) => after,
            Err(query) => {
                return Err(OldRefused::from_phase(OldPhase::ExistingSourceAttachment {
                    query,
                    home,
                }))
            }
        };
        let (query, home) =
            opening::existing::attach_world(phase, home, after, serving.checkpoint_limits)?;
        opening::service::finish_service(
            phase,
            query,
            home,
            serving,
            super::super::runtime::WorthQueryHomeOpenDisposition::Opened,
            observation,
            global,
        )
    }
}
