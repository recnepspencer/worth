//! The stopped World and Serving Native remain owned through coupled selection.
use crate::{ApplicationHomeCloseDenial as Denial, WorldReadmittedApplicationHome};
use worth_execution::ExecutionRequest;

pub(super) fn settle_before_world_drop<D, I, E, Ctx, T>(
    home: &mut WorldReadmittedApplicationHome<D, I, E, Ctx, T>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    let needs_checkpoint = home
        .home
        .context
        .world_close_checkpoint
        .get_mut()
        .unwrap_or_else(|error| error.into_inner())
        .is_none();
    if needs_checkpoint {
        // Joined first: no upkeep cycle opens an attempt beside or after this
        // settlement. A panicked worker is the close result even when a
        // pending attempt settles here; settling it still frees its slot.
        let upkeep = home.home.context.checkpoint.retire_background_upkeep();
        let prior = crate::checkpoint::close_settlement::settle(
            &home.home.context.serving,
            &home.home.context.checkpoint,
            request,
        )
        .map_err(crate::close::checkpoint_settlement_denial)?;
        let result = match (upkeep, prior) {
            (Err(panicked), _) => Err(panicked),
            (Ok(()), Some(prior)) => prior,
            (Ok(()), None) => close_capture(home),
        };
        if let Some(pending) = home.home.checkpoint_observation() {
            return Err(Denial::CheckpointRecoveryRequired(pending));
        }
        home.home
            .context
            .world_close_checkpoint
            .get_mut()
            .unwrap_or_else(|error| error.into_inner())
            .store(result);
    }
    // A settled failure does not veto otherwise lawful release. Actual
    // cancellation/deadline still returns this SAME stopped, owning World.
    crate::close::posture::interrupted(request).map_err(Denial::Execution)
}

fn close_capture<D, I, E, Ctx, T>(
    home: &WorldReadmittedApplicationHome<D, I, E, Ctx, T>,
) -> Result<crate::ApplicationHomeCheckpoint, crate::ApplicationHomeCheckpointDenial>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    E: Send + Sync + 'static,
    Ctx: Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    if home.home.context.checkpoint.is_discard_unresolved() {
        return Err(crate::ApplicationHomeCheckpointDenial::DiscardUnresolved);
    }
    if home.home.context.checkpoint.is_derived_discarded() {
        return Err(crate::ApplicationHomeCheckpointDenial::DerivedStateDiscarded);
    }
    home.checkpoint_operation(crate::ApplicationHomeCheckpointLimits::default())?
        .checkpoint_for_close()
}
