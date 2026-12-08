pub use std::path::Path;

pub const MAGIC: &[u8; 8] = b"WRSTWAL1";
pub const VERSION: u16 = 1;
pub const HEADER_BYTES: usize = 88;
/// The CRC32C seal covers the header bytes before it, then the payload.
pub const SEAL_OFFSET: usize = 84;

/// Bit-at-a-time CRC32C (Castagnoli, reflected), independent of the writer.
pub fn independent_crc32c(parts: &[&[u8]]) -> u32 {
    let mut crc = u32::MAX;
    for byte in parts.iter().flat_map(|part| part.iter()) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82f6_3b78 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

/// Recomputes and writes the seal of the frame at `offset` in `bytes`.
pub fn reseal_frame(bytes: &mut [u8], offset: usize, payload_end: usize) {
    let seal = independent_crc32c(&[
        &bytes[offset..offset + SEAL_OFFSET],
        &bytes[offset + HEADER_BYTES..payload_end],
    ]);
    bytes[offset + SEAL_OFFSET..offset + HEADER_BYTES].copy_from_slice(&seal.to_le_bytes());
}

/// Whether the frame at `offset` carries the seal of its header and payload.
pub fn frame_seal_holds(bytes: &[u8], offset: usize, payload_end: usize) -> bool {
    let seal = independent_crc32c(&[
        &bytes[offset..offset + SEAL_OFFSET],
        &bytes[offset + HEADER_BYTES..payload_end],
    ]);
    bytes[offset + SEAL_OFFSET..offset + HEADER_BYTES] == seal.to_le_bytes()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndependentWalInventory {
    pub segments: Vec<(u64, u64)>,
    pub segment_facts: Vec<IndependentWalSegment>,
    pub frame_count: u64,
    pub byte_count: u64,
    pub peak_segment_bytes: u64,
    pub lsn_range: Option<(u64, u64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndependentWalSegment {
    pub identity: (u64, u64),
    pub lsn_range: (u64, u64),
    pub byte_count: u64,
}

impl IndependentWalInventory {
    pub fn segment_facts(&self) -> &[IndependentWalSegment] {
        &self.segment_facts
    }

    pub const fn lsn_range(&self) -> Option<(u64, u64)> {
        self.lsn_range
    }
}

impl IndependentWalSegment {
    pub const fn identity(self) -> (u64, u64) {
        self.identity
    }

    pub const fn lsn_range(self) -> (u64, u64) {
        self.lsn_range
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndependentWalInventoryDenial {
    Io,
    NonCanonicalArtifact,
    NonContiguousSegment,
    GenerationMismatch,
    EmptySegment,
    InvalidFrame,
    SegmentIdentityMismatch,
    NonContiguousLsn,
    DigestMismatch,
    CounterOverflow,
}

pub fn inspect_wal_inventory(
    store_root: &Path,
) -> Result<IndependentWalInventory, IndependentWalInventoryDenial> {
    let directory = store_root.join("families").join("wal");
    let mut artifacts = std::fs::read_dir(directory)
        .map_err(|_| crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::Io)?
        .map(|entry| {
            let entry = entry.map_err(|_| crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::Io)?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::NonCanonicalArtifact)?;
            let identity = parse_artifact_name(&name)
                .ok_or(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::NonCanonicalArtifact)?;
            Ok((identity, entry.path()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    artifacts.sort_unstable_by_key(|((segment, generation), _)| (*segment, *generation));

    let mut identities = Vec::with_capacity(artifacts.len());
    let mut segment_facts = Vec::with_capacity(artifacts.len());
    let mut frame_count = 0u64;
    let mut byte_count = 0u64;
    let mut peak_segment_bytes = 0u64;
    let mut first_lsn = None;
    let mut last_lsn_end = None;
    let mut prior_segment = None;
    let mut inventory_generation = None;
    for ((segment, generation), path) in artifacts {
        if prior_segment.is_some_and(|prior| prior + 1 != segment) {
            return Err(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::NonContiguousSegment);
        }
        if inventory_generation.is_some_and(|prior| prior != generation) {
            return Err(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::GenerationMismatch);
        }
        let bytes = std::fs::read(path).map_err(|_| crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::Io)?;
        if bytes.is_empty() {
            return Err(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::EmptySegment);
        }
        let observed = inspect_segment(&bytes, segment, generation, last_lsn_end)?;
        first_lsn.get_or_insert(observed.first_lsn);
        last_lsn_end = Some(observed.last_lsn_end);
        frame_count = frame_count
            .checked_add(observed.frame_count)
            .ok_or(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::CounterOverflow)?;
        byte_count = byte_count
            .checked_add(bytes.len() as u64)
            .ok_or(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::CounterOverflow)?;
        peak_segment_bytes = peak_segment_bytes.max(bytes.len() as u64);
        prior_segment = Some(segment);
        inventory_generation = Some(generation);
        identities.push((segment, generation));
        segment_facts.push(IndependentWalSegment {
            identity: (segment, generation),
            lsn_range: (observed.first_lsn, observed.last_lsn_end),
            byte_count: bytes.len() as u64,
        });
    }

    Ok(IndependentWalInventory {
        segments: identities,
        segment_facts,
        frame_count,
        byte_count,
        peak_segment_bytes,
        lsn_range: first_lsn.zip(last_lsn_end),
    })
}

pub struct IndependentSegmentObservation {
    pub first_lsn: u64,
    pub last_lsn_end: u64,
    pub frame_count: u64,
}

pub fn inspect_segment(
    bytes: &[u8],
    expected_segment: u64,
    expected_generation: u64,
    prior_lsn_end: Option<u64>,
) -> Result<IndependentSegmentObservation, IndependentWalInventoryDenial> {
    let mut offset = 0usize;
    let mut first_lsn = None;
    let mut last_lsn_end = prior_lsn_end;
    let mut frame_count = 0u64;
    while offset < bytes.len() {
        let header_end = offset
            .checked_add(HEADER_BYTES)
            .ok_or(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::InvalidFrame)?;
        let header = bytes
            .get(offset..header_end)
            .ok_or(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::InvalidFrame)?;
        let frame = decode_header(header)?;
        if frame.segment != expected_segment || frame.generation != expected_generation {
            return Err(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::SegmentIdentityMismatch);
        }
        if last_lsn_end.is_some_and(|prior| prior != frame.lsn_start) {
            return Err(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::NonContiguousLsn);
        }
        let payload_bytes = usize::try_from(frame.payload_bytes)
            .map_err(|_| crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::InvalidFrame)?;
        let payload_end = header_end
            .checked_add(payload_bytes)
            .ok_or(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::InvalidFrame)?;
        if bytes.get(header_end..payload_end).is_none() {
            return Err(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::InvalidFrame);
        }
        if !frame_seal_holds(bytes, offset, payload_end) {
            return Err(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::DigestMismatch);
        }
        first_lsn.get_or_insert(frame.lsn_start);
        last_lsn_end = Some(frame.lsn_end);
        frame_count = frame_count
            .checked_add(1)
            .ok_or(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::CounterOverflow)?;
        offset = payload_end;
    }
    Ok(IndependentSegmentObservation {
        first_lsn: first_lsn.ok_or(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::InvalidFrame)?,
        last_lsn_end: last_lsn_end.ok_or(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::InvalidFrame)?,
        frame_count,
    })
}

pub struct IndependentFrameHeader {
    pub segment: u64,
    pub generation: u64,
    pub lsn_start: u64,
    pub lsn_end: u64,
    pub payload_bytes: u64,
}

pub fn decode_header(
    header: &[u8],
) -> Result<IndependentFrameHeader, IndependentWalInventoryDenial> {
    if header.get(..8) != Some(MAGIC.as_slice())
        || read_u16(header, 8)? != VERSION
        || usize::from(read_u16(header, 10)?) != HEADER_BYTES
    {
        return Err(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::InvalidFrame);
    }
    let frame = IndependentFrameHeader {
        segment: read_u64(header, 12)?,
        generation: read_u64(header, 20)?,
        lsn_start: read_u64(header, 28)?,
        lsn_end: read_u64(header, 36)?,
        payload_bytes: read_u64(header, 44)?,
    };
    if frame.segment == 0
        || frame.generation == 0
        || frame.lsn_start >= frame.lsn_end
        || frame.payload_bytes == 0
    {
        return Err(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::InvalidFrame);
    }
    Ok(frame)
}

pub fn parse_artifact_name(name: &str) -> Option<(u64, u64)> {
    let body = name.strip_prefix("segment-")?.strip_suffix(".wal")?;
    let (segment, generation) = body.split_once("-generation-")?;
    let segment = segment.parse::<u64>().ok().filter(|value| *value > 0)?;
    let generation = generation.parse::<u64>().ok().filter(|value| *value > 0)?;
    (format!("segment-{segment}-generation-{generation}.wal") == name)
        .then_some((segment, generation))
}

pub fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, IndependentWalInventoryDenial> {
    let raw = bytes
        .get(offset..offset + 2)
        .ok_or(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::InvalidFrame)?;
    Ok(u16::from_le_bytes(raw.try_into().expect("fixed u16")))
}

pub fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, IndependentWalInventoryDenial> {
    let raw = bytes
        .get(offset..offset + 8)
        .ok_or(crate::physical_record_journeys::durability_admission::independent_wal_oracle::segment_inventory::IndependentWalInventoryDenial::InvalidFrame)?;
    Ok(u64::from_le_bytes(raw.try_into().expect("fixed u64")))
}
