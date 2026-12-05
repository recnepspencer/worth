//! Finish an exact owner-created Signal branch after World retired its reference.
use super::*;
use crate::branch::WorldOwnedSignalRetirement;
use crate::lifecycle::WorldSignalRetirementDenial;

impl<D, I, E, Ctx, T> RuntimeWorldPublicationPort<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// Complete one released component after its last World history holder
    /// leaves. The Signal owner's retention fence judges outstanding custody.
    pub fn retire_released_signal_branch(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        retirement: &WorldOwnedSignalRetirement,
    ) -> Result<(), WorldSignalRetirementDenial> {
        use WorldSignalRetirementDenial as Denial;
        let owner = self.service().map_err(|_| Denial::OwnerUnavailable)?;
        if retirement.world() != owner.owner_identity() {
            return Err(Denial::ForeignWorld);
        }
        owner
            .state
            .signal
            .authored()
            .ok_or(Denial::OwnerUnavailable)?
            .retire_released_branch(execution, retirement)
    }
}
