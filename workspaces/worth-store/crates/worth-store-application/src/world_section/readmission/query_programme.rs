//! Attach the prepared successor to the authored assembly retained by World.
use super::*;
use std::sync::Arc;
use worth_runtime_bridge::facade::{
    BridgePreparedAuthoredProgrammeHandoff, BridgeReadmittedAuthoredAssembly,
};

#[derive(Debug)]
pub enum ApplicationHomeProgrammeHandoffDenial {
    CompositionNotAttached,
    AssemblyRetained,
    InstallationNotCommitted,
    Installation(crate::ApplicationHomeTransitionIntentDenial),
    Bridge(Box<worth_runtime_bridge::facade::BridgeAuthoredProgrammeHandoffDenial>),
}
impl WorldReadmittedApplicationHome<(), (), (), (), ()> {
    pub fn handoff_query_programme(
        &mut self,
        handoff: BridgePreparedAuthoredProgrammeHandoff,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Arc<BridgeReadmittedAuthoredAssembly>, ApplicationHomeProgrammeHandoffDenial> {
        use ApplicationHomeProgrammeHandoffDenial as Denial;
        let assembly = self
            .composition
            .as_ref()
            .and_then(|composition| composition.conditional.as_ref())
            .ok_or(Denial::CompositionNotAttached)?;
        if Arc::strong_count(assembly) != 1 {
            return Err(Denial::AssemblyRetained);
        }
        let installation = self
            .home_program_transition_installation_binding()
            .map_err(Denial::Installation)?
            .ok_or(Denial::InstallationNotCommitted)?;
        assembly
            .attach_authored_programme_handoff(
                handoff,
                &self.home.context.transition.authority(),
                &installation,
                request,
            )
            .map_err(|cause| Denial::Bridge(Box::new(cause)))?;
        Ok(Arc::clone(assembly))
    }
}
