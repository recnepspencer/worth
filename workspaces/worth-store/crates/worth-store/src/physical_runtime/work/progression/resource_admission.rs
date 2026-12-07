use super::{DispatchedPhysicalWork, ReadyPhysicalWork};
use crate::physical_runtime::work::{
    PhysicalDispatchPlan, PhysicalWorkConsumerHandle, PhysicalWorkIntent,
    PhysicalWorkPreEffectDenial, PhysicalWorkTerminalStage,
};

/// Ready work admitted along one dispatch route, carrying the plan its
/// media call binds to.
pub struct ResourceAdmittedPhysicalWork {
    ready: ReadyPhysicalWork,
    plan: PhysicalDispatchPlan,
}

impl ResourceAdmittedPhysicalWork {
    pub(in crate::physical_runtime) fn new(
        ready: ReadyPhysicalWork,
        plan: PhysicalDispatchPlan,
    ) -> Self {
        ready.admitted.mark_stage(PhysicalWorkTerminalStage::Queued);
        Self { ready, plan }
    }

    pub const fn intent(&self) -> &PhysicalWorkIntent {
        self.ready.intent()
    }

    pub const fn dispatch_plan(&self) -> &PhysicalDispatchPlan {
        &self.plan
    }

    pub fn consumer_handle(&self) -> PhysicalWorkConsumerHandle {
        PhysicalWorkConsumerHandle::new(
            self.intent().identity(),
            self.ready.readiness.ticket,
            self.ready.authority().binding(),
        )
    }

    pub(in crate::physical_runtime) fn is_cancelled(&self) -> bool {
        self.ready.admitted.is_cancelled()
    }

    pub(in crate::physical_runtime) fn into_execution_parts(
        self,
        payload_digest: Option<[u8; 32]>,
    ) -> Result<(DispatchedPhysicalWork, PhysicalDispatchPlan), PhysicalWorkPreEffectDenial> {
        let Self { ready, plan } = self;
        let ReadyPhysicalWork {
            admitted,
            readiness,
        } = ready;
        let effect_activity = admitted
            .begin_dispatch()
            .ok_or(PhysicalWorkPreEffectDenial::ConsumerCancelled)?;
        Ok((
            DispatchedPhysicalWork {
                inspection_source: None,
                admitted,
                readiness,
                effect_activity: Some(effect_activity),
                dispatch_binding: plan.binding(),
                payload_digest,
            },
            plan,
        ))
    }
}
