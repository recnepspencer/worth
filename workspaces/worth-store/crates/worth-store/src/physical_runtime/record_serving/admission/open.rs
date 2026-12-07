use worth_store_physical_backend::{ArtifactTreeFailureKind, QualifiedFilesystemMedia};
use worth_store_physical_format::integrity::{PhysicalArtifactScope, PhysicalByteRange};
use worth_store_physical_format::{
    DurablePhysicalRootManifest, PhysicalRecordFormatDeclaration, RecordArtifactFile,
};

use crate::physical_runtime::integrity::resident_admission::root_manifest::admit_loaded_root_manifest;
use crate::physical_runtime::integrity::resident_admission::{
    load::ResidentAdmissionContext, root_protocol::admit_resident_bootstrap_catalog,
};

use super::super::residency::serving_artifacts::ServingRecordArtifacts;
use super::super::{
    admission::bootstrap::{
        backend_before_effect, BootstrapCatalogReadLimits, BootstrapTransitionFailure,
        PhysicalRecordBootstrapOwner, RecordServingStaleReason, RecordServingState,
    },
    publication::publication_residue::observe_publication_residue,
    residency::artifact_tree::RecordFamilyInventory,
    AdmittedPhysicalRecordFormat, AdmittedRecordAccessPolicy, RecordBootstrapDenial,
};
use super::integrity_denial::{classify_catalog, classify_root};
use super::transition_routes::TransitionRoutes;
mod recovery_selection;

#[derive(Clone)]
pub(super) struct CurrentRootAdmission<'a> {
    pub(super) media: &'a QualifiedFilesystemMedia,
    pub(super) loader: &'a (dyn super::super::residency::frame_ports::FrameLoadPort + Send + Sync),
    pub(super) allocation: &'a worth_store_buffer_pool::OperationAllocationGrant,
    pub(super) limits: BootstrapCatalogReadLimits,
    pub(super) generation: u64,
    pub(super) expected_format: PhysicalRecordFormatDeclaration,
    pub(super) lifecycle: std::sync::Arc<crate::physical_runtime::lifecycle::LifecycleState>,
    pub(super) route: crate::physical_runtime::PhysicalRootProtocolRoute,
    pub(super) counters: &'a crate::physical_runtime::RootProtocolRouteCounterCells,
    pub(super) resident_integrity_counters:
        &'a crate::physical_runtime::ResidentAdmissionCounterCells,
}

pub(in crate::physical_runtime::record_serving) fn open(
    media: &QualifiedFilesystemMedia,
    loader: &(dyn super::super::residency::frame_ports::FrameLoadPort + Send + Sync),
    allocation: &worth_store_buffer_pool::OperationAllocationGrant,
    format: AdmittedPhysicalRecordFormat,
    access: AdmittedRecordAccessPolicy,
    lifecycle: std::sync::Arc<crate::physical_runtime::lifecycle::LifecycleState>,
    resident_integrity_counters: &crate::physical_runtime::ResidentAdmissionCounterCells,
) -> Result<PhysicalRecordBootstrapOwner, BootstrapTransitionFailure> {
    if !access.admits(format) {
        return Err(BootstrapTransitionFailure::Denied(
            RecordBootstrapDenial::ConfigurationMismatch,
        ));
    }
    let artifacts = ServingRecordArtifacts::new(media, loader);
    let limits = BootstrapCatalogReadLimits::for_format(format, access);
    match artifacts.inventory().map_err(backend_before_effect)? {
        RecordFamilyInventory::ProvenAbsent => {
            return Err(BootstrapTransitionFailure::Denied(
                RecordBootstrapDenial::RecordFamilyAbsent,
            ));
        }
        RecordFamilyInventory::Residue => {
            return Err(BootstrapTransitionFailure::Denied(
                RecordBootstrapDenial::AmbiguousRecordFamilyResidue,
            ));
        }
        RecordFamilyInventory::Published => {}
    }
    let catalog_frame = artifacts
        .load_bounded(
            allocation,
            RecordArtifactFile::BootstrapCatalog,
            limits.catalog_bytes(),
        )
        .map_err(|failure| match failure.kind() {
            super::super::residency::frame_loading::FrameLoadFailureKind::Backend(failure)
                if failure.kind() == ArtifactTreeFailureKind::Absent =>
            {
                BootstrapTransitionFailure::Denied(RecordBootstrapDenial::CatalogMissing)
            }
            super::super::residency::frame_loading::FrameLoadFailureKind::Residency(reason) => {
                BootstrapTransitionFailure::Denied(RecordBootstrapDenial::from_residency(reason))
            }
            super::super::residency::frame_loading::FrameLoadFailureKind::Backend(failure) => {
                match failure.kind() {
                    ArtifactTreeFailureKind::AccessLimitExceeded
                    | ArtifactTreeFailureKind::Damaged => {
                        BootstrapTransitionFailure::Denied(RecordBootstrapDenial::CatalogDamaged)
                    }
                    _ => backend_before_effect(failure),
                }
            }
            _ => BootstrapTransitionFailure::Denied(RecordBootstrapDenial::CatalogDamaged),
        })?;
    let scope = PhysicalArtifactScope::bootstrap_catalog(
        media.store_identity(),
        format.declaration(),
        PhysicalByteRange::new(0, u64::from(limits.catalog_bytes()))
            .expect("the bootstrap catalog has a nonzero fixed width"),
    );
    let admission_context = ResidentAdmissionContext::new(lifecycle, resident_integrity_counters);
    let admitted =
        admit_resident_bootstrap_catalog(catalog_frame.lease(), scope, admission_context.clone())
            .map_err(classify_catalog)?;
    let catalog = admitted
        .project(admission_context)
        .map_err(classify_catalog)?;
    let observed_staging_residue = artifacts
        .has_staging_residue()
        .map_err(backend_before_effect)?;
    Ok(PhysicalRecordBootstrapOwner {
        format,
        access,
        current_root: catalog.current_root,
        observed_staging_residue,
    })
}

pub(in crate::physical_runtime::record_serving) fn load_current_root(
    media: &QualifiedFilesystemMedia,
    loader: &(dyn super::super::residency::frame_ports::FrameLoadPort + Send + Sync),
    allocation: &worth_store_buffer_pool::OperationAllocationGrant,
    bootstrap: PhysicalRecordBootstrapOwner,
    lifecycle: std::sync::Arc<crate::physical_runtime::lifecycle::LifecycleState>,
    route: crate::physical_runtime::PhysicalRootProtocolRoute,
    counters: &crate::physical_runtime::RootProtocolRouteCounterCells,
    resident_integrity_counters: &crate::physical_runtime::ResidentAdmissionCounterCells,
    recover: bool,
) -> Result<RecordServingState, BootstrapTransitionFailure> {
    let admission = CurrentRootAdmission {
        media,
        loader,
        allocation,
        limits: BootstrapCatalogReadLimits::for_format(bootstrap.format, bootstrap.access),
        generation: bootstrap.current_root.generation().get(),
        expected_format: bootstrap.format.declaration(),
        lifecycle,
        route,
        counters,
        resident_integrity_counters,
    };
    if recover {
        recovery_selection::load(admission, bootstrap)
    } else {
        load_selected_root(admission, &bootstrap)
    }
}

#[allow(
    clippy::result_large_err,
    reason = "propagate the existing bootstrap admission failure intact"
)]
pub(super) fn load_selected_root(
    admission: CurrentRootAdmission<'_>,
    bootstrap: &PhysicalRecordBootstrapOwner,
) -> Result<RecordServingState, BootstrapTransitionFailure> {
    let CurrentRootAdmission {
        media,
        loader,
        allocation,
        generation,
        counters,
        resident_integrity_counters,
        ..
    } = admission;
    let (current_root, current_root_bytes) = load_root_manifest(&admission, true)?;
    let artifacts = ServingRecordArtifacts::new(media, loader);
    let published = published_generations_below(&artifacts, generation)?;
    let previous = match published.last().copied() {
        Some(previous) => {
            let previous = CurrentRootAdmission {
                generation: previous,
                lifecycle: std::sync::Arc::clone(&admission.lifecycle),
                ..admission.clone()
            };
            Some(load_root_manifest(&previous, true)?)
        }
        None => None,
    };
    let previous_root = previous.as_ref().map(|(root, _)| root.clone());
    let (prior_roots, mut root_lengths) =
        publication_roots(&admission, &published, previous.as_ref())?;
    // Every inline append copies the tail page forward and repacking vacates
    // sealed generations, so every unnamed generation file is rediscovered.
    let mut displaced = super::displaced_segments::retained_displaced_segments(
        &prior_roots,
        &current_root,
        &artifacts,
        |root| {
            super::super::access::segment_membership::SegmentMembershipReader::with_loader(
                media,
                loader,
                bootstrap.format,
                bootstrap.access,
                root,
                std::sync::Arc::clone(&admission.lifecycle),
                resident_integrity_counters,
            )
        },
        allocation,
    )?;
    let mut routes = TransitionRoutes::new(allocation, &prior_roots, &current_root);
    // Rewrites and anchor advances that release records both remove extent
    // routes, so every retained transition is compared.
    {
        displaced.extend(super::displaced_extents::retained_displaced_extents(
            &prior_roots,
            &current_root,
            |root| {
                super::super::access::manifest_routing::ManifestReader::with_loader(
                    media,
                    loader,
                    bootstrap.format,
                    bootstrap.access,
                    root,
                    std::sync::Arc::clone(&admission.lifecycle),
                    resident_integrity_counters,
                )
            },
            |root, range, source_root| {
                super::displaced_extents::range_was_published_free(
                    &admission,
                    root,
                    range,
                    source_root,
                    bootstrap.format,
                    bootstrap.access,
                )
            },
            &mut routes,
            allocation,
        )?);
    }
    let displaced_artifacts = displaced;
    root_lengths.push(current_root_bytes);
    let publication_overheads = super::publication_charge::publication_overheads(
        &admission,
        bootstrap.format,
        bootstrap.access,
        prior_roots.iter().chain(std::iter::once(&current_root)),
        &root_lengths,
        &mut routes,
    )?;
    let free_space =
        super::current_free_space::load_free_space_manifest(&admission, &current_root)?;
    let publication_residue = observe_publication_residue(
        &artifacts,
        &current_root,
        &free_space,
        bootstrap.observed_staging_residue,
    )
    .map_err(backend_before_effect)?;
    Ok(RecordServingState {
        format: bootstrap.format,
        access: bootstrap.access,
        current_root,
        previous_root,
        prior_roots,
        displaced_artifacts,
        publication_overheads,
        publication_residue,
        free_space,
        root_protocol_counters: counters.snapshot(),
    })
}

/// Bounds the one listing of the root manifest directory at open: the
/// retained roots with their routing and custody blocks.
const ROOT_DIRECTORY_LISTING_LIMIT: usize = 1 << 20;

/// The published root generations below `generation`, oldest first. A
/// checkpoint writes only the last of the WAL-first roots it covers and the
/// pinned ones; the committed generations between were never published and
/// have no root manifest. One directory listing finds them, so open costs
/// the retained roots rather than one probe per committed generation.
fn published_generations_below(
    artifacts: &ServingRecordArtifacts<'_>,
    generation: u64,
) -> Result<Vec<u64>, BootstrapTransitionFailure> {
    Ok(artifacts
        .root_manifest_generations(ROOT_DIRECTORY_LISTING_LIMIT)
        .map_err(backend_before_effect)?
        .range(1..generation)
        .copied()
        .collect())
}

fn publication_roots(
    admission: &CurrentRootAdmission<'_>,
    published: &[u64],
    previous_root: Option<&(DurablePhysicalRootManifest, u64)>,
) -> Result<(Vec<DurablePhysicalRootManifest>, Vec<u64>), BootstrapTransitionFailure> {
    let mut prior = Vec::new();
    let mut root_lengths = Vec::new();
    for &generation in published {
        let (root, length) = match previous_root {
            Some((root, length)) if root.generation() == generation => (root.clone(), *length),
            _ => {
                let older = CurrentRootAdmission {
                    generation,
                    lifecycle: std::sync::Arc::clone(&admission.lifecycle),
                    ..admission.clone()
                };
                load_root_manifest(&older, false)?
            }
        };
        prior.push(root);
        root_lengths.push(length);
    }
    Ok((prior, root_lengths))
}

pub(super) fn load_root_manifest(
    admission: &CurrentRootAdmission<'_>,
    record_route: bool,
) -> Result<(DurablePhysicalRootManifest, u64), BootstrapTransitionFailure> {
    let root_frame = ServingRecordArtifacts::new(admission.media, admission.loader)
        .load_bounded(
            admission.allocation,
            RecordArtifactFile::RootManifest {
                generation: admission.generation,
            },
            admission.limits.current_root_bytes().get(),
        )
        .map_err(|failure| {
            BootstrapTransitionFailure::Denied(match failure.kind() {
                super::super::residency::frame_loading::FrameLoadFailureKind::Residency(reason) => {
                    RecordBootstrapDenial::from_residency(reason)
                }
                super::super::residency::frame_loading::FrameLoadFailureKind::Backend(failure) => {
                    match failure.kind() {
                        ArtifactTreeFailureKind::Absent
                        | ArtifactTreeFailureKind::AccessLimitExceeded
                        | ArtifactTreeFailureKind::Damaged => {
                            RecordBootstrapDenial::CurrentRootDamaged
                        }
                        _ => RecordBootstrapDenial::BackendUnavailable(failure),
                    }
                }
                _ => RecordBootstrapDenial::CurrentRootDamaged,
            })
        })?;
    let admitted = admit_loaded_root_manifest(
        root_frame.lease(),
        std::sync::Arc::clone(&admission.lifecycle),
        admission.media.store_identity(),
        admission.expected_format,
        admission.generation,
        admission.resident_integrity_counters,
    )
    .map_err(classify_root)?;
    let current_root = admitted
        .project(
            std::sync::Arc::clone(&admission.lifecycle),
            admission.resident_integrity_counters,
        )
        .map_err(classify_root)?;
    if record_route {
        admission.counters.observe_root(admission.route);
    }
    if !super::super::planning::policy_units::manifest_capacity_can_branch(
        current_root.node_capacity(),
    ) {
        return Err(BootstrapTransitionFailure::Denied(
            RecordBootstrapDenial::CurrentRootDamaged,
        ));
    }
    if current_root.generation() != admission.generation {
        return Err(BootstrapTransitionFailure::Stale(
            RecordServingStaleReason::CatalogSelectedRootGenerationMismatch,
        ));
    }
    Ok((current_root, root_frame.len() as u64))
}
