use worth_proof::TransitionOutcome;
use worth_store_physical_backend::ArtifactRangeWriteDurabilityRequirement;

#[cfg(feature = "certification-test-authority")]
use crate::physical_runtime::ReadyPhysicalWork;
use crate::physical_runtime::{
    PhysicalMutationWorkRequest, PhysicalWorkAdmission, PhysicalWorkScope,
};

use super::{
    super::{
        failure::{PhysicalWritebackFailureCause, PhysicalWritebackTransitionFailure},
        AdmittedDirtyFrame,
    },
    FrameWritebackPort, PreparedPhysicalWriteback, ReadyPhysicalWriteback,
};

impl FrameWritebackPort {
    pub(in crate::physical_runtime::record_serving) fn prepare(
        &self,
        dirty: AdmittedDirtyFrame,
        durability: ArtifactRangeWriteDurabilityRequirement,
    ) -> Result<PreparedPhysicalWriteback, PhysicalWritebackTransitionFailure> {
        let _call = match self.require_current_dirty(&dirty) {
            Ok(call) => call,
            Err(cause) => return Err(PhysicalWritebackTransitionFailure::new(cause, dirty)),
        };
        self.frame_ports.observe_writeback_attempt();
        let claim = match self.frame_ports.claim_writeback(dirty.coordinate()) {
            Ok(claim) => claim,
            Err(denial) => {
                return Err(PhysicalWritebackTransitionFailure::new(
                    PhysicalWritebackFailureCause::Residency(denial),
                    dirty,
                ))
            }
        };
        let request = match PhysicalMutationWorkRequest::exact_write(
            PhysicalWorkScope::one(dirty.coordinate()),
            self.record.frame_writeback_basis(),
            self.record.custody(),
            durability,
        ) {
            Ok(request) => request,
            Err(_) => {
                return Err(PhysicalWritebackTransitionFailure::new(
                    PhysicalWritebackFailureCause::SubmissionRejected,
                    dirty,
                ))
            }
        };
        let receipt = match self.submission.submit(request).into_raw() {
            TransitionOutcome::Success(receipt) => receipt,
            _ => {
                return Err(PhysicalWritebackTransitionFailure::new(
                    PhysicalWritebackFailureCause::SubmissionRejected,
                    dirty,
                ))
            }
        };
        Ok(PreparedPhysicalWriteback {
            receipt,
            claim,
            dirty,
        })
    }

    pub(in crate::physical_runtime::record_serving) fn request_ready(
        &self,
        prepared: PreparedPhysicalWriteback,
    ) -> Result<ReadyPhysicalWriteback, PhysicalWritebackTransitionFailure> {
        let PreparedPhysicalWriteback {
            receipt,
            claim,
            dirty,
        } = prepared;
        let Some(runtime) = self.runtime.upgrade() else {
            return Err(PhysicalWritebackTransitionFailure::new(
                PhysicalWritebackFailureCause::RuntimeReleased,
                dirty,
            ));
        };
        let admitted = match PhysicalWorkAdmission::admit(
            &runtime.submission,
            receipt,
            &self.physical,
            &runtime.health,
        ) {
            Ok(admitted) => admitted,
            Err(denial) => {
                return Err(PhysicalWritebackTransitionFailure::new(
                    PhysicalWritebackFailureCause::PreEffect(denial),
                    dirty,
                ))
            }
        };
        match runtime.readiness.request(admitted) {
            Ok(ready) => Ok(ReadyPhysicalWriteback {
                ready,
                claim,
                dirty,
            }),
            Err(denial) => Err(PhysicalWritebackTransitionFailure::new(
                PhysicalWritebackFailureCause::PreEffect(denial),
                dirty,
            )),
        }
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::record_serving) fn bind_retry_ready(
        &self,
        ready: ReadyPhysicalWork,
        dirty: AdmittedDirtyFrame,
    ) -> Result<ReadyPhysicalWriteback, PhysicalWritebackTransitionFailure> {
        let _call = match self.require_current_dirty(&dirty) {
            Ok(call) => call,
            Err(cause) => return Err(PhysicalWritebackTransitionFailure::new(cause, dirty)),
        };
        let [coordinate] = ready.intent().scope().coordinates() else {
            return Err(PhysicalWritebackTransitionFailure::new(
                PhysicalWritebackFailureCause::SubmissionRejected,
                dirty,
            ));
        };
        if *coordinate != dirty.coordinate() {
            return Err(PhysicalWritebackTransitionFailure::new(
                PhysicalWritebackFailureCause::SubmissionRejected,
                dirty,
            ));
        }
        self.frame_ports.observe_writeback_attempt();
        let claim = match self.frame_ports.claim_writeback(dirty.coordinate()) {
            Ok(claim) => claim,
            Err(denial) => {
                return Err(PhysicalWritebackTransitionFailure::new(
                    PhysicalWritebackFailureCause::Residency(denial),
                    dirty,
                ))
            }
        };
        Ok(ReadyPhysicalWriteback {
            ready,
            claim,
            dirty,
        })
    }
}
