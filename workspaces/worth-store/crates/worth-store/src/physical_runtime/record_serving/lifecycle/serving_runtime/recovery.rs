use super::ServingPhysicalRuntime;

impl ServingPhysicalRuntime {
    pub(in crate::physical_runtime) fn recovery_media(
        &self,
    ) -> &worth_store_physical_backend::QualifiedFilesystemMedia {
        self.parts.work_runtime.executor.record_serving_media()
    }

    pub(in crate::physical_runtime) fn recovery_publication(
        &self,
    ) -> &crate::physical_runtime::record_serving::RecordPublicationDirector {
        &self.parts.publication
    }
}
