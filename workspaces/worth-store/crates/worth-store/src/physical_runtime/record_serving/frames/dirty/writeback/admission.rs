use crate::physical_runtime::{PhysicalDispatchRoute, PhysicalWorkAdmission};

use super::{
    super::failure::{PhysicalWritebackFailureCause, PhysicalWritebackTransitionFailure},
    AdmittedPhysicalWriteback, FrameWritebackPort, ReadyPhysicalWriteback,
};
use crate::physical_runtime::record_serving::frames::scheduled_writeback::AdmittedWritebackFrame;

impl FrameWritebackPort {
    /// Binds the claim to the ready intent before admitting it for dispatch.
    pub(in crate::physical_runtime::record_serving) fn admit(
        &self,
        ready: ReadyPhysicalWriteback,
    ) -> Result<AdmittedPhysicalWriteback, PhysicalWritebackTransitionFailure> {
        let ReadyPhysicalWriteback {
            ready,
            claim,
            dirty,
        } = ready;
        let admit = || {
            let runtime = self
                .runtime
                .upgrade()
                .ok_or(PhysicalWritebackFailureCause::RuntimeReleased)?;
            PhysicalWorkAdmission::require_ready_current(
                &runtime.submission,
                &ready,
                &runtime.health,
            )
            .map_err(PhysicalWritebackFailureCause::PreEffect)?;
            let frame = AdmittedWritebackFrame::bind(claim, ready.intent())
                .map_err(PhysicalWritebackFailureCause::WritebackAdmission)?;
            let work = self
                .dispatch
                .admit(ready, PhysicalDispatchRoute::RecordWrite)
                .map_err(PhysicalWritebackFailureCause::Dispatch)?;
            Ok((work, frame))
        };
        let (work, frame) = match admit() {
            Ok(admitted) => admitted,
            Err(cause) => return Err(PhysicalWritebackTransitionFailure::new(cause, dirty)),
        };
        Ok(AdmittedPhysicalWriteback { work, frame, dirty })
    }
}
