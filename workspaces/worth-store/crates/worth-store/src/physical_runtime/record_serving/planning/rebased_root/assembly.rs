use worth_store_physical_format::{DurableFreeSpaceManifestHeader, RecordArtifactFile};

use super::{projection::ProjectedSuccessorRoot, RootRebaseContext};
use crate::physical_runtime::record_serving::publication::{PublicationPlan, RootSelectionTail};

pub(super) struct RootAssemblyContext<'a> {
    pub(super) media: &'a worth_store_physical_backend::QualifiedFilesystemMedia,
    pub(super) format: crate::physical_runtime::record_serving::AdmittedPhysicalRecordFormat,
    pub(super) current_root: &'a worth_store_physical_format::DurablePhysicalRootManifest,
}

pub(super) fn assemble_rebased_publication(
    publication: PublicationPlan,
    context: RootRebaseContext<'_>,
    generation: u64,
    projected: ProjectedSuccessorRoot,
) -> (PublicationPlan, DurableFreeSpaceManifestHeader) {
    assemble_successor(
        publication,
        RootAssemblyContext {
            media: context.media,
            format: context.format,
            current_root: context.current_root,
        },
        generation,
        projected,
    )
}

pub(super) fn assemble_successor(
    mut publication: PublicationPlan,
    context: RootAssemblyContext<'_>,
    generation: u64,
    projected: ProjectedSuccessorRoot,
) -> (PublicationPlan, DurableFreeSpaceManifestHeader) {
    projected.observe_discovery(&mut publication.observation);
    publication.generation = generation;
    publication.root = RecordArtifactFile::RootManifest { generation };
    publication.manifest = projected.root;
    publication.root_bytes = publication.manifest.encode(context.format.declaration());
    let tail = RootSelectionTail::new(
        context.media.store_identity(),
        context.format.declaration(),
        publication.candidate,
        generation,
    )
    .expect("a successor root owns one catalog candidate");
    let [previous, current, catalog] = tail
        .linked_to(context.current_root.generation())
        .expect("a successor links to the published root below it");
    publication.previous_selector_candidate = previous.artifact;
    publication.previous_selector_bytes = previous.bytes;
    publication.current_selector_candidate = current.artifact;
    publication.current_selector_bytes = current.bytes;
    debug_assert_eq!(catalog.artifact, publication.candidate);
    publication.catalog_bytes = catalog.bytes;
    publication.manifests = projected
        .manifests
        .into_iter()
        .map(|(artifact, bytes)| {
            let coordinate = worth_store_physical_format::RecordFrameCoordinate::new(
                artifact,
                0,
                u32::try_from(bytes.len()).expect("bounded manifest length"),
            )
            .expect("manifest coordinate");
            (coordinate, bytes)
        })
        .collect();
    publication.routing_metadata_bytes = publication.retained_metadata_bytes();
    (publication, projected.free_space)
}
