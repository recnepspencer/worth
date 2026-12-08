//! Reconstructs publication retention from exact physical WAL groups and roots.
//! Reachable record payload is not excess retention; its WAL copy is charged.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::physical_runtime::durability::{
    PhysicalPublicationAdmission, PhysicalRetentionProfile, PhysicalWalRuntimeOwner,
    ReopenedWalPublicationGroup, WalPublicationReservation,
};
use crate::physical_runtime::record_serving::{
    admission::ReconstructedPublicationMetadata, planning::publication_metadata_reservation,
};

/// Complete reconstruction, admitted before the serving owners are installed.
pub(in crate::physical_runtime) struct AdmittedPublicationRetention(
    Arc<PhysicalPublicationAdmission>,
);

impl AdmittedPublicationRetention {
    pub(in crate::physical_runtime) fn admit(
        wal: &PhysicalWalRuntimeOwner,
        roots: &[ReconstructedPublicationMetadata],
        profile: PhysicalRetentionProfile,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        recovering: bool,
    ) -> Result<Self, ()> {
        let admission = Arc::new(PhysicalPublicationAdmission::new(profile));
        restore(&admission, wal, roots, allocation.bytes(), recovering)?;
        Ok(Self(admission))
    }

    pub(in super::super) fn into_admission(self) -> Arc<PhysicalPublicationAdmission> {
        self.0
    }
}

fn restore(
    owner: &PhysicalPublicationAdmission,
    wal: &PhysicalWalRuntimeOwner,
    roots: &[ReconstructedPublicationMetadata],
    admitted_bytes: u64,
    recovering: bool,
) -> Result<(), ()> {
    let mut groups = wal.take_reopened_publication_groups();
    let release_metadata = wal.take_reopened_release_metadata();
    let input_bytes = (groups.capacity() as u64)
        .checked_mul(std::mem::size_of::<ReopenedWalPublicationGroup>() as u64)
        .and_then(|bytes| {
            bytes.checked_add(
                (release_metadata.capacity() as u64).checked_mul(std::mem::size_of::<(
                    u64,
                    u64,
                    u64,
                    u64,
                )>() as u64)?,
            )
        })
        .ok_or(())?;
    let input_bytes = groups
        .iter()
        .try_fold(input_bytes, |bytes, group| {
            bytes.checked_add(group.retained_metadata_capacity_bytes())
        })
        .ok_or(())?;
    let peak = PhysicalPublicationAdmission::reopened_metadata_memory_bound(
        // Release-publication roots also enter the attribution set. Counting
        // them as full group slots conservatively covers both owner indexes.
        (groups.len() as u64)
            .checked_add(release_metadata.len() as u64)
            .ok_or(())?,
        u64::from(wal.observation().active_segment_count()),
    )
    .and_then(|bytes| bytes.checked_add(input_bytes))
    .ok_or(())?;
    if peak > admitted_bytes {
        return Err(());
    }
    let mut other_wal: BTreeMap<_, _> = wal.reopened_wal_segments().into_iter().collect();
    let mut published_roots = BTreeSet::new();
    let selected = roots.last().ok_or(())?;
    let mut replay_records = selected.record_count;
    if recovering {
        groups.sort_unstable_by_key(|group| group.lsn_range().start());
    }
    for group in groups {
        let remaining = other_wal.get_mut(&group.segment()).ok_or(())?;
        *remaining = remaining.checked_sub(group.encoded_wal_bytes()).ok_or(())?;
        let (reservation, published) =
            price_group(&group, roots, recovering.then_some(replay_records))?;
        if recovering
            && group.members().first().ok_or(())?.source_root_generation() >= selected.generation
        {
            for member in group.members() {
                replay_records = replay_records
                    .checked_add(member.inserted_records())
                    .ok_or(())?;
            }
        }
        if let Some((generation, _)) = published
            && !published_roots.insert(generation)
        {
            return Err(());
        }
        owner.restore_wal_publication(reservation, published.map(|(_, bytes)| bytes))?;
    }
    for (root, bytes, segment, generation) in release_metadata {
        if bytes == 0 {
            continue;
        }
        if let Some(published) = lookup_root(roots, root)
            && (published.bytes != bytes || !published_roots.insert(root))
        {
            return Err(());
        }
        let remaining = other_wal.get_mut(&(segment, generation)).ok_or(())?;
        *remaining = remaining.checked_add(bytes).ok_or(())?;
    }
    // All remaining frames are maintenance/copy records. Retain their actual
    // physical bytes and release them with the same whole-segment owner.
    for ((segment, generation), bytes) in other_wal {
        owner.restore_sealed_publication(segment, generation, bytes)?;
    }
    Ok(())
}

fn price_group(
    group: &ReopenedWalPublicationGroup,
    roots: &[ReconstructedPublicationMetadata],
    replay_records: Option<u64>,
) -> Result<(WalPublicationReservation, Option<(u64, u64)>), ()> {
    let source_generation = group.members().first().ok_or(())?.source_root_generation();
    // A WAL-first group's source may be a committed root a checkpoint
    // collapsed, which never reached media. The first published root above
    // it materializes it and holds at least its records: a ceiling priced on
    // it covers the group.
    let current = roots.last().ok_or(())?;
    let (source_count, source_capacity) = match lookup_root(roots, source_generation)
        .or_else(|| first_published_above(roots, source_generation))
    {
        Some(source) => (source.record_count, source.node_capacity),
        None => (replay_records.ok_or(())?, current.node_capacity),
    };
    let mut ceiling = 0_u64;
    for member in group.members() {
        if member.source_root_generation() != source_generation {
            return Err(());
        }
        let entries = source_count
            .checked_add(member.inserted_records())
            .ok_or(())?;
        let capacity = member
            .successor_manifest_capacity()
            .unwrap_or(source_capacity);
        if capacity < 2 {
            return Err(());
        }
        ceiling = ceiling
            .checked_add(publication_metadata_reservation(capacity, entries))
            .ok_or(())?;
    }
    let result_generation = source_generation.checked_add(1).ok_or(())?;
    let published = match lookup_root(roots, result_generation) {
        Some(root) => Some((root.generation, root.bytes)),
        // Collapsed into a later published root: materialized, and it wrote
        // no metadata of its own.
        None if result_generation < current.generation => Some((result_generation, 0)),
        None => None,
    };
    let reservation = WalPublicationReservation::new(
        group.segment(),
        group.lsn_range(),
        group.encoded_wal_bytes(),
        ceiling,
    )
    .ok_or(())?;
    Ok((reservation, published))
}

fn lookup_root(
    roots: &[ReconstructedPublicationMetadata],
    generation: u64,
) -> Option<&ReconstructedPublicationMetadata> {
    roots
        .binary_search_by_key(&generation, |root| root.generation)
        .ok()
        .map(|index| &roots[index])
}

fn first_published_above(
    roots: &[ReconstructedPublicationMetadata],
    generation: u64,
) -> Option<&ReconstructedPublicationMetadata> {
    roots.get(roots.partition_point(|root| root.generation <= generation))
}
