use super::{crc32c, crc32c_zero_extension};
use crate::{PhysicalRecordFormatDeclaration, PhysicalRecordFormatDenial};

pub const FRAME_HEADER_BYTES: usize = 48;
const FRAME_MAGIC: [u8; 8] = *b"WRC5FRM\0";
pub const FRAME_SCHEMA: u8 = 2;
pub const SELECTED_ROUTE_SCHEMA: u8 = 3;
pub const MAINTENANCE_ROOT_SCHEMA: u8 = 3;
pub const DIRECTORY_BOUND_ROOT_SCHEMA: u8 = 4;
pub const DIRECTORY_BOUND_MAINTENANCE_ROOT_SCHEMA: u8 = 5;
pub const QUARANTINE_BOUND_ROOT_SCHEMA: u8 = 6;
pub const QUARANTINE_BOUND_MAINTENANCE_ROOT_SCHEMA: u8 = 7;
pub const TIER_ANCHORED_MAINTENANCE_ROOT_SCHEMA: u8 = 9;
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
    SegmentManifest = 5,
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
    let mut bytes = vec![0; FRAME_HEADER_BYTES + payload.len()];
    bytes[..8].copy_from_slice(&FRAME_MAGIC);
    bytes[8] = kind as u8;
    bytes[9] = FRAME_SCHEMA;
    bytes[10..20].copy_from_slice(&format.encode());
    bytes[20..22].copy_from_slice(&(FRAME_HEADER_BYTES as u16).to_le_bytes());
    bytes[24..28].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes[28..36].copy_from_slice(&identity.to_le_bytes());
    bytes[PAGE_LSN_OFFSET..PAGE_LSN_OFFSET + 8]
        .copy_from_slice(&PhysicalPageLsn::GENESIS.get().to_le_bytes());
    bytes[FRAME_HEADER_BYTES..].copy_from_slice(payload);
    let checksum = crc32c::checksum(&[&bytes[..CHECKSUM_OFFSET], &bytes[FRAME_HEADER_BYTES..]]);
    bytes[CHECKSUM_OFFSET..FRAME_HEADER_BYTES].copy_from_slice(&checksum.to_le_bytes());
    bytes
}

pub(crate) fn encode_frame_schema(
    kind: DurableFrameKind,
    format: PhysicalRecordFormatDeclaration,
    identity: u64,
    payload: &[u8],
    schema: u8,
) -> Vec<u8> {
    let mut bytes = encode_frame(kind, format, identity, payload);
    bytes[9] = schema;
    refresh_checksum(&mut bytes);
    bytes
}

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
    write_header(&mut bytes, kind, format, identity, payload_bytes);
    refresh_checksum(&mut bytes);
    bytes
}

pub(crate) fn reseal_frame(
    bytes: &mut [u8],
    kind: DurableFrameKind,
    format: PhysicalRecordFormatDeclaration,
    identity: u64,
) {
    let page_lsn = bytes
        .get(PAGE_LSN_OFFSET..PAGE_LSN_OFFSET + 8)
        .and_then(|encoded| encoded.try_into().ok())
        .map(u64::from_le_bytes)
        .map(PhysicalPageLsn::new)
        .unwrap_or(PhysicalPageLsn::GENESIS);
    let payload_bytes = bytes.len() - FRAME_HEADER_BYTES;
    write_header(bytes, kind, format, identity, payload_bytes);
    write_page_lsn(bytes, page_lsn);
    refresh_checksum(bytes);
}

fn write_header(
    bytes: &mut [u8],
    kind: DurableFrameKind,
    format: PhysicalRecordFormatDeclaration,
    identity: u64,
    payload_bytes: usize,
) {
    bytes[..FRAME_HEADER_BYTES].fill(0);
    bytes[..8].copy_from_slice(&FRAME_MAGIC);
    bytes[8] = kind as u8;
    bytes[9] = FRAME_SCHEMA;
    bytes[10..20].copy_from_slice(&format.encode());
    bytes[20..22].copy_from_slice(&(FRAME_HEADER_BYTES as u16).to_le_bytes());
    bytes[24..28].copy_from_slice(&(payload_bytes as u32).to_le_bytes());
    bytes[28..36].copy_from_slice(&identity.to_le_bytes());
}

pub fn encode_data_frame_page_lsn(
    bytes: &mut [u8],
    expected_kind: DurableFrameKind,
    page_lsn: PhysicalPageLsn,
) -> Result<(), DurableFrameDenial> {
    require_data_kind(expected_kind)?;
    let _ = decode_frame(bytes, expected_kind)?;
    write_page_lsn(bytes, page_lsn);
    refresh_checksum(bytes);
    Ok(())
}

/// Writes a data frame's page LSN and carries its stored checksum by the
/// field's own change, reading no payload byte. It does not verify: the
/// restamped frame verifies exactly when the submitted frame did
/// (`specs/lean/crc32c_field_restamp`), so only the holder of bytes it
/// admitted may treat the result as verified. Untrusted bytes are stamped
/// through `encode_data_frame_page_lsn`, which verifies them.
pub fn restamp_data_frame_page_lsn(
    bytes: &mut [u8],
    expected_kind: DurableFrameKind,
    page_lsn: PhysicalPageLsn,
) -> Result<(), DurableFrameDenial> {
    require_data_kind(expected_kind)?;
    let trailing = checksummed_bytes_after_page_lsn(bytes, expected_kind)?;
    let stored = u32::from_le_bytes(
        bytes[CHECKSUM_OFFSET..FRAME_HEADER_BYTES]
            .try_into()
            .expect("checked frame header"),
    );
    let old = bytes[PAGE_LSN_OFFSET..CHECKSUM_OFFSET]
        .try_into()
        .expect("checked frame header");
    let delta =
        crc32c_zero_extension::field_replacement_delta(old, page_lsn.get().to_le_bytes(), trailing);
    write_page_lsn(bytes, page_lsn);
    bytes[CHECKSUM_OFFSET..FRAME_HEADER_BYTES].copy_from_slice(&(stored ^ delta).to_le_bytes());
    Ok(())
}

/// The envelope facts a restamp needs, in constant time: magic, kind and a
/// length that matches the declared payload, which is every checksummed byte
/// after the page LSN.
fn checksummed_bytes_after_page_lsn(
    bytes: &[u8],
    expected_kind: DurableFrameKind,
) -> Result<u32, DurableFrameDenial> {
    if bytes.len() < FRAME_HEADER_BYTES {
        return Err(DurableFrameDenial::Truncated);
    }
    if bytes[..8] != FRAME_MAGIC {
        return Err(DurableFrameDenial::WrongMagic);
    }
    if bytes[8] != expected_kind as u8 {
        return Err(DurableFrameDenial::IllegalKind(bytes[8]));
    }
    let payload_len = u32::from_le_bytes(bytes[24..28].try_into().expect("fixed field"));
    if bytes.len() - FRAME_HEADER_BYTES != payload_len as usize {
        return Err(DurableFrameDenial::LengthMismatch);
    }
    Ok(payload_len)
}

/// The checksum of every byte of a sealed frame (`durable_artifact_checksum`),
/// derived from its stored frame checksum without reading the payload. It is
/// `durable_artifact_checksum(bytes)` exactly when the stored checksum
/// verifies the frame (`specs/lean/crc32c_field_restamp`), so a reference
/// built from it never vouches for bytes that fail their own frame check.
/// `None` when `bytes` cannot hold a frame header and a `u32` payload.
pub fn sealed_frame_artifact_checksum(bytes: &[u8]) -> Option<u32> {
    let trailing = u32::try_from(bytes.len().checked_sub(FRAME_HEADER_BYTES)?).ok()?;
    let stored = u32::from_le_bytes(bytes[CHECKSUM_OFFSET..FRAME_HEADER_BYTES].try_into().ok()?);
    Some(crc32c_zero_extension::checksum_with_field_inserted(
        &bytes[..CHECKSUM_OFFSET],
        &bytes[CHECKSUM_OFFSET..FRAME_HEADER_BYTES],
        trailing,
        stored,
    ))
}

pub fn decode_data_frame_page_lsn(
    bytes: &[u8],
    expected_kind: DurableFrameKind,
) -> Result<PhysicalPageLsn, DurableFrameDenial> {
    require_data_kind(expected_kind)?;
    decode_frame(bytes, expected_kind).map(|(_, frame)| frame.page_lsn)
}

fn refresh_checksum(bytes: &mut [u8]) {
    let checksum = crc32c::checksum(&[&bytes[..CHECKSUM_OFFSET], &bytes[FRAME_HEADER_BYTES..]]);
    bytes[CHECKSUM_OFFSET..FRAME_HEADER_BYTES].copy_from_slice(&checksum.to_le_bytes());
}

pub(crate) fn decode_frame(
    bytes: &[u8],
    expected_kind: DurableFrameKind,
) -> Result<(PhysicalRecordFormatDeclaration, DecodedFrame<'_>), DurableFrameDenial> {
    if bytes.len() < FRAME_HEADER_BYTES {
        return Err(DurableFrameDenial::Truncated);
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
    if u16::from_le_bytes(bytes[20..22].try_into().expect("fixed field")) as usize
        != FRAME_HEADER_BYTES
    {
        return Err(DurableFrameDenial::LengthMismatch);
    }
    if bytes[22..24] != [0; 2] {
        return Err(DurableFrameDenial::ReservedFieldNonZero);
    }
    let payload_len = u32::from_le_bytes(bytes[24..28].try_into().expect("fixed field")) as usize;
    if bytes.len() != FRAME_HEADER_BYTES + payload_len {
        return Err(DurableFrameDenial::LengthMismatch);
    }
    let stored = u32::from_le_bytes(
        bytes[CHECKSUM_OFFSET..FRAME_HEADER_BYTES]
            .try_into()
            .unwrap(),
    );
    let actual = crc32c::checksum(&[&bytes[..CHECKSUM_OFFSET], &bytes[FRAME_HEADER_BYTES..]]);
    if stored != actual {
        return Err(DurableFrameDenial::IntegrityMismatch);
    }
    let page_lsn = PhysicalPageLsn::new(u64::from_le_bytes(
        bytes[PAGE_LSN_OFFSET..PAGE_LSN_OFFSET + 8]
            .try_into()
            .unwrap(),
    ));
    if !matches!(
        expected_kind,
        DurableFrameKind::InlinePage | DurableFrameKind::Extent
    ) && page_lsn != PhysicalPageLsn::GENESIS
    {
        return Err(DurableFrameDenial::NonDataPageLsnNonZero);
    }
    Ok((
        format,
        DecodedFrame {
            identity: u64::from_le_bytes(bytes[28..36].try_into().unwrap()),
            page_lsn,
            schema: bytes[9],
            payload: &bytes[FRAME_HEADER_BYTES..],
        },
    ))
}

fn write_page_lsn(bytes: &mut [u8], page_lsn: PhysicalPageLsn) {
    bytes[PAGE_LSN_OFFSET..PAGE_LSN_OFFSET + 8].copy_from_slice(&page_lsn.get().to_le_bytes());
}

impl DurableFrameKind {
    /// Whether this codec recognizes an envelope schema for this physical kind.
    /// Recognition does not validate framing, checksums, or payload semantics.
    pub const fn supports_envelope_schema(self, schema: u8) -> bool {
        schema == FRAME_SCHEMA
            || (matches!(self, Self::RootRoutingBlock) && schema == SELECTED_ROUTE_SCHEMA)
            || (matches!(self, Self::RootManifest)
                && matches!(
                    schema,
                    MAINTENANCE_ROOT_SCHEMA
                        | DIRECTORY_BOUND_ROOT_SCHEMA
                        | DIRECTORY_BOUND_MAINTENANCE_ROOT_SCHEMA
                        | QUARANTINE_BOUND_ROOT_SCHEMA
                        | QUARANTINE_BOUND_MAINTENANCE_ROOT_SCHEMA
                        | TIER_ANCHORED_MAINTENANCE_ROOT_SCHEMA
                        | 10
                        | 12
                ))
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
    write_header(&mut frame, kind, format, identity, payload_bytes);
    frame[9] = schema;
    write_payload(&mut frame[FRAME_HEADER_BYTES..]);
    refresh_checksum(&mut frame);
    Some(frame)
}

fn require_data_kind(kind: DurableFrameKind) -> Result<(), DurableFrameDenial> {
    if matches!(
        kind,
        DurableFrameKind::InlinePage | DurableFrameKind::Extent
    ) {
        Ok(())
    } else {
        Err(DurableFrameDenial::IllegalKind(kind as u8))
    }
}
