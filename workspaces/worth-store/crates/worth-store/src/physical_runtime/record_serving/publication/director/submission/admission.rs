use std::sync::Arc;

use super::{
    PhysicalMutationPreparationStale, PhysicalRecordSubmission, RecordPublicationDirector,
};
use crate::physical_runtime::shutdown::{InFlightOpGuard, ShutdownFence};

pub(super) struct AdmittedDirector<'a> {
    director: Arc<RecordPublicationDirector>,
    _operation: Option<InFlightOpGuard<'a>>,
}

impl std::ops::Deref for AdmittedDirector<'_> {
    type Target = RecordPublicationDirector;

    fn deref(&self) -> &Self::Target {
        &self.director
    }
}

impl PhysicalRecordSubmission {
    pub(in crate::physical_runtime) fn fenced(mut self, fence: &Arc<ShutdownFence>) -> Self {
        self.fence = Some(fence.clone());
        self
    }

    pub(super) fn enter(
        &self,
    ) -> Result<Option<InFlightOpGuard<'_>>, crate::physical_runtime::ShutdownFenceDenial> {
        self.fence
            .as_ref()
            .map(|fence| fence.enter_op())
            .transpose()
    }

    pub(super) fn admitted_director(
        &self,
    ) -> Result<AdmittedDirector<'_>, PhysicalMutationPreparationStale> {
        let operation = self
            .enter()
            .map_err(|_| PhysicalMutationPreparationStale::AdmissionStopped)?;
        let director = self
            .director
            .upgrade()
            .ok_or(PhysicalMutationPreparationStale::PublicationAuthorityReleased)?;
        Ok(AdmittedDirector {
            director,
            _operation: operation,
        })
    }
}
