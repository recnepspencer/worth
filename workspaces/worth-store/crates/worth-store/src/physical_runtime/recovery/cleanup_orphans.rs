use std::collections::BTreeSet;

use worth_store_physical_backend::{
    ArtifactTreeDirectory, ArtifactTreeFailureKind, ArtifactTreeFile, QualifiedFilesystemMedia,
};
use worth_store_physical_format::{
    DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest, RecordArtifactFile,
    RootSelectorRole,
};

use crate::physical_runtime::record_serving::residency::artifact_tree::layout::RecordArtifactDirectories;

use super::RecoveryFailureKind;

const DIRECTORY_ENTRY_LIMIT: usize = 1 << 20;

/// Plan deletion against the selected root's allocation cursors. Segment
/// revisions use their own counters, so comparing them to a root generation
/// would miss dead allocations and could remove selected pages.
pub(super) fn plan(
    media: &QualifiedFilesystemMedia,
    base: &DurablePhysicalRootManifest,
    free: &DurableFreeSpaceManifestHeader,
    copy_arenas: &BTreeSet<u64>,
) -> Result<Vec<ArtifactTreeFile>, RecoveryFailureKind> {
    let directories = RecordArtifactDirectories::shared();
    let mut files = Vec::new();
    for directory in [
        &directories.root_manifests,
        &directories.free_space_manifests,
        &directories.segment_manifests,
        &directories.page_segments,
        &directories.arenas,
        &directories.record_staging,
    ] {
        let tree = media.artifact_tree();
        tree.visit_file_names_bounded(directory, DIRECTORY_ENTRY_LIMIT, |name| {
            if is_orphan(directory, &name, base, free, copy_arenas)
                && let Ok(file) = directory.file(name)
            {
                files.push(file);
            }
        })
        .map_err(|failure| match failure.kind() {
            ArtifactTreeFailureKind::AccessLimitExceeded => {
                RecoveryFailureKind::ResourceLimitExceeded {
                    limit: "orphan directory entries",
                    observed: DIRECTORY_ENTRY_LIMIT as u64 + 1,
                    cap: DIRECTORY_ENTRY_LIMIT as u64,
                }
            }
            _ => RecoveryFailureKind::media("list orphan candidates", failure),
        })?;
    }
    Ok(files)
}

pub(super) fn remove(
    media: &QualifiedFilesystemMedia,
    files: Vec<ArtifactTreeFile>,
    removed: &mut u64,
) -> Result<(), RecoveryFailureKind> {
    let tree = media.artifact_tree();
    for file in files {
        tree.remove_file_durably(&file)
            .map_err(|failure| RecoveryFailureKind::media("discard orphan", failure))?;
        *removed += 1;
    }
    Ok(())
}

pub(super) fn is_orphan(
    directory: &ArtifactTreeDirectory,
    name: &str,
    base: &DurablePhysicalRootManifest,
    free: &DurableFreeSpaceManifestHeader,
    copy_arenas: &BTreeSet<u64>,
) -> bool {
    let directories = RecordArtifactDirectories::shared();
    if directory == &directories.record_staging {
        return name.ends_with(".pending") || is_staging_candidate(name);
    }
    if directory == &directories.arenas {
        return name
            .strip_prefix("arena-")
            .and_then(|body| body.strip_suffix(".data"))
            .and_then(hex)
            .is_some_and(|id| id >= free.next_arena() && !copy_arenas.contains(&id));
    }
    if (directory == &directories.page_segments || directory == &directories.segment_manifests)
        && let Some((segment, generation)) = segment_coordinates(name)
    {
        return segment >= free.next_segment()
            || base.last_inline_segment().is_some_and(|last| {
                segment == last.segment_id().get() && generation > last.generation().get()
            });
    }
    manifest_generation(name).is_some_and(|generation| generation > base.generation())
}

fn manifest_generation(name: &str) -> Option<u64> {
    let body = name.strip_suffix(".manifest")?;
    let body = ["root-", "release-head-", "segments-", "free-space-"]
        .into_iter()
        .find_map(|prefix| body.strip_prefix(prefix))?;
    if let Some((generation, block)) = body.split_once("-block-") {
        hex(block)?;
        hex(generation)
    } else {
        hex(body)
    }
}

fn segment_coordinates(name: &str) -> Option<(u64, u64)> {
    let body = name.strip_prefix("segment-")?;
    let body = body
        .strip_suffix(".pages")
        .or_else(|| body.strip_suffix(".manifest"))?;
    let (segment, generation) = body.split_once('-')?;
    Some((hex(segment)?, hex(generation)?))
}

fn is_staging_candidate(name: &str) -> bool {
    let Some((_, digits)) = name
        .strip_suffix(".candidate")
        .and_then(|body| body.rsplit_once('-'))
    else {
        return false;
    };
    let Some(publication) = hex(digits) else {
        return false;
    };
    [
        RecordArtifactFile::CatalogCandidate { publication },
        RecordArtifactFile::RootSelectorCandidate {
            role: RootSelectorRole::Current,
            publication,
        },
        RecordArtifactFile::RootSelectorCandidate {
            role: RootSelectorRole::Previous,
            publication,
        },
    ]
    .into_iter()
    .any(|file| file.canonical_file_name().as_str() == name)
}

fn hex(digits: &str) -> Option<u64> {
    if digits.len() != 16
        || !digits
            .bytes()
            .all(|digit| digit.is_ascii_digit() || (b'a'..=b'f').contains(&digit))
    {
        return None;
    }
    let value = u64::from_str_radix(digits, 16).ok()?;
    (value != 0).then_some(value)
}
