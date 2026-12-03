//! Canonical versioned checksummed support frames; one concrete encoding site.
use super::*;
use sha2::{Digest, Sha256};
use std::num::NonZeroU64;
use worth_foundational::facade::{
    BoundaryProtocolVersion, DurableWorldOwnerIdentity, WorldOwnerSlotIdentity,
};
pub(super) mod business_original;
const INLINE_HOME_FRAME_VERSION: u32 = 2;
const INLINE_BRANCH_FRAME_VERSION: u32 = 3;
const HOME_FRAME_VERSION: BoundaryProtocolVersion = BoundaryProtocolVersion::new(4);
const BRANCH_FRAME_VERSION: BoundaryProtocolVersion = BoundaryProtocolVersion::new(5);
const MAGIC: &[u8; 8] = b"WQOBL001";

pub(super) fn encode(
    home: HomeIdentity,
    position: u64,
    predecessor: [u8; 32],
    generation: NonZeroU64,
    record: QueryObligationRecord,
    branch: Option<DurableProductBranchIncarnation>,
) -> QueryObligationFrame {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(MAGIC);
    let version = if branch.is_some() {
        BRANCH_FRAME_VERSION
    } else {
        HOME_FRAME_VERSION
    };
    bytes.extend_from_slice(&version.get().to_le_bytes());
    bytes.extend_from_slice(&home.bytes());
    bytes.extend_from_slice(&position.to_le_bytes());
    bytes.extend_from_slice(&predecessor);
    bytes.extend_from_slice(&generation.get().to_le_bytes());
    if let Some(branch) = branch {
        bytes.extend_from_slice(&branch.owner().slot().get().to_le_bytes());
        bytes.extend_from_slice(&branch.ordinal().to_le_bytes());
    }
    match &record {
        QueryObligationRecord::ColdRelease(release) => {
            bytes.push(21);
            cold_release::codec::encode(&mut bytes, release);
        }
        QueryObligationRecord::OriginalOperation(record) => {
            bytes.push(20);
            original_operation::codec::encode(&mut bytes, record);
        }
        QueryObligationRecord::Resource(record) => {
            bytes.push(19);
            resource::codec::encode(&mut bytes, record);
        }
        QueryObligationRecord::OwnedAsync(record) => {
            bytes.push(18);
            owned_async::codec::encode(&mut bytes, record);
        }
        QueryObligationRecord::ManagedRun(record) => {
            bytes.push(17);
            managed_run::codec::encode(&mut bytes, record);
        }
        QueryObligationRecord::ConditionalDecision(record) => {
            bytes.push(16);
            conditional_decision::codec::encode(&mut bytes, record);
        }
        QueryObligationRecord::Adoption(record) => {
            bytes.push(5);
            adoption::codec::encode(&mut bytes, record);
        }
        QueryObligationRecord::DischargedSettlementOutputs(commit) => {
            bytes.push(24);
            output_custody::codec::encode_commit(&mut bytes, *commit);
        }
        QueryObligationRecord::PreparedSettlementOutputs(rows) => {
            bytes.push(23);
            output_custody::codec::encode_accepted_group(&mut bytes, rows);
        }
        QueryObligationRecord::AcceptedOutputGroup(rows) => {
            bytes.push(22);
            output_custody::codec::encode_accepted_group(&mut bytes, rows);
        }
        QueryObligationRecord::AcceptedOutput(row) => {
            bytes.push(4);
            output_custody::codec::encode_accepted(&mut bytes, row);
        }
        QueryObligationRecord::ProgramSupport(record) => {
            bytes.push(0);
            encode_support(&mut bytes, record);
        }
        QueryObligationRecord::ManagedCleanup(record) => {
            bytes.push(1);
            managed_cleanup::codec::encode(&mut bytes, record);
        }
        QueryObligationRecord::OutputSource(record) => {
            bytes.push(2);
            output_custody::codec::encode_source(&mut bytes, record);
        }
        QueryObligationRecord::OutputDemand(record) => {
            bytes.push(3);
            output_custody::codec::encode_demand(&mut bytes, record);
        }
    }
    let digest: [u8; 32] = Sha256::digest(&bytes).into();
    bytes.extend_from_slice(&digest);
    QueryObligationFrame {
        home,
        position,
        predecessor,
        generation,
        record,
        branch,
        bytes,
        digest,
    }
}
fn encode_support(bytes: &mut Vec<u8>, record: &QueryProgramSupportRecord) {
    match record {
        QueryProgramSupportRecord::Install { revision } => {
            bytes.push(0);
            bytes.extend_from_slice(revision.bytes());
        }
        QueryProgramSupportRecord::Status {
            revision,
            before,
            after,
        } => {
            bytes.push(1);
            bytes.extend_from_slice(revision.bytes());
            bytes.push(status(*before));
            bytes.push(status(*after));
        }
        QueryProgramSupportRecord::Acquire(obligation) => {
            bytes.push(2);
            bytes.extend_from_slice(&obligation.identity.acquire_position().get().to_le_bytes());
            bytes.push(match obligation.kind {
                ProgramSupportObligationKind::OriginalInterpretation => 0,
                ProgramSupportObligationKind::BranchAdoption => 1,
            });
            bytes.extend_from_slice(obligation.source.bytes());
            bytes.extend_from_slice(obligation.target.bytes());
            bytes.extend_from_slice(&obligation.original.owner().home().bytes());
            bytes.extend_from_slice(&obligation.original.owner().slot().get().to_le_bytes());
            bytes.extend_from_slice(&obligation.original.ordinal().to_le_bytes());
        }
        QueryProgramSupportRecord::Release { identity } => {
            bytes.push(3);
            bytes.extend_from_slice(&identity.acquire_position().get().to_le_bytes());
        }
    }
}
fn status(value: ProgramSupportStatus) -> u8 {
    match value {
        ProgramSupportStatus::Active => 0,
        ProgramSupportStatus::Retiring => 1,
        ProgramSupportStatus::Retired => 2,
    }
}
fn read_status(value: u8) -> Result<ProgramSupportStatus, QueryObligationDenial> {
    match value {
        0 => Ok(ProgramSupportStatus::Active),
        1 => Ok(ProgramSupportStatus::Retiring),
        2 => Ok(ProgramSupportStatus::Retired),
        _ => Err(QueryObligationDenial::MalformedFrame),
    }
}
pub(super) struct Reader<'a>(pub(super) &'a [u8]);
impl Reader<'_> {
    pub(super) fn take<const N: usize>(&mut self) -> Result<[u8; N], QueryObligationDenial> {
        let (head, rest) = self
            .0
            .split_at_checked(N)
            .ok_or(QueryObligationDenial::MalformedFrame)?;
        self.0 = rest;
        Ok(head.try_into().expect("exact checked width"))
    }
}
pub(super) fn validate_frame_length(length: usize) -> Result<(), QueryObligationDenial> {
    if length as u64 > QUERY_OBLIGATION_FRAME_MAX_BYTES {
        return Err(QueryObligationDenial::FrameTooLarge {
            bytes: length,
            maximum: QUERY_OBLIGATION_FRAME_MAX_BYTES,
        });
    }
    Ok(())
}

pub(super) fn decode(
    bytes: &[u8],
) -> Result<
    (
        QueryObligationFrame,
        output_custody::LegacyOutputPayloads<'_>,
    ),
    QueryObligationDenial,
> {
    use QueryObligationDenial as Denial;
    let mut header = Reader(bytes);
    let magic = header.take::<8>()?;
    let version = u32::from_le_bytes(header.take()?);
    let inline = &magic == MAGIC
        && matches!(
            version,
            INLINE_HOME_FRAME_VERSION | INLINE_BRANCH_FRAME_VERSION
        );
    if inline {
        if bytes.len() as u64 > QueryObligationFrame::MAX_READ_BYTES {
            return Err(Denial::FrameTooLarge {
                bytes: bytes.len(),
                maximum: QueryObligationFrame::MAX_READ_BYTES,
            });
        }
    } else {
        validate_frame_length(bytes.len())?;
    }
    let (payload, checksum) = bytes
        .split_at_checked(bytes.len().checked_sub(32).ok_or(Denial::MalformedFrame)?)
        .ok_or(Denial::MalformedFrame)?;
    let digest: [u8; 32] = Sha256::digest(payload).into();
    if checksum != digest {
        return Err(Denial::Checksum);
    }
    let mut reader = Reader(payload);
    if &reader.take::<8>()? != MAGIC {
        return Err(Denial::MalformedFrame);
    }
    let version = u32::from_le_bytes(reader.take()?);
    if !inline && version != HOME_FRAME_VERSION.get() && version != BRANCH_FRAME_VERSION.get() {
        return Err(Denial::UnsupportedVersion(version));
    }
    let home =
        HomeIdentity::from_observed_bytes(reader.take()?).map_err(|_| Denial::MalformedFrame)?;
    let position = u64::from_le_bytes(reader.take()?);
    if position == 0 {
        return Err(Denial::MalformedFrame);
    }
    let predecessor = reader.take()?;
    let generation =
        NonZeroU64::new(u64::from_le_bytes(reader.take()?)).ok_or(Denial::MalformedFrame)?;
    let branch = if version == BRANCH_FRAME_VERSION.get() || version == INLINE_BRANCH_FRAME_VERSION
    {
        let slot = WorldOwnerSlotIdentity::from_recorded(u64::from_le_bytes(reader.take()?));
        Some(DurableProductBranchIncarnation::from_recorded(
            DurableWorldOwnerIdentity::from_recorded(home, slot),
            u64::from_le_bytes(reader.take()?),
        ))
    } else {
        None
    };
    let mut legacy = output_custody::LegacyOutputPayloads::new();
    let payloads = inline.then_some(&mut legacy);
    let record = match reader.take::<1>()?[0] {
        21 => QueryObligationRecord::ColdRelease(cold_release::codec::decode(&mut reader, home)?),
        20 => QueryObligationRecord::OriginalOperation(original_operation::codec::decode(
            &mut reader,
            home,
        )?),
        5 => QueryObligationRecord::Adoption(adoption::codec::decode(&mut reader)?),
        0 => QueryObligationRecord::ProgramSupport(read_support(&mut reader, home)?),
        1 => QueryObligationRecord::ManagedCleanup(managed_cleanup::codec::decode(
            &mut reader,
            home,
        )?),
        19 => QueryObligationRecord::Resource(resource::codec::decode(&mut reader, home)?),
        18 => QueryObligationRecord::OwnedAsync(owned_async::codec::decode(&mut reader, home)?),
        17 => QueryObligationRecord::ManagedRun(managed_run::codec::decode(&mut reader, home)?),
        16 => QueryObligationRecord::ConditionalDecision(conditional_decision::codec::decode(
            &mut reader,
            home,
        )?),
        2 => {
            QueryObligationRecord::OutputSource(output_custody::codec::decode_source(&mut reader)?)
        }
        3 => {
            QueryObligationRecord::OutputDemand(output_custody::codec::decode_demand(&mut reader)?)
        }
        24 => QueryObligationRecord::DischargedSettlementOutputs(
            output_custody::codec::decode_commit(&mut reader)?,
        ),
        23 => QueryObligationRecord::PreparedSettlementOutputs(
            output_custody::codec::decode_accepted_group(&mut reader, payloads)?,
        ),
        22 => QueryObligationRecord::AcceptedOutputGroup(
            output_custody::codec::decode_accepted_group(&mut reader, payloads)?,
        ),
        4 => QueryObligationRecord::AcceptedOutput(output_custody::codec::decode_accepted(
            &mut reader,
            payloads,
        )?),
        _ => return Err(Denial::MalformedFrame),
    };
    if !reader.0.is_empty() {
        return Err(Denial::MalformedFrame);
    }
    Ok((
        QueryObligationFrame {
            home,
            position,
            predecessor,
            generation,
            record,
            branch,
            bytes: bytes.to_vec(),
            digest,
        },
        legacy,
    ))
}

fn read_support(
    reader: &mut Reader<'_>,
    home: HomeIdentity,
) -> Result<QueryProgramSupportRecord, QueryObligationDenial> {
    use QueryObligationDenial as Denial;
    Ok(match reader.take::<1>()?[0] {
        0 => QueryProgramSupportRecord::Install {
            revision: CanonicalDigestId::new(reader.take()?),
        },
        1 => QueryProgramSupportRecord::Status {
            revision: CanonicalDigestId::new(reader.take()?),
            before: read_status(reader.take::<1>()?[0])?,
            after: read_status(reader.take::<1>()?[0])?,
        },
        2 => {
            let acquire = NonZeroU64::new(u64::from_le_bytes(reader.take()?))
                .ok_or(Denial::MalformedFrame)?;
            let kind = match reader.take::<1>()?[0] {
                0 => ProgramSupportObligationKind::OriginalInterpretation,
                1 => ProgramSupportObligationKind::BranchAdoption,
                _ => return Err(Denial::MalformedFrame),
            };
            QueryProgramSupportRecord::Acquire(QueryProgramSupportObligation {
                identity: ProgramSupportObligationIdentity::from_recorded(home, acquire),
                kind,
                source: CanonicalDigestId::new(reader.take()?),
                target: CanonicalDigestId::new(reader.take()?),
                original: {
                    let home = HomeIdentity::from_observed_bytes(reader.take()?)
                        .map_err(|_| Denial::MalformedFrame)?;
                    let slot =
                        WorldOwnerSlotIdentity::from_recorded(u64::from_le_bytes(reader.take()?));
                    DurableCompositePublicationAttemptIdentity::from_recorded(
                        DurableWorldOwnerIdentity::from_recorded(home, slot),
                        u64::from_le_bytes(reader.take()?),
                    )
                },
            })
        }
        3 => QueryProgramSupportRecord::Release {
            identity: ProgramSupportObligationIdentity::from_recorded(
                home,
                NonZeroU64::new(u64::from_le_bytes(reader.take()?))
                    .ok_or(Denial::MalformedFrame)?,
            ),
        },
        _ => return Err(Denial::MalformedFrame),
    })
}
