//! Relative record artifact paths shared across qualified media handles.
use std::sync::OnceLock;

use worth_store_physical_backend::ArtifactTreeDirectory;

pub(in crate::physical_runtime) struct RecordArtifactDirectories {
    pub(super) families: ArtifactTreeDirectory,
    pub(super) staging: ArtifactTreeDirectory,
    pub(in crate::physical_runtime) record_family: ArtifactTreeDirectory,
    pub(in crate::physical_runtime) root_manifests: ArtifactTreeDirectory,
    pub(in crate::physical_runtime) page_segments: ArtifactTreeDirectory,
    pub(in crate::physical_runtime) segment_manifests: ArtifactTreeDirectory,
    pub(in crate::physical_runtime) arenas: ArtifactTreeDirectory,
    pub(in crate::physical_runtime) free_space_manifests: ArtifactTreeDirectory,
    pub(in crate::physical_runtime) record_staging: ArtifactTreeDirectory,
}

impl RecordArtifactDirectories {
    pub(in crate::physical_runtime) fn shared() -> &'static Self {
        static DIRECTORIES: OnceLock<RecordArtifactDirectories> = OnceLock::new();
        DIRECTORIES.get_or_init(|| {
            let families = ArtifactTreeDirectory::families();
            let staging = ArtifactTreeDirectory::staging();
            let record_family = families.child("records").expect("portable Store layout");
            let root_manifests = record_family.child("roots").expect("portable Store layout");
            let page_segments = record_family
                .child("segments")
                .expect("portable Store layout");
            let segment_manifests = record_family
                .child("segment-manifests")
                .expect("portable Store layout");
            let arenas = record_family
                .child("arenas")
                .expect("portable Store layout");
            let free_space_manifests = record_family
                .child("free-space")
                .expect("portable Store layout");
            let record_staging = staging.child("records").expect("portable Store layout");
            Self {
                families,
                staging,
                record_family,
                root_manifests,
                page_segments,
                segment_manifests,
                arenas,
                free_space_manifests,
                record_staging,
            }
        })
    }
}
