use super::{FilesystemMediaOwner, FilesystemMediaOwnerAdmissionDenial, MutationOwnershipDenial};
use crate::filesystem_media::artifact_mutation_coordinator::{
    CoordinatedArtifactMutation, CoordinatedArtifactNamespaceMutation,
};
use crate::filesystem_media::artifact_tree::ArtifactHandleCaches;

impl FilesystemMediaOwner {
    pub(in crate::filesystem_media) fn stop_artifact_reservations(&self) {
        self.artifact_mutations.stop_reserving();
    }

    /// Admits a mutation of `paths` after closing an append handle related to
    /// one of them; a handle of an unrelated artifact stays open.
    pub(in crate::filesystem_media) fn begin_artifact_mutation(
        &self,
        paths: Vec<String>,
    ) -> Result<CoordinatedArtifactMutation<'_>, FilesystemMediaOwnerAdmissionDenial> {
        let ownership = self.admit_mutation()?;
        let coordinated = self
            .artifact_mutations
            .coordinate(ownership, paths)
            .ok_or_else(closed_artifact_reservations)?;
        self.artifact_handles
            .invalidate_related(coordinated.paths());
        Ok(coordinated)
    }

    /// Admits an append or synchronization of `path`, keeping the append handle.
    pub(in crate::filesystem_media) fn begin_artifact_append_mutation(
        &self,
        path: String,
    ) -> Result<CoordinatedArtifactMutation<'_>, FilesystemMediaOwnerAdmissionDenial> {
        let ownership = self.admit_mutation()?;
        self.artifact_mutations
            .coordinate(ownership, vec![path])
            .ok_or_else(closed_artifact_reservations)
    }

    /// The coupled caches; `None` under a fault schedule (open per operation).
    pub(in crate::filesystem_media) fn artifact_handles(&self) -> Option<&ArtifactHandleCaches> {
        (!self.boundary.schedules_faults()).then_some(&self.artifact_handles)
    }

    /// `begin_artifact_mutation` under the namespace mutation lock.
    pub(in crate::filesystem_media) fn begin_artifact_namespace_mutation(
        &self,
        paths: Vec<String>,
    ) -> Result<CoordinatedArtifactNamespaceMutation<'_>, FilesystemMediaOwnerAdmissionDenial> {
        let namespace = self.lock_namespace_mutation()?;
        let coordinated = self
            .artifact_mutations
            .coordinate_namespace(namespace, paths)
            .ok_or_else(closed_artifact_reservations)?;
        self.artifact_handles
            .invalidate_related(coordinated.paths());
        Ok(coordinated)
    }

    /// Admits a range write of the existing file `path`, keeping the range handle.
    pub(in crate::filesystem_media) fn begin_artifact_range_write_mutation(
        &self,
        path: String,
    ) -> Result<CoordinatedArtifactMutation<'_>, FilesystemMediaOwnerAdmissionDenial> {
        let ownership = self.admit_mutation()?;
        let coordinated = self
            .artifact_mutations
            .coordinate(ownership, vec![path])
            .ok_or_else(closed_artifact_reservations)?;
        self.artifact_handles
            .invalidate_for_range_write(coordinated.paths());
        Ok(coordinated)
    }

    #[cfg(test)]
    pub(in crate::filesystem_media) fn wait_until_artifact_mutation_is_contended(&self) {
        self.artifact_mutations.wait_until_contended();
    }
}

fn closed_artifact_reservations() -> FilesystemMediaOwnerAdmissionDenial {
    FilesystemMediaOwnerAdmissionDenial::Ownership(MutationOwnershipDenial::OwnershipLost)
}
