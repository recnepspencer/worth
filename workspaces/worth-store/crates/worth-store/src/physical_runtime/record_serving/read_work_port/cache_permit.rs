use crate::physical_runtime::executor::{AdmissibleWork, ExecutorRefusal, IoLane, IoPermit};
use crate::physical_runtime::PhysicalWorkPreEffectDenial;

use super::{CanonicalRecordReadFailure, CanonicalRecordReadPort};

impl CanonicalRecordReadPort {
    pub(in crate::physical_runtime::record_serving) fn admit_cache_lookup(
        &self,
    ) -> Result<IoPermit, CanonicalRecordReadFailure> {
        self.dispatch
            .executor()
            .gate()
            .acquire(&AdmissibleWork::shutdown_bound(IoLane::ForegroundRead))
            .map_err(|denial| {
                let cause = match denial {
                    ExecutorRefusal::Cancelled => PhysicalWorkPreEffectDenial::ConsumerCancelled,
                    _ => PhysicalWorkPreEffectDenial::AdmissionStopped,
                };
                CanonicalRecordReadFailure::PreEffect(cause)
            })
    }
}
