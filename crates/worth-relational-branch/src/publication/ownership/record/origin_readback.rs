//! Resolve a current publication's private entries from the same immutable region.
use super::origin_commitment::OriginCommitment;
use super::origin_entries::{EntryKey, OriginEntries, OriginEntry};
use super::{fields_at, Publication, PublicationReference};
use crate::history::data::current_route_presence::RoutePresence;
use crate::identity::data::{EntityId, RelationId};
use crate::publication::ownership::{
    read_request::{checkpoint, corrupt},
    record_payload,
};
use crate::schema::current_publication_ownership::{LINK, ORIGIN_ENTRY};
use crate::schema::data::CurrentPublicationStorage;
use crate::storage::partition::AdjacencyDirection;
use crate::storage::residency::RelationalRegionHeadView;
use crate::transactions::data::{
    outcomes::transaction_commit_error::TransactionCommitError, primitives::RecordRef,
};
use std::sync::{Arc, LazyLock};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest, MapKernelContext};
use worth_foundational::facade::AspectKey;
use worth_relational_contracts::internal_port::execution::phase_observation::HashPurpose;

#[derive(Debug)]
pub struct EntryLocations(Vec<(EntryKey, EntityId, RelationId)>);

impl EntryLocations {
    pub fn get(&self, key: EntryKey) -> Option<(EntityId, RelationId)> {
        let index = self.0.binary_search_by_key(&key, |(key, ..)| *key).ok()?;
        let (_, node, link) = self.0[index];
        Some((node, link))
    }

    pub fn values(&self) -> impl Iterator<Item = (EntityId, RelationId)> + '_ {
        self.0.iter().map(|&(_, node, link)| (node, link))
    }
}

#[allow(clippy::too_many_arguments)]
pub fn load(
    execution: &ExecutionRequest<'_, '_>,
    context: &mut MapKernelContext<'_, '_>,
    funding: &mut ExecutionMemoryReservation,
    head: RelationalRegionHeadView<'_>,
    id: EntityId,
    storage: &CurrentPublicationStorage,
    reference: PublicationReference<'_>,
    digest: [u8; 32],
    expected: Option<&RoutePresence>,
) -> Result<(Publication, EntryLocations), TransactionCommitError> {
    let scope = reference.origin.meaning.source_scope;
    let commit = reference.origin.commit.commit_id;
    let bad = || corrupt(commit, RecordRef::Entity(scope));
    let retained = expected
        .filter(|expected| expected.row_digest == digest)
        .and_then(|expected| expected.retained.as_ref());
    let table = head.adjacency(AdjacencyDirection::Incoming);
    checkpoint(context, table.navigation_work_bound() as u64 + 1)?;
    let mut entries = OriginEntries::default();
    let mut membership = OriginCommitment::default();
    let mut locations = Vec::new();
    if let Some(adjacency) = table.get(id.slot_index()) {
        checkpoint(context, adjacency.navigation_work_bound() as u64 + 1)?;
        let links = adjacency.kind_ids(storage.origin_entry_link);
        let count = links.len();
        record_payload::grow(
            funding,
            count as u64 * size_of::<(EntryKey, EntityId, RelationId)>() as u64,
        )?;
        locations.reserve_exact(count);
        for &link in links.iter() {
            let (source, bytes) =
                read_entry(head, storage, id, link, reference.custody).ok_or_else(bad)?;
            let key = EntryKey::parse(bytes).ok_or_else(bad)?;
            checkpoint(
                context,
                bytes.len() as u64 + retained.map_or(0, |(_, proof)| proof.navigation_work()),
            )?;
            locations.push((key, source, link));
            if let Some((_, proof)) = retained {
                if proof.bytes(key) != Some(bytes) {
                    return Err(bad());
                }
                continue;
            }
            let entry: OriginEntry = record_payload::decode(
                &bytes[EntryKey::PREFIX..],
                commit,
                &RecordRef::Entity(source),
                funding,
                context,
            )?;
            if entry.borrowed().key() != key {
                return Err(bad());
            }
            membership.replace(
                execution,
                context,
                key,
                Some(entry.borrowed()),
                HashPurpose::ReopenedOrigin,
            )?;
            if membership.bytes(key) != Some(bytes) {
                return Err(bad());
            }
            record_payload::grow(
                funding,
                (4 * size_of::<OriginEntry>() + 4 * size_of::<EntityId>()) as u64,
            )?;
            entries.push(entry);
        }
    }
    checkpoint(
        context,
        (u64::from((locations.len() + 1).ilog2()) + 1) * locations.len() as u64,
    )?;
    locations.sort_unstable_by_key(|(key, ..)| *key);
    if locations.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(bad());
    }
    let (origin, membership) = if let Some((origin, proof)) = retained {
        if locations.len() != proof.count() || proof.roots() != reference.membership {
            return Err(bad());
        }
        (origin.clone(), proof.clone())
    } else {
        if membership.roots() != reference.membership {
            return Err(bad());
        }
        entries.sort_by_identity();
        (Arc::new(reference.origin.resolve(entries)), membership)
    };
    Ok((
        Publication {
            origin,
            ordinal: reference.ordinal,
            custody: reference.custody,
            membership,
        },
        EntryLocations(locations),
    ))
}

fn read_entry<'a>(
    head: RelationalRegionHeadView<'a>,
    storage: &CurrentPublicationStorage,
    publication: EntityId,
    link: RelationId,
    custody: crate::history::data::CommitId,
) -> Option<(EntityId, &'a [u8])> {
    static LINK_ASPECT: LazyLock<AspectKey> =
        LazyLock::new(|| AspectKey::new(LINK).expect("fixed ownership link"));
    static ENTRY_ASPECT: LazyLock<AspectKey> =
        LazyLock::new(|| AspectKey::new(ORIGIN_ENTRY).expect("fixed origin entry"));
    if link.partition_id != head.partition_id() {
        return None;
    }
    let relation_arena = head.relation_arena();
    if !relation_arena.get(&link)?.is_live() {
        return None;
    }
    let relation = relation_arena.current_metadata_at(link.slot_index())?;
    let source = relation.endpoints.source;
    if relation.kind_id != storage.origin_entry_link
        || relation.endpoints.target != publication
        || source.partition_id != head.partition_id()
        || fields_at(relation.authoritative_aspect_state()?, &LINK_ASPECT)? != (custody, &[])
    {
        return None;
    }
    let arena = head.entity_arena();
    let entry = arena.get(&source)?;
    if !entry.is_live() || entry.kind_id() != Some(storage.origin_entry_kind) {
        return None;
    }
    let (recorded, bytes) = fields_at(
        arena
            .current_metadata_at(source.slot_index())?
            .authoritative_aspect_state()?,
        &ENTRY_ASPECT,
    )?;
    (recorded == custody).then_some((source, bytes))
}
