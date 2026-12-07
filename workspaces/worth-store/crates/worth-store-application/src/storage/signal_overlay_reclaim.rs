//! Reclaim Signal sidecars from original World retirement, including after reopen.
//! A completed program transition supersedes its exact predecessor page root.
//! Other historical page roots remain available until branch retirement.
use super::{
    ApplicationHomeReclaimStopped, ApplicationHomeStorage, PhysicalReclaimBudget,
    PhysicalReclaimPass,
};
use crate::world_section::signal_overlay_head;
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::{WorldDurableMediumDenial, WorldReadmissionDenial};
use worth_store::physical_runtime::{PhysicalReclaimPassEnd as End, PhysicalRetirementDenial};

impl ApplicationHomeStorage<'_> {
    pub(super) fn reclaim_discarded_signal_overlays(
        &self,
        request: &ExecutionRequest<'_, '_>,
        budget: PhysicalReclaimBudget,
        mut pass: PhysicalReclaimPass,
    ) -> Result<PhysicalReclaimPass, ApplicationHomeReclaimStopped> {
        let Some(world) = self.world_checkpoint.as_ref() else {
            return Ok(pass);
        };
        let available = budget.max_artifacts() - pass.retired_artifacts;
        if available == 0 && pass.end != End::Drained {
            return Ok(pass);
        }
        if !self.context.serving.has_signal_overlay_roots() {
            return Ok(pass);
        }
        let history = match world.observe_program_activation_history(request) {
            Ok(history) => history,
            Err(WorldReadmissionDenial::Medium(WorldDurableMediumDenial::Request(cause))) => {
                return Err((pass, cause).into());
            }
            Err(_) => {
                if pass.end == End::Drained {
                    pass.end = End::Denied(PhysicalRetirementDenial::Unresolved);
                }
                return Ok(pass);
            }
        };
        let Ok(superseded) = self
            .context
            .transition
            .superseded_signal_overlays(&self.context.descriptor.binding)
        else {
            if pass.end == End::Drained {
                pass.end = End::Denied(PhysicalRetirementDenial::Unresolved);
            }
            return Ok(pass);
        };
        let overlay_budget =
            PhysicalReclaimBudget::new(available, budget.max_bytes() - pass.retired_bytes);
        match self.context.serving.reclaim_discarded_signal_overlays(
            request,
            overlay_budget,
            history.retired_branch_incarnations(),
            superseded.map(signal_overlay_head),
        ) {
            Ok(overlays) => {
                pass.retired_artifacts += overlays.retired_artifacts;
                pass.retired_bytes += overlays.retired_bytes;
                if pass.end == End::Drained {
                    pass.end = overlays.end;
                }
                Ok(pass)
            }
            Err((overlays, cause)) => {
                pass.retired_artifacts += overlays.retired_artifacts;
                pass.retired_bytes += overlays.retired_bytes;
                Err((pass, cause).into())
            }
        }
    }
}
