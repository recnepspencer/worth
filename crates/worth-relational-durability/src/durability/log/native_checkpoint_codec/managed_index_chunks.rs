//! `CHK32` managed-index artifacts as bounded chunk members.
//!
//! An artifact's MessagePack encoding is cut into consecutive frames of at
//! most `MANAGED_INDEX_CHUNK_PAYLOAD_BYTES` payload bytes. Writing holds one
//! frame at a time: each is sealed, addressed and handed on before the next
//! is allocated. Reading streams the frames in order through the decoder,
//! verifying each against its locator, so it never assembles the encoding.
use super::member_frame::{decode_for_request, frame_prefix, locator_for_request, MemberKind};
use contracts::durability::artifact_payload_emission::request::{named_size, named_to};
use contracts::durability::data::native_checkpoint_capture_denial::array_capture_stop;
use contracts::durability::data::recovery_errors::{DurabilityError, RecoveryFailureClass};
use contracts::durability::data::recovery_stop::RelationalRecoveryStop as Stop;
use contracts::storage::data::storage_unavailable::{
    RelationalStorageSubject, RelationalStorageUnavailable,
    RelationalStorageUnavailableCause as Cause,
};
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest, ExecutionRequestArrayBuilder};
use crate::durability::data::RelationalManagedIndexCheckpointEntry;
use worth_relational_branch::internal_port::validation::candidate_source::image::checkpoint::ManagedIndexCheckpointArtifact;
use worth_relational_contracts::internal_port as contracts;
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableMemberLocator as Locator;

/// The payload bound of one chunk: the most of an artifact's encoding a
/// capture or a reopen holds beside the artifact itself. Each chunk a capture
/// streams is one durable staging step, so the bound trades that per-step
/// cost against the memory a checkpoint must fund at once.
pub(crate) const MANAGED_INDEX_CHUNK_PAYLOAD_BYTES: usize = 1 << 20;

/// The largest chunk frame a capture writes: its header and a full payload.
fn chunk_frame_bound() -> u64 {
    (frame_prefix(MemberKind::ManagedIndexChunk).len() + MANAGED_INDEX_CHUNK_PAYLOAD_BYTES) as u64
}

/// Refuses manifest entries no capture writes: an empty chunk list, a chunk
/// frame without payload or beyond one full chunk, or a second entry for one
/// identity, which a reader could not tell apart.
pub(crate) fn validate_entries(
    entries: &[RelationalManagedIndexCheckpointEntry],
) -> Result<(), &'static str> {
    let header = frame_prefix(MemberKind::ManagedIndexChunk).len() as u64;
    let mut identities = std::collections::BTreeSet::new();
    for entry in entries {
        if entry.chunks.is_empty() {
            return Err("managed-index checkpoint entry lists no chunks");
        }
        if entry
            .chunks
            .iter()
            .any(|chunk| chunk.length <= header || chunk.length > chunk_frame_bound())
        {
            return Err("managed-index checkpoint chunk is outside the chunk frame bound");
        }
        if !identities.insert(entry.key()) {
            return Err("duplicate managed-index checkpoint entry");
        }
    }
    Ok(())
}

/// Encodes `artifact` as chunk frames of at most `chunk_payload` payload
/// bytes, in order, handing each to `emit` as soon as it is sealed.
pub(crate) fn emit_chunks(
    artifact: &ManagedIndexCheckpointArtifact,
    chunk_payload: usize,
    request: &ExecutionRequest<'_, '_>,
    mut emit: impl FnMut(Locator, ExecutionImmutableBytes) -> Result<(), Stop>,
) -> Result<(), Stop> {
    let mut remaining = named_size(artifact, request)?;
    let mut open: Option<OpenChunk<'_, '_>> = None;
    named_to(
        artifact,
        |mut bytes: &[u8]| {
            while !bytes.is_empty() {
                if open.is_none() {
                    // Bytes beyond the counted length, or no room per chunk,
                    // would otherwise open empty chunks forever.
                    if remaining == 0 || chunk_payload == 0 {
                        return Err(length_drift());
                    }
                    open = Some(OpenChunk::allocate(remaining.min(chunk_payload), request)?);
                }
                let chunk = open.as_mut().expect("a chunk was just opened");
                let (taken, rest) = bytes.split_at(chunk.unfilled.min(bytes.len()));
                chunk.append(taken)?;
                remaining = remaining
                    .checked_sub(taken.len())
                    .ok_or_else(length_drift)?;
                bytes = rest;
                if chunk.unfilled == 0 {
                    let bytes = open.take().expect("a filled chunk is open").seal()?;
                    let locator =
                        locator_for_request(request, bytes.bytes()).map_err(Stop::Request)?;
                    emit(locator, bytes)?;
                }
            }
            Ok(())
        },
        |_| corrupt("managed-index artifact serializer refused its producer data"),
    )?;
    if remaining != 0 || open.is_some() {
        return Err(length_drift());
    }
    Ok(())
}

/// One chunk frame being filled: its funded buffer and payload still owed.
struct OpenChunk<'request, 'authority> {
    buffer: ExecutionRequestArrayBuilder<'request, 'authority, u8>,
    unfilled: usize,
}

impl<'request, 'authority> OpenChunk<'request, 'authority> {
    fn allocate(
        payload: usize,
        request: &ExecutionRequest<'request, 'authority>,
    ) -> Result<Self, Stop> {
        let prefix = frame_prefix(MemberKind::ManagedIndexChunk);
        let length = prefix.len().checked_add(payload).ok_or_else(length_drift)?;
        let mut buffer = ExecutionRequestArrayBuilder::allocate(*request, length).map_err(array)?;
        buffer.extend_from_slice(&prefix).map_err(array)?;
        Ok(Self {
            buffer,
            unfilled: payload,
        })
    }
    fn append(&mut self, bytes: &[u8]) -> Result<(), Stop> {
        self.buffer.extend_from_slice(bytes).map_err(array)?;
        self.unfilled -= bytes.len();
        Ok(())
    }
    fn seal(self) -> Result<ExecutionImmutableBytes, Stop> {
        self.buffer.seal_immutable_bytes().map_err(array)
    }
}

/// Decodes the artifact `chunks` encode. `read` returns one chunk member's
/// frame; each is verified against its locator before its payload is used.
/// Extra, missing, empty or foreign chunks refuse as damage.
pub(crate) fn read_artifact(
    chunks: &[Locator],
    read: impl FnMut(Locator) -> Result<Vec<u8>, Stop>,
    subject: RelationalStorageSubject,
    request: &ExecutionRequest<'_, '_>,
) -> Result<ManagedIndexCheckpointArtifact, Stop> {
    if chunks.is_empty() {
        return Err(damaged(subject));
    }
    let mut stream = ChunkStream {
        chunks,
        next: 0,
        frame: Vec::new(),
        offset: 0,
        read,
        subject,
        request,
        failure: None,
    };
    let decoded = rmp_serde::from_read(&mut stream);
    if let Some(failure) = stream.failure.take() {
        return Err(failure);
    }
    let artifact = decoded.map_err(|_| damaged(subject))?;
    if stream.offset != stream.frame.len() || stream.next != chunks.len() {
        return Err(damaged(subject));
    }
    Ok(artifact)
}

/// The concatenated payloads of one artifact's chunks, read one at a time.
struct ChunkStream<'chunks, 'request, 'authority, Read> {
    chunks: &'chunks [Locator],
    next: usize,
    frame: Vec<u8>,
    offset: usize,
    read: Read,
    subject: RelationalStorageSubject,
    request: &'request ExecutionRequest<'request, 'authority>,
    failure: Option<Stop>,
}

impl<Read: FnMut(Locator) -> Result<Vec<u8>, Stop>> ChunkStream<'_, '_, '_, Read> {
    /// Replaces the exhausted frame with the next verified, non-empty one.
    fn advance(&mut self) -> Result<(), Stop> {
        let locator = self.chunks[self.next];
        if locator.length > chunk_frame_bound() {
            return Err(damaged(self.subject));
        }
        let frame = (self.read)(locator)?;
        let payload = decode_for_request(
            self.request,
            &frame,
            locator,
            MemberKind::ManagedIndexChunk,
            self.subject,
        )?
        .len();
        if payload == 0 {
            return Err(damaged(self.subject));
        }
        self.offset = frame.len() - payload;
        self.frame = frame;
        self.next += 1;
        Ok(())
    }
}

impl<Read: FnMut(Locator) -> Result<Vec<u8>, Stop>> std::io::Read
    for ChunkStream<'_, '_, '_, Read>
{
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        if self.offset == self.frame.len() {
            if self.next == self.chunks.len() {
                return Ok(0);
            }
            if let Err(failure) = self.advance() {
                self.failure = Some(failure);
                return Err(std::io::ErrorKind::Other.into());
            }
        }
        let available = &self.frame[self.offset..];
        let copied = available.len().min(output.len());
        output[..copied].copy_from_slice(&available[..copied]);
        self.offset += copied;
        Ok(copied)
    }
}

fn array(cause: worth_execution::ExecutionRequestArrayDenial) -> Stop {
    Stop::from(array_capture_stop(cause))
}
fn length_drift() -> Stop {
    corrupt("counted and emitted managed-index artifact lengths differ")
}
fn corrupt(detail: &str) -> Stop {
    DurabilityError::new(RecoveryFailureClass::CorruptCheckpoint, detail).into()
}
fn damaged(subject: RelationalStorageSubject) -> Stop {
    RelationalStorageUnavailable {
        subject,
        cause: Cause::Damaged,
    }
    .into()
}
