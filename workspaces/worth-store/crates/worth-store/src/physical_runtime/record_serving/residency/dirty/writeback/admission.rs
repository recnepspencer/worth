use worth_store_buffer_pool::{
    BufferPoolQueueDeclarationContext, BufferPoolQueueGroupingScope,
    BufferPoolWritebackQueueExecutionDeclaration,
};
use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;

use crate::physical_runtime::{
    PhysicalDispatchRoute, PhysicalWorkAdmission, ReadyPhysicalWork, ResourceAdmittedPhysicalWork,
};

use super::{
    super::failure::{PhysicalWritebackFailureCause, PhysicalWritebackTransitionFailure},
    AdmittedPhysicalWriteback, FrameWritebackPort, ReadyPhysicalWriteback,
};
use crate::physical_runtime::record_serving::residency::scheduled_writeback::PhysicalScheduledWriteback;

impl FrameWritebackPort {
    /// Admits one ready writeback for dispatch on the record write route.
    ///
    /// The pool declares the exact frame, store, custody scope and range
    /// posture of the claim; a declaration naming other work than the ready
    /// intent is refused before dispatch.
    pub(in crate::physical_runtime::record_serving) fn admit(
        &self,
        ready: ReadyPhysicalWriteback,
    ) -> Result<AdmittedPhysicalWriteback, PhysicalWritebackTransitionFailure> {
        let ReadyPhysicalWriteback {
            ready,
            claim,
            dirty,
            durability,
        } = ready;
        let identity = ready.intent().identity();
        let admitted = self
            .writeback_declaration(&ready, &claim, durability)
            .and_then(|declaration| {
                self.admit_ready_work(ready, &claim, declaration)
                    .map(|work| (work, declaration))
            });
        let (work, declaration) = match admitted {
            Ok(admitted) => admitted,
            Err(cause) => return Err(PhysicalWritebackTransitionFailure::new(cause, dirty)),
        };
        debug_assert_eq!(work.intent().identity(), identity);
        Ok(AdmittedPhysicalWriteback {
            work,
            claim,
            declaration,
            dirty,
        })
    }

    fn admit_ready_work(
        &self,
        ready: ReadyPhysicalWork,
        claim: &worth_store_buffer_pool::PhysicalWritebackClaim,
        declaration: BufferPoolWritebackQueueExecutionDeclaration,
    ) -> Result<ResourceAdmittedPhysicalWork, PhysicalWritebackFailureCause> {
        let runtime = self
            .runtime
            .upgrade()
            .ok_or(PhysicalWritebackFailureCause::RuntimeReleased)?;
        PhysicalWorkAdmission::require_ready_current(&runtime.submission, &ready, &runtime.health)
            .map_err(PhysicalWritebackFailureCause::PreEffect)?;
        PhysicalScheduledWriteback::validate(claim, &declaration, ready.intent())
            .map_err(PhysicalWritebackFailureCause::WritebackAdmission)?;
        self.dispatch
            .admit(ready, PhysicalDispatchRoute::RecordWrite)
            .map_err(PhysicalWritebackFailureCause::Dispatch)
    }

    fn writeback_declaration(
        &self,
        ready: &ReadyPhysicalWork,
        claim: &worth_store_buffer_pool::PhysicalWritebackClaim,
        durability: ArtifactRangeWriteDurabilityRequirement,
    ) -> Result<BufferPoolWritebackQueueExecutionDeclaration, PhysicalWritebackFailureCause> {
        let intent = ready.intent();
        let resources = intent.resources();
        let context = BufferPoolQueueDeclarationContext::new(
            BufferPoolQueueGroupingScope::new(intent.custody_scope()),
            resources.flush_epoch(),
            resources.queue_shape(),
        );
        self.frame_ports
            .writeback_declaration(claim, context, durability)
            .map_err(PhysicalWritebackFailureCause::Residency)
    }
}
