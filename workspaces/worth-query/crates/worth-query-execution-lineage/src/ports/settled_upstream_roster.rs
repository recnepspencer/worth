//! Fund the decision's custody of the exact prerequisite roster.
use super::SettledUpstreamRoster;
use worth_relational::facade::{
    identity::EntityId, transactions::RelationalExecutionDenialCause as Cause,
};

impl SettledUpstreamRoster {
    pub fn collect(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        root: EntityId,
        members: impl Iterator<Item = EntityId>,
    ) -> Result<Self, Cause> {
        let (_, upper) = members.size_hint();
        let count = upper.ok_or_else(|| Cause::AllocationFailed)?;
        // The reservation follows the roster into the decision's tree of
        // admitted identities, including capacity for ordered membership.
        let bytes = count.saturating_mul(std::mem::size_of::<EntityId>() * 4) as u64;
        let reservation = execution
            .allocation_policy()
            .reserve_memory(bytes)
            .map_err(|_| Cause::AllocationFailed)?;
        let mut admitted = Vec::new();
        admitted
            .try_reserve_exact(count)
            .map_err(|_| Cause::AllocationFailed)?;
        execution
            .run_native_with_checkpoint(|context| {
                for member in members {
                    if context.has_accounting() {
                        context.checkpoint(count.max(1).ilog2() as u64 + 1)?;
                    } else {
                        context.poll()?;
                    }
                    admitted.push(member);
                }
                Ok(())
            })
            .map_err(Cause::from)?
            .0
            .map_err(|cause: worth_execution::MapKernelStop| {
                Cause::from(worth_execution::WorkCeilingDenial::Stopped(cause))
            })?;
        Ok(Self {
            root,
            members: admitted,
            reservation,
        })
    }
}
