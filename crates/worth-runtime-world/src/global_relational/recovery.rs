use super::GlobalRelationalWorld;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::HomeIdentity;
use worth_relational::facade::{
    durability::{
        RecoveryVerificationMode, RelationalDurableMedium, RelationalDurableRecoverySource,
        RelationalRecoveryStop,
    },
    runtime::{RelationalRuntimeConstructionDenial, RelationalRuntimeDefinition},
};

#[derive(Debug)]
pub enum GlobalRelationalRecoveryDenial {
    Construction(RelationalRuntimeConstructionDenial),
    BranchTransitions,
    Recovery(RelationalRecoveryStop),
}

impl GlobalRelationalWorld {
    /// Restores the global rows from their own checkpoint and canonical tail.
    pub fn recover(
        home: HomeIdentity,
        definition: RelationalRuntimeDefinition,
        medium: Box<dyn RelationalDurableMedium>,
        source: RelationalDurableRecoverySource,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, GlobalRelationalRecoveryDenial> {
        use GlobalRelationalRecoveryDenial as Denial;
        if !source.transitions().is_empty()
            || source
                .checkpoint()
                .is_some_and(|selected| selected.covered_transitions().0 != 0)
        {
            return Err(Denial::BranchTransitions);
        }
        let mut runtime = definition
            .build_durable(medium)
            .map_err(Denial::Construction)?;
        let plan = runtime
            .durability()
            .recovery_plan_from_source(
                request,
                source,
                RecoveryVerificationMode::NormalRecoveryVerification,
            )
            .map_err(Denial::Recovery)?;
        runtime
            .durability_recovery()
            .recover(request, plan)
            .map_err(Denial::Recovery)?;
        Ok(Self::new(home, runtime))
    }
}
