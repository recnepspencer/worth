//! Counted Full DATA emits current-format members after ordinary funded materialization.
pub mod adjacency;
pub mod arena;
pub mod aspects;
pub mod entity;
pub mod relation;
use super::super::checkpoint_capture::complete::CompleteRegionMemberSink;
use super::super::region_image::{RelationalRegionImage, RelationalRegionImageKind};
use crate::durability::data::recovery_errors::{DurabilityError, RecoveryFailureClass};
use crate::durability::data::{
    native_checkpoint_capture_denial::RelationalNativeCheckpointCaptureDenial as Denial,
    recovery_stop::RelationalRecoveryStop as Stop,
};
use crate::durability::medium::RelationalDurableMemberLocator;
use crate::storage::data::history_member_directory::RelationalHistoryMemberDirectory;
use crate::storage::overlay::{PartitionContentCommitment, PartitionState};
use crate::storage::partition::AdjacencyKindBasis;
use crate::storage::residency::RelationalRegionSchema;
use crate::storage::residency::{
    kind_commitment::FullProjectionEncoding, kind_projection::full::FullKindProjection,
    RegionContentFailure,
};
use crate::symbols::data::SymbolTextLookup;
use serde::Serialize;
use std::sync::Arc;
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest};

pub(in crate::internal_port::storage::residency) struct Captured {
    pub(in crate::internal_port::storage::residency) head: (
        RelationalDurableMemberLocator,
        crate::storage::data::region_head_pages::RegionHeadPageRoster,
    ),
    pub(in crate::internal_port::storage::residency) history: RelationalDurableMemberLocator,
    pub(in crate::internal_port::storage::residency) directory:
        Arc<crate::storage::data::record_directory_pages::PagedRecordDirectory>,
    pub(in crate::internal_port::storage::residency) kind_authority:
        super::super::RelationalRegionKindCommitment,
    pub(in crate::internal_port::storage::residency) history_members:
        Arc<RelationalHistoryMemberDirectory>,
    pub(in crate::internal_port::storage::residency) chunks:
        super::super::chunked::region_placement::RegionChunkPlacement,
}
fn invalid(detail: &'static str) -> Stop {
    DurabilityError::new(RecoveryFailureClass::CorruptCheckpoint, detail).into()
}
fn preparation(cause: RegionContentFailure) -> Stop {
    match cause {
        RegionContentFailure::Execution(cause) => Stop::Request(cause),
        RegionContentFailure::Content(
            crate::storage::overlay::PartitionContentDigestError::Request(cause)
            | crate::storage::overlay::PartitionContentDigestError::Execution(cause),
        ) => Stop::Request(cause),
        RegionContentFailure::Storage(failure) => failure.into(),
        _ => invalid("original Full region projection refused"),
    }
}

pub(in crate::internal_port::storage::residency) fn capture(
    lane: &crate::storage::substrate::maintenance::ReconstructionLane<'_>,
    partition: &PartitionState,
    commitment: &PartitionContentCommitment,
    schema: &dyn RelationalRegionSchema,
    schema_digest: [u8; 32],
    _symbols: &dyn SymbolTextLookup,
    request: &ExecutionRequest<'_, '_>,
    sink: &mut dyn CompleteRegionMemberSink,
) -> Result<Captured, Denial> {
    for index in 0..partition.entity_arena.history_prefixes.len() {
        request
            .consult()
            .map_err(|cause| Stop::Request(cause.into()))?;
        if partition.entity_arena.history_prefixes[index].is_some() {
            return Err(invalid("Complete emission requires prefix-free Full entity rows").into());
        }
    }
    for index in 0..partition.relation_arena.history_prefixes.len() {
        request
            .consult()
            .map_err(|cause| Stop::Request(cause.into()))?;
        if partition.relation_arena.history_prefixes[index].is_some() {
            return Err(
                invalid("Complete emission requires prefix-free Full relation rows").into(),
            );
        }
    }
    let contracts = aspects::Contracts::capture(schema, request)?;
    arena::validate(&partition.entity_arena, schema, &contracts, request)?;
    arena::validate(&partition.relation_arena, schema, &contracts, request)?;
    let head = FullKindProjection::capture(lane, partition, AdjacencyKindBasis::Current, request)
        .map_err(preparation)?;
    let history =
        FullKindProjection::capture(lane, partition, AdjacencyKindBasis::Historical, request)
            .map_err(preparation)?;
    let kind_authority = super::super::RelationalRegionKindCommitment {
        head: super::super::kind_commitment::digest_full(lane, &head, request)
            .map_err(preparation)?,
        history: super::super::kind_commitment::digest_full(lane, &history, request)
            .map_err(preparation)?,
    };
    let head_projection = FullProjectionEncoding::new(&head, *request);
    let history_projection = FullProjectionEncoding::new(&history, *request);
    let history_wire = History {
        kind_projection: &history_projection,
        adjacency_kinds: adjacency::Kinds(&partition.adjacency, AdjacencyKindBasis::Historical),
        reverse_adjacency_kinds: adjacency::Kinds(
            &partition.reverse_adjacency,
            AdjacencyKindBasis::Historical,
        ),
        entities: super::super::history_capture::complete::Rows(&partition.entity_arena),
        relations: super::super::history_capture::complete::Rows(&partition.relation_arena),
    };
    let encoded = RelationalRegionImage::encode_for_request(
        partition.partition_id,
        schema_digest,
        RelationalRegionImageKind::History,
        &history_wire,
        request,
    );
    if let Some(cause) = history_projection.take_stop() {
        return Err(Denial::Request(cause));
    }
    let (history, bytes) = encoded?;
    sink.emit(history, bytes)?;
    let head_wire = Head {
        kind_projection: &head_projection,
        history_kind_projection: &history_projection,
        partition: Partition(partition),
        history_frontiers: commitment.borrowed_history_frontiers(partition),
        adjacency_kinds: adjacency::Kinds(&partition.adjacency, AdjacencyKindBasis::Current),
        reverse_adjacency_kinds: adjacency::Kinds(
            &partition.reverse_adjacency,
            AdjacencyKindBasis::Current,
        ),
    };
    let encoded = RelationalRegionImage::encode_for_request(
        partition.partition_id,
        schema_digest,
        RelationalRegionImageKind::Head,
        &head_wire,
        request,
    );
    if let Some(cause) = head_projection
        .take_stop()
        .or_else(|| history_projection.take_stop())
    {
        return Err(Denial::Request(cause));
    }
    let head = paged(
        lane,
        partition.partition_id,
        schema_digest,
        encoded?,
        commitment,
        request,
        sink,
    )?;
    let directory = lane
        .recover(request, |lane, work| {
            super::super::RegionRecordDirectory::capture(lane, partition, &mut |units, bytes| {
                Ok(work.prepare(units, bytes)?)
            })
        })
        .map_err(|error| error.into_failure(partition.partition_id))?;
    let directory = directory
        .emit_pages(lane, request, sink)
        .map_err(|error| error.into_failure(partition.partition_id))?;
    let chunks = lane
        .recover(request, |_lane, work| {
            super::super::chunked::region_projection::emit_region_chunks(
                partition,
                // The sink admits each payload for its actual lifetime.
                &mut |units, _| work.prepare(units, 0),
                sink,
            )
        })
        .map_err(|error| -> Stop {
            match error {
                super::super::chunked::region_projection::RegionChunkCaptureError::Stop(
                    refusal,
                ) => crate::storage::residency::record_directory::maintenance::DirectoryError::Admission(
                    refusal,
                )
                .into_failure(partition.partition_id)
                .into(),
                super::super::chunked::region_projection::RegionChunkCaptureError::Unavailable(
                    cause,
                ) => crate::storage::data::RelationalStorageUnavailable {
                    subject: crate::storage::data::RelationalStorageSubject::Region(
                        partition.partition_id,
                    ),
                    cause,
                }
                .into(),
            }
        })?;
    Ok(Captured {
        chunks,
        directory,
        head,
        history,
        kind_authority,
        history_members: RelationalHistoryMemberDirectory::empty_for_request(request)?,
    })
}
/// The streamed logical head, re-read and moved into `REG10` pages. Complete
/// emission is a reconstruction lane; the whole partition is already resident.
fn paged(
    lane: &crate::storage::substrate::maintenance::ReconstructionLane<'_>,
    partition_id: crate::identity::data::PartitionId,
    schema_digest: [u8; 32],
    logical: (RelationalDurableMemberLocator, ExecutionImmutableBytes),
    commitment: &PartitionContentCommitment,
    request: &ExecutionRequest<'_, '_>,
    sink: &mut dyn CompleteRegionMemberSink,
) -> Result<
    (
        RelationalDurableMemberLocator,
        crate::storage::data::region_head_pages::RegionHeadPageRoster,
    ),
    Denial,
> {
    let bytes = logical.1.as_ref();
    let payload = bytes
        .get(super::super::region_image::MAGIC.len() + 39..)
        .ok_or_else(|| invalid("streamed head frame is truncated"))?;
    let head: super::super::region_image::RegionHeadImage = rmp_serde::from_slice(payload)
        .map_err(|_| invalid("streamed head frame does not decode"))?;
    drop(logical);
    super::super::head_page_members::emit_paged_head_for_request(
        lane,
        partition_id,
        schema_digest,
        head,
        commitment,
        request,
        sink,
    )
}

#[derive(Serialize)]
struct Head<'a, P: Serialize, H: Serialize, F: Serialize> {
    kind_projection: P,
    history_kind_projection: H,
    partition: Partition<'a>,
    history_frontiers: F,
    adjacency_kinds: adjacency::Kinds<'a>,
    reverse_adjacency_kinds: adjacency::Kinds<'a>,
}
#[derive(Serialize)]
struct History<'a, P: Serialize> {
    kind_projection: P,
    adjacency_kinds: adjacency::Kinds<'a>,
    reverse_adjacency_kinds: adjacency::Kinds<'a>,
    entities: super::super::history_capture::complete::Rows<
        'a,
        crate::storage::substrate::EntityRecordKind,
    >,
    relations: super::super::history_capture::complete::Rows<
        'a,
        crate::storage::substrate::RelationRecordKind,
    >,
}
struct Partition<'a>(&'a PartitionState);
impl Serialize for Partition<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut fields = serializer.serialize_struct("PartitionCheckpointImage", 5)?;
        fields.serialize_field("partition_id", &self.0.partition_id)?;
        fields.serialize_field("entity_arena", &arena::Arena(&self.0.entity_arena))?;
        fields.serialize_field("relation_arena", &arena::Arena(&self.0.relation_arena))?;
        fields.serialize_field("adjacency", &adjacency::Table(&self.0.adjacency))?;
        fields.serialize_field(
            "reverse_adjacency",
            &adjacency::Table(&self.0.reverse_adjacency),
        )?;
        fields.end()
    }
}

pub(in crate::internal_port::storage::residency) fn current_scalar_wire(
    counts: [usize; 2],
) -> Result<u64, super::super::RelationalResidencyDemandFailure> {
    use super::super::region_load::materialization_funding::{sum, times, vector};
    let mut bytes = 0;
    for count in counts {
        bytes = sum(
            bytes,
            vector::<(
                u64,
                u32,
                crate::storage::data::RecordLifecycleState,
                Option<crate::identity::data::KindId>,
                crate::identity::data::VersionId,
                Option<crate::identity::data::VersionId>,
                [u32; 3],
            )>(count)?,
        )?;
        bytes = sum(bytes, times(vector::<(u64, u64)>(count)?, 2)?)?;
    }
    Ok(bytes)
}
