//! Version and checksum admission, independently owned by Bridge.
use super::{
    fields::{Reader, Writer},
    BridgeAuthoredSectionDenial as D, BRIDGE_AUTHORED_SECTION_VERSION,
};
use crate::canonical_digest::{canonical_digest_parts, try_write_canonical_digest};
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest, ExecutionRequestArrayBuilder};
use worth_foundational::facade::{BoundaryProtocolCompatibilityWindow, BoundaryProtocolVersion};

/// Bridge's own framed families; each admits only its own current version.
#[derive(Clone, Copy)]
pub(super) enum Section {
    Authored,
    PlannedDefinitionLeg,
    PlannedProgrammeLeg,
}
impl Section {
    pub(super) fn magic(self) -> &'static [u8; 8] {
        match self {
            Self::Authored => b"WBRGAUTH",
            Self::PlannedDefinitionLeg => b"WBRGPLEG",
            Self::PlannedProgrammeLeg => b"WBRGPROG",
        }
    }
    fn version(self) -> BoundaryProtocolVersion {
        match self {
            Self::Authored => BRIDGE_AUTHORED_SECTION_VERSION,
            Self::PlannedDefinitionLeg => super::BRIDGE_PLANNED_DEFINITION_LEG_VERSION,
            Self::PlannedProgrammeLeg => super::programme_leg::PROGRAMME_LEG_VERSION,
        }
    }
}
const HEADER: usize = 52;
pub(super) const MAXIMUM_BYTES: usize = 16 << 20;
pub(super) fn raw(
    execution: &ExecutionRequest<'_, '_>,
    emit: &mut dyn FnMut(&mut Writer<'_>) -> Result<(), D>,
) -> Result<ExecutionImmutableBytes, D> {
    let charge = |bytes| work(execution, bytes);
    let mut size = 0usize;
    emit(&mut Writer::new(
        &mut |bytes| {
            size = size
                .checked_add(bytes.len())
                .filter(|size| *size <= MAXIMUM_BYTES)
                .ok_or(D::SizeLimit)?;
            Ok(())
        },
        &charge,
    ))?;
    let mut out = ExecutionRequestArrayBuilder::allocate(*execution, size).map_err(D::Backing)?;
    emit(&mut Writer::new(
        &mut |bytes| out.extend_from_slice(bytes).map_err(D::Backing),
        &charge,
    ))?;
    Ok(out.seal().map_err(D::Backing)?.into_immutable_bytes())
}

pub(super) fn encode(
    execution: &ExecutionRequest<'_, '_>,
    emit: &mut dyn FnMut(&mut Writer<'_>) -> Result<(), D>,
) -> Result<ExecutionImmutableBytes, D> {
    encode_section(Section::Authored, execution, emit)
}
pub(super) fn encode_section(
    section: Section,
    execution: &ExecutionRequest<'_, '_>,
    emit: &mut dyn FnMut(&mut Writer<'_>) -> Result<(), D>,
) -> Result<ExecutionImmutableBytes, D> {
    let charge = |bytes| work(execution, bytes);
    let mut size = 0usize;
    emit(&mut Writer::new(
        &mut |bytes| {
            size = size
                .checked_add(bytes.len())
                .filter(|size| *size <= MAXIMUM_BYTES - HEADER)
                .ok_or(D::SizeLimit)?;
            Ok(())
        },
        &charge,
    ))?;
    let version = section.version().get().to_le_bytes();
    let length = (size as u64).to_le_bytes();
    work(execution, HEADER + version.len() + length.len())?;
    let hash = try_write_canonical_digest(|update| {
        update(&version);
        update(&length);
        emit(&mut Writer::new(
            &mut |bytes| {
                update(bytes);
                Ok(())
            },
            &charge,
        ))
    })?
    .into_bytes();
    let mut out =
        ExecutionRequestArrayBuilder::allocate(*execution, HEADER + size).map_err(D::Backing)?;
    for field in [section.magic().as_slice(), &version, &length, &hash] {
        out.extend_from_slice(field).map_err(D::Backing)?;
    }
    emit(&mut Writer::new(
        &mut |bytes| out.extend_from_slice(bytes).map_err(D::Backing),
        &charge,
    ))?;
    Ok(out.seal().map_err(D::Backing)?.into_immutable_bytes())
}
pub(super) fn payload(bytes: &[u8]) -> Result<Reader<'_>, D> {
    payload_section(Section::Authored, bytes)
}
pub(super) fn payload_section(section: Section, bytes: &[u8]) -> Result<Reader<'_>, D> {
    if bytes.len() > MAXIMUM_BYTES {
        return Err(D::SizeLimit);
    }
    if bytes.len() < HEADER || &bytes[..8] != section.magic() {
        return Err(D::Malformed);
    }
    let version =
        BoundaryProtocolVersion::try_new(u32::from_le_bytes(bytes[8..12].try_into().unwrap()))
            .map_err(|_| D::Malformed)?;
    BoundaryProtocolCompatibilityWindow::inclusive(section.version(), section.version())
        .admit(version)
        .map_err(D::UnsupportedVersion)?;
    if u64::from_le_bytes(bytes[12..20].try_into().unwrap()) != (bytes.len() - HEADER) as u64 {
        return Err(D::Malformed);
    }
    let hash = canonical_digest_parts([&bytes[8..20], &bytes[HEADER..]]).into_bytes();
    if hash.as_slice() != &bytes[20..HEADER] {
        return Err(D::ChecksumMismatch);
    }
    Ok(Reader::new(&bytes[HEADER..]))
}
pub(super) fn copy(
    execution: &ExecutionRequest<'_, '_>,
    bytes: &[u8],
) -> Result<ExecutionImmutableBytes, D> {
    work(execution, bytes.len().saturating_mul(2))?;
    if bytes.len() > MAXIMUM_BYTES {
        return Err(D::SizeLimit);
    }
    let mut out =
        ExecutionRequestArrayBuilder::allocate(*execution, bytes.len()).map_err(D::Backing)?;
    out.extend_from_slice(bytes).map_err(D::Backing)?;
    Ok(out.seal().map_err(D::Backing)?.into_immutable_bytes())
}
pub(super) fn work(execution: &ExecutionRequest<'_, '_>, amount: usize) -> Result<(), D> {
    if amount > MAXIMUM_BYTES.saturating_mul(3) {
        return Err(D::SizeLimit);
    }
    execution
        .run_native_with_checkpoint(|context| {
            if context.has_accounting() {
                context.checkpoint(amount as u64)
            } else {
                context.poll()
            }
        })
        .map_err(D::Request)?
        .0
        .map_err(|cause| D::Request(worth_execution::WorkCeilingDenial::Stopped(cause)))
}
