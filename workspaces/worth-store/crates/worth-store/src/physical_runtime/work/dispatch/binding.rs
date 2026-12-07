//! The backend binding a dispatched effect carries to media.
//!
//! The backend echoes the binding it was handed in the completion it
//! reports. A completion whose binding differs was not the effect Store
//! dispatched; settlement records it as contradicted.
use worth_store_physical_backend::{
    ArtifactRangeWriteDurabilityRequirement, BackendCapabilityClaimWitness,
    BackendQueueExecutionBudgetBinding, BackendQueueExecutionCompletion,
    BackendQueueExecutionPlanBinding, BackendQueueExecutionReplayBinding,
};

use super::{PhysicalBackendRequirement, PhysicalDispatchRoute};
use crate::physical_runtime::executor::IoLane;
use crate::physical_runtime::work::{PhysicalWorkDurabilityRequirement, PhysicalWorkIntent};

/// The lane and backend binding of one admitted effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalDispatchPlan {
    lane: IoLane,
    binding: BackendQueueExecutionPlanBinding,
}

/// Whether the backend's completion reported the effect Store dispatched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalDispatchCompletion {
    Bound,
    Contradicted,
}

impl PhysicalDispatchPlan {
    pub(in crate::physical_runtime) fn lower(
        intent: &PhysicalWorkIntent,
        route: PhysicalDispatchRoute,
        backend: (PhysicalBackendRequirement, BackendCapabilityClaimWitness),
    ) -> Self {
        let (requirement, claim) = backend;
        let security = intent.security();
        let resources = intent.resources();
        let primary = BackendQueueExecutionReplayBinding::from_store_queue_replay(
            route.tag(),
            requirement.tag(),
            durability_tag(intent.durability()),
            security,
            security.tenant_scope(),
            security.key_scope(),
            security.authenticity_requirement(),
            resources.flush_epoch(),
            0,
            0,
            budget(resources.queue_shape()),
        );
        Self {
            lane: route.lane(),
            binding: BackendQueueExecutionPlanBinding::from_store_replay_binding(
                primary,
                None,
                claim.profile(),
                claim.evidence_class(),
                0,
            ),
        }
    }

    pub const fn lane(&self) -> IoLane {
        self.lane
    }

    pub const fn binding(&self) -> BackendQueueExecutionPlanBinding {
        self.binding
    }

    /// Settles the backend's completion against this plan.
    pub fn complete(
        &self,
        completion: BackendQueueExecutionCompletion,
    ) -> PhysicalDispatchCompletion {
        if completion.binding() == self.binding {
            PhysicalDispatchCompletion::Bound
        } else {
            PhysicalDispatchCompletion::Contradicted
        }
    }
}

impl PhysicalDispatchCompletion {
    pub const fn is_bound(self) -> bool {
        matches!(self, Self::Bound)
    }
}

const fn durability_tag(durability: PhysicalWorkDurabilityRequirement) -> u8 {
    match durability {
        PhysicalWorkDurabilityRequirement::ReadOnly => 1,
        PhysicalWorkDurabilityRequirement::ArtifactRangeWrite(
            ArtifactRangeWriteDurabilityRequirement::BufferedWrite,
        ) => 2,
        PhysicalWorkDurabilityRequirement::WalAppend
        | PhysicalWorkDurabilityRequirement::WalDurabilityBarrier => 3,
        PhysicalWorkDurabilityRequirement::ArtifactRangeWrite(_)
        | PhysicalWorkDurabilityRequirement::CheckpointCapture
        | PhysicalWorkDurabilityRequirement::WalReclamation
        | PhysicalWorkDurabilityRequirement::RootPublication => 4,
    }
}

const fn budget(
    shape: worth_store_physical_format::QueueProducerResourceShape,
) -> BackendQueueExecutionBudgetBinding {
    BackendQueueExecutionBudgetBinding::new(
        shape.queue_slots(),
        shape.bandwidth_tokens(),
        shape.flush_permits(),
        shape.sync_debt(),
        shape.read_ahead_windows(),
        shape.write_back_windows(),
        shape.dirty_page_budget(),
        shape.worker_permits(),
        shape.cache_residency_hints(),
        shape.reclaim_permits(),
    )
}
