use super::ServingPhysicalRuntime;

impl ServingPhysicalRuntime {
    pub(in crate::physical_runtime) fn recovery_media(
        &self,
    ) -> &worth_store_physical_backend::QualifiedFilesystemMedia {
        &self.media
    }

    pub(in crate::physical_runtime) fn recovery_publication(
        &self,
    ) -> impl std::ops::Deref<
        Target = crate::physical_runtime::record_serving::RecordPublicationDirector,
    > + '_ {
        RecoveryPublication(
            self.admit_parts()
                .expect("recovery precedes any serving shutdown"),
        )
    }
}

struct RecoveryPublication<'a>(super::ServingParts<'a>);

impl std::ops::Deref for RecoveryPublication<'_> {
    type Target = crate::physical_runtime::record_serving::RecordPublicationDirector;

    fn deref(&self) -> &Self::Target {
        &self.0.publication
    }
}
