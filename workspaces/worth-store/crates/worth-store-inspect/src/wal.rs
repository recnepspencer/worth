use std::path::Path;

use serde::Serialize;
use worth_store_physical_format::{
    wal::WalSegmentArtifactIdentity,
    wal_frame::{decode_wal_frame_v1_header, WalFrameV1SealCalculator, WAL_FRAME_V1_HEADER_BYTES},
};

use crate::{media::Media, InspectionDenial as Denial, InspectionDenialKind as Kind};

#[derive(Debug, Default, Serialize)]
pub struct WalInventory {
    pub segments: u64,
    pub frames: u64,
    pub first_lsn: Option<u64>,
    pub end_lsn: Option<u64>,
    pub sealed_bytes: u64,
    pub observed_bytes: u64,
    pub incomplete_tail_bytes: u64,
}

#[derive(Default)]
struct Segment {
    frames: u64,
    first_lsn: Option<u64>,
    end_lsn: Option<u64>,
    incomplete_bytes: u64,
    bytes: u64,
}

const SUBJECT: &str = "wal_segment";
const WAL_DIRECTORY: &str = "wal";
const LEGACY_WAL_DIRECTORY: &str = "families/wal";

pub(crate) fn scan(media: &Media, buffer_bytes: usize) -> Result<WalInventory, Denial> {
    let mut inventory = WalInventory::default();
    let chunk_bytes = buffer_bytes.min(64 * 1024);
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(chunk_bytes)
        .map_err(|_| Denial::memory(SUBJECT))?;
    buffer.resize(chunk_bytes, 0);
    for directory in [WAL_DIRECTORY, LEGACY_WAL_DIRECTORY] {
        let Some(segments) = list_segments(media, directory, buffer_bytes)? else {
            continue;
        };
        if !segments.is_empty() && inventory.segments != 0 {
            return Err(Denial::damaged("multiple_wal_locations"));
        }
        let mut segments = segments.into_iter().peekable();
        while let Some(identity) = segments.next() {
            let path = Path::new(directory).join(identity.file_name());
            let segment = scan_segment(media, &path, identity, &mut buffer)?;
            if segment.incomplete_bytes != 0 && segments.peek().is_some() {
                return Err(Denial::damaged("nonterminal_wal_tail"));
            }
            if let (Some(end), Some(start)) = (inventory.end_lsn, segment.first_lsn) {
                if start != end {
                    return Err(Denial::damaged("wal_segment_continuity"));
                }
            }
            inventory.segments += 1;
            inventory.frames += segment.frames;
            inventory.first_lsn = inventory.first_lsn.or(segment.first_lsn);
            inventory.end_lsn = segment.end_lsn.or(inventory.end_lsn);
            inventory.incomplete_tail_bytes += segment.incomplete_bytes;
            inventory.observed_bytes += segment.bytes;
            inventory.sealed_bytes += segment.bytes - segment.incomplete_bytes;
        }
    }
    Ok(inventory)
}

fn list_segments(
    media: &Media,
    directory: &str,
    budget: usize,
) -> Result<Option<Vec<WalSegmentArtifactIdentity>>, Denial> {
    let dir = match media.directory(Path::new(directory), SUBJECT) {
        Ok(dir) => dir,
        Err(error) if error.kind() == Kind::MissingArtifact => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut segments = Vec::new();
    for entry in dir.entries().map_err(|error| Denial::io(SUBJECT, error))? {
        let entry = entry.map_err(|error| Denial::io(SUBJECT, error))?;
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|name| name.ends_with(".wal")) else {
            continue;
        };
        let identity = WalSegmentArtifactIdentity::parse(name)
            .ok_or_else(|| Denial::damaged("wal_segment_name"))?;
        if segments.len() >= budget / std::mem::size_of::<WalSegmentArtifactIdentity>() / 2 {
            return Err(Denial::memory("wal_inventory"));
        }
        if segments.len() == segments.capacity() {
            segments
                .try_reserve_exact(
                    (budget / std::mem::size_of::<WalSegmentArtifactIdentity>() / 2
                        - segments.len())
                    .min(1024),
                )
                .map_err(|_| Denial::memory("wal_inventory"))?;
        }
        segments.push(identity);
    }
    segments.sort_unstable();
    if segments
        .windows(2)
        .any(|pair| pair[0].segment() == pair[1].segment())
    {
        return Err(Denial::damaged("wal_segment_generation"));
    }
    Ok(Some(segments))
}

fn scan_segment(
    media: &Media,
    path: &Path,
    identity: WalSegmentArtifactIdentity,
    buffer: &mut [u8],
) -> Result<Segment, Denial> {
    let mut file = media.artifact(path, SUBJECT)?;
    let mut result = Segment::default();
    let mut remaining = file.len();
    if remaining == 0 {
        return Err(Denial::damaged(SUBJECT));
    }
    result.bytes = remaining;
    while remaining > 0 {
        let mut bytes = [0; WAL_FRAME_V1_HEADER_BYTES];
        let read = remaining.min(bytes.len() as u64) as usize;
        file.read_exact(&mut bytes[..read])?;
        if read < bytes.len() {
            worth_store_physical_format::wal_frame::validate_wal_v1_magic_prefix(&bytes[..read])
                .map_err(Denial::wal)?;
            break;
        }
        let header = decode_wal_frame_v1_header(&bytes).map_err(Denial::wal)?;
        if header.identity() != identity.format_identity()
            || result.end_lsn.is_some_and(|end| end != header.lsn_start())
        {
            return Err(Denial::damaged("wal_frame_binding"));
        }
        let Some(frame_bytes) = (read as u64).checked_add(header.payload_bytes()) else {
            return Err(Denial::damaged(SUBJECT));
        };
        if frame_bytes > remaining {
            break;
        }
        let mut seal = WalFrameV1SealCalculator::new(&bytes);
        let mut payload_remaining = header.payload_bytes();
        while payload_remaining != 0 {
            let take = payload_remaining.min(buffer.len() as u64) as usize;
            file.read_exact(&mut buffer[..take])?;
            seal.update_payload(&buffer[..take]).map_err(Denial::wal)?;
            payload_remaining -= take as u64;
        }
        seal.finish(header).map_err(Denial::wal)?;
        result.frames += 1;
        result.first_lsn.get_or_insert(header.lsn_start());
        result.end_lsn = Some(header.lsn_end());
        remaining -= frame_bytes;
    }
    file.finish()?;
    result.incomplete_bytes = remaining;
    Ok(result)
}
