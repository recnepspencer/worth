//! The Store Format v1 durable frame: a 48-byte header and the payload,
//! sealed by one CRC32C pass over `header[..44] ‖ payload`.
//!
//! Every header field, the envelope schema and the page LSN included, is
//! written before that pass, so a frame is sealed exactly once. A frame
//! written under the retired pre-consolidation magic is refused as an
//! unsupported store format and never reinterpreted.
use super::crc32c;
use crate::{PhysicalRecordFormatDeclaration, PhysicalRecordFormatDenial};

pub const FRAME_HEADER_BYTES: usize = 48;
/// The magic every Store Format v1 durable frame opens with.
const FRAME_MAGIC: [u8; 8] = *b"WRST0001";
/// The magic of retired pre-consolidation development frames.
const RETIRED_FRAME_MAGIC: [u8; 8] = *b"WRC5FRM\0";
/// The one store format version this codec reads and writes.
pub const STORE_FORMAT_VERSION: u16 = 1;
/// The envelope schema of every durable frame kind.
pub const FRAME_SCHEMA: u8 = 2;
/// The root routing block envelope whose leaf entries carry route metadata.
pub const SELECTED_ROUTE_SCHEMA: u8 = 3;
const PAGE_LSN_OFFSET: usize = 36;
const CHECKSUM_OFFSET: usize = 44;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PhysicalPageLsn(u64);

impl PhysicalPageLsn {
    pub const GENESIS: Self = Self(0);

    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DurableFrameKind {
    BootstrapCatalog = 1,
    RootManifest = 2,
    InlinePage = 3,
    Extent = 4,
    ExtentManifest = 6,
    FreeSpaceManifest = 7,
    RootRoutingBlock = 8,
    SegmentMembershipBlock = 9,
    FreeSpaceMembershipBlock = 10,
    RootSelector = 11,
    ReleaseCustodyHeadBlock = 12,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurableFrameDenial {
    Truncated,
    WrongMagic,
    /// A retired pre-consolidation frame; `found` is its envelope schema.
    UnsupportedStoreFormatVersion {
        found: u8,
        supported: u16,
    },
    IllegalKind(u8),
    UnsupportedSchema(u8),
    UnsupportedFormat(PhysicalRecordFormatDenial),
    ReservedFieldNonZero,
    NonDataPageLsnNonZero,
    LengthMismatch,
    IntegrityMismatch,
}

pub(crate) struct DecodedFrame<'a> {
    pub(crate) identity: u64,
    pub(crate) page_lsn: PhysicalPageLsn,
    pub(crate) payload: &'a [u8],
    pub(crate) schema: u8,
}

pub(crate) fn encode_frame(
    kind: DurableFrameKind,
    format: PhysicalRecordFormatDeclaration,
    identity: u64,
    payload: &[u8],
) -> Vec<u8> {
    encode_frame_schema(kind, format, identity, payload, FRAME_SCHEMA)
}

/// Writes the complete header, `schema` included, then seals once.
pub(crate) fn encode_frame_schema(
    kind: DurableFrameKind,
    format: PhysicalRecordFormatDeclaration,
    identity: u64,
    payload: &[u8],
    schema: u8,
) -> Vec<u8> {
    let mut bytes = vec![0; FRAME_HEADER_BYTES + payload.len()];
    let header = FrameHeader::new(kind, format, identity, payload.len(), schema);
    header.write(&mut bytes, PhysicalPageLsn::GENESIS);
    bytes[FRAME_HEADER_BYTES..].copy_from_slice(payload);
    seal(&mut bytes);
    bytes
}

/// An unsealed frame of `payload_bytes` zero bytes whose header is final but
/// for its seal; the encoder fills the payload and seals it with
/// `seal_frame`. It does not decode until then.
pub(crate) fn initialize_frame(
    kind: DurableFrameKind,
    format: PhysicalRecordFormatDeclaration,
    identity: u64,
    payload_bytes: usize,
) -> Vec<u8> {
    initialize_frame_reusing(Vec::new(), kind, format, identity, payload_bytes)
}

pub(crate) fn initialize_frame_reusing(
    mut bytes: Vec<u8>,
    kind: DurableFrameKind,
    format: PhysicalRecordFormatDeclaration,
    identity: u64,
    payload_bytes: usize,
) -> Vec<u8> {
    bytes.resize(FRAME_HEADER_BYTES + payload_bytes, 0);
    bytes.fill(0);
    FrameHeader::new(kind, format, identity, payload_bytes, FRAME_SCHEMA)
        .write(&mut bytes, PhysicalPageLsn::GENESIS);
    bytes
}

/// Rewrites the header of a filled frame at `identity`, keeping the page
/// LSN its bytes carry, and seals it in the one checksum pass.
pub(crate) fn seal_frame(
    bytes: &mut [u8],
    kind: DurableFrameKind,
    format: PhysicalRecordFormatDeclaration,
    identity: u64,
) {
    write_unsealed_header(bytes, kind, format, identity);
    seal(bytes);
}

/// Rewrites the header of a filled frame at `identity`, keeping the page
/// LSN its bytes carry, and leaves it unsealed.
pub(crate) fn write_unsealed_header(
    bytes: &mut [u8],
    kind: DurableFrameKind,
    format: PhysicalRecordFormatDeclaration,
    identity: u64,
) {
    let page_lsn = stored_page_lsn(bytes);
    let payload_bytes = bytes.len() - FRAME_HEADER_BYTES;
    FrameHeader::new(kind, format, identity, payload_bytes, FRAME_SCHEMA).write(bytes, page_lsn);
}

/// Writes `page_lsn` into an unsealed data frame and seals it: the frame's
/// one checksum pass, after its last header field is final.
pub(crate) fn seal_data_frame_at(bytes: &mut [u8], page_lsn: PhysicalPageLsn) {
    write_page_lsn(bytes, page_lsn);
    seal(bytes);
}

/// Returns a sealed data frame to its unsealed form at `page_lsn`.
pub(crate) fn unseal_data_frame_at(bytes: &mut [u8], page_lsn: PhysicalPageLsn) {
    write_page_lsn(bytes, page_lsn);
    bytes[CHECKSUM_OFFSET..FRAME_HEADER_BYTES].fill(0);
}

/// Verifies an untrusted data frame, then seals it at `page_lsn`: one pass
/// to verify the bytes it was handed, one to seal the bytes it returns.
pub fn encode_data_frame_page_lsn(
    bytes: &mut [u8],
    expected_kind: DurableFrameKind,
    page_lsn: PhysicalPageLsn,
) -> Result<(), DurableFrameDenial> {
    require_data_kind(expected_kind)?;
    let _ = decode_frame(bytes, expected_kind)?;
    seal_data_frame_at(bytes, page_lsn);
    Ok(())
}

/// The seal a sealed frame stores, read from its header without a pass.
/// It names the frame for references to it; it vouches for the bytes only
/// once a decode of those bytes has verified it.
pub fn durable_frame_seal(bytes: &[u8]) -> Option<u32> {
    bytes
        .get(CHECKSUM_OFFSET..FRAME_HEADER_BYTES)
        .and_then(|seal| seal.try_into().ok())
        .map(u32::from_le_bytes)
}

pub fn decode_data_frame_page_lsn(
    bytes: &[u8],
    expected_kind: DurableFrameKind,
) -> Result<PhysicalPageLsn, DurableFrameDenial> {
    require_data_kind(expected_kind)?;
    decode_frame(bytes, expected_kind).map(|(_, frame)| frame.page_lsn)
}

pub(crate) fn decode_frame(
    bytes: &[u8],
    expected_kind: DurableFrameKind,
) -> Result<(PhysicalRecordFormatDeclaration, DecodedFrame<'_>), DurableFrameDenial> {
    if bytes.len() < FRAME_HEADER_BYTES {
        return Err(DurableFrameDenial::Truncated);
    }
    if bytes[..8] == RETIRED_FRAME_MAGIC {
        return Err(DurableFrameDenial::UnsupportedStoreFormatVersion {
            found: bytes[9],
            supported: STORE_FORMAT_VERSION,
        });
    }
    if bytes[..8] != FRAME_MAGIC {
        return Err(DurableFrameDenial::WrongMagic);
    }
    if bytes[8] != expected_kind as u8 {
        return Err(DurableFrameDenial::IllegalKind(bytes[8]));
    }
    if !expected_kind.supports_envelope_schema(bytes[9]) {
        return Err(DurableFrameDenial::UnsupportedSchema(bytes[9]));
    }
    let format = PhysicalRecordFormatDeclaration::decode(
        bytes[10..20].try_into().expect("checked frame header"),
    )
    .map_err(DurableFrameDenial::UnsupportedFormat)?;
    if usize::from(read_u16(bytes, 20)) != FRAME_HEADER_BYTES {
        return Err(DurableFrameDenial::LengthMismatch);
    }
    if bytes[22..24] != [0; 2] {
        return Err(DurableFrameDenial::ReservedFieldNonZero);
    }
    let payload_len = u32::from_le_bytes(bytes[24..28].try_into().expect("fixed field")) as usize;
    if bytes.len() != FRAME_HEADER_BYTES + payload_len {
        return Err(DurableFrameDenial::LengthMismatch);
    }
    let actual = crc32c::checksum(&[&bytes[..CHECKSUM_OFFSET], &bytes[FRAME_HEADER_BYTES..]]);
    if durable_frame_seal(bytes) != Some(actual) {
        return Err(DurableFrameDenial::IntegrityMismatch);
    }
    let page_lsn = stored_page_lsn(bytes);
    if !is_data_kind(expected_kind) && page_lsn != PhysicalPageLsn::GENESIS {
        return Err(DurableFrameDenial::NonDataPageLsnNonZero);
    }
    Ok((
        format,
        DecodedFrame {
            identity: u64::from_le_bytes(bytes[28..36].try_into().expect("fixed field")),
            page_lsn,
            schema: bytes[9],
            payload: &bytes[FRAME_HEADER_BYTES..],
        },
    ))
}

impl DurableFrameKind {
    /// Whether this codec recognizes an envelope schema for this physical kind.
    /// Recognition does not validate framing, checksums, or payload semantics.
    pub const fn supports_envelope_schema(self, schema: u8) -> bool {
        schema == FRAME_SCHEMA
            || (matches!(self, Self::RootRoutingBlock) && schema == SELECTED_ROUTE_SCHEMA)
    }
}

/// Frame into a caller-reserved backing without allocating a payload copy.
pub(crate) fn encode_frame_in_reserved(
    kind: DurableFrameKind,
    format: PhysicalRecordFormatDeclaration,
    identity: u64,
    payload_bytes: usize,
    schema: u8,
    mut frame: Vec<u8>,
    write_payload: impl FnOnce(&mut [u8]),
) -> Option<Vec<u8>> {
    let total = FRAME_HEADER_BYTES.checked_add(payload_bytes)?;
    if frame.capacity() < total || u32::try_from(payload_bytes).is_err() {
        return None;
    }
    frame.resize(total, 0);
    frame.fill(0);
    FrameHeader::new(kind, format, identity, payload_bytes, schema)
        .write(&mut frame, PhysicalPageLsn::GENESIS);
    write_payload(&mut frame[FRAME_HEADER_BYTES..]);
    seal(&mut frame);
    Some(frame)
}

/// Every header field but the page LSN and the seal.
struct FrameHeader {
    kind: DurableFrameKind,
    format: PhysicalRecordFormatDeclaration,
    identity: u64,
    payload_bytes: usize,
    schema: u8,
}

impl FrameHeader {
    const fn new(
        kind: DurableFrameKind,
        format: PhysicalRecordFormatDeclaration,
        identity: u64,
        payload_bytes: usize,
        schema: u8,
    ) -> Self {
        Self {
            kind,
            format,
            identity,
            payload_bytes,
            schema,
        }
    }

    /// Writes the whole header with a zero seal field.
    fn write(&self, bytes: &mut [u8], page_lsn: PhysicalPageLsn) {
        bytes[..FRAME_HEADER_BYTES].fill(0);
        bytes[..8].copy_from_slice(&FRAME_MAGIC);
        bytes[8] = self.kind as u8;
        bytes[9] = self.schema;
        bytes[10..20].copy_from_slice(&self.format.encode());
        bytes[20..22].copy_from_slice(&(FRAME_HEADER_BYTES as u16).to_le_bytes());
        bytes[24..28].copy_from_slice(&(self.payload_bytes as u32).to_le_bytes());
        bytes[28..36].copy_from_slice(&self.identity.to_le_bytes());
        write_page_lsn(bytes, page_lsn);
    }
}

/// The frame's one checksum pass, over every final header field and the payload.
fn seal(bytes: &mut [u8]) {
    let checksum = crc32c::checksum(&[&bytes[..CHECKSUM_OFFSET], &bytes[FRAME_HEADER_BYTES..]]);
    bytes[CHECKSUM_OFFSET..FRAME_HEADER_BYTES].copy_from_slice(&checksum.to_le_bytes());
}

pub(crate) fn stored_page_lsn(bytes: &[u8]) -> PhysicalPageLsn {
    bytes
        .get(PAGE_LSN_OFFSET..CHECKSUM_OFFSET)
        .and_then(|encoded| encoded.try_into().ok())
        .map(u64::from_le_bytes)
        .map_or(PhysicalPageLsn::GENESIS, PhysicalPageLsn::new)
}

fn write_page_lsn(bytes: &mut [u8], page_lsn: PhysicalPageLsn) {
    bytes[PAGE_LSN_OFFSET..CHECKSUM_OFFSET].copy_from_slice(&page_lsn.get().to_le_bytes());
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().expect("fixed field"))
}

const fn is_data_kind(kind: DurableFrameKind) -> bool {
    matches!(
        kind,
        DurableFrameKind::InlinePage | DurableFrameKind::Extent
    )
}

fn require_data_kind(kind: DurableFrameKind) -> Result<(), DurableFrameDenial> {
    if is_data_kind(kind) {
        Ok(())
    } else {
        Err(DurableFrameDenial::IllegalKind(kind as u8))
    }
}

#[cfg(test)]
#[path = "durable_frame_tests.rs"]
mod tests;
